//! A month, or a day of it: of a branch, as a summary or its commits and runs, or of all the
//! branches.

use super::failures::{Filter, failure_table, most_failed_jobs};
use super::fetch::{self, Fetched};
use super::flash::{self, flash};
use super::runs::runs_table;
use super::plugin;
use super::ui::{self, Link, Tab};
use crate::model::{self, Counts, Report, Tally, month_name, period_name, rate_class, rate_text};
use crate::route::{month_href, runs_href};
use leptos::prelude::*;
use std::collections::BTreeMap;

pub fn month_page(month: String, day: Option<String>, branch: String, runs: bool) -> AnyView {
    let link = ui::link_of(runs);
    (move || match fetch::report(&month) {
        Fetched::Loading => ui::fetching(format!("the report of {month}")),
        Fetched::Loaded(report) => branch_page(&report, &month, day.as_deref(), &branch, runs),
        fetched => {
            ui::no_headline();
            view! {
            {ui::month_steps(period_name(&month, day.as_deref()), &month, day.as_deref(), &branch, link)}
            {ui::not_had(&fetched, &month)}
            }
            .into_any()
        }
    })
    .into_any()
}

/// That CI did not run, on the day or in the month, which is all there is to show.
fn nothing(on: &str, day: Option<&str>) -> impl IntoView + use<> {
    let when = if day.is_some() { "on this day" } else { "in this month" };
    view! { <p class="note nothing">{format!("CI did not run on {on} {when}.")}</p> }
}

fn branch_page(report: &Report, month: &str, day: Option<&str>, branch: &str, runs: bool) -> AnyView {
    let link = ui::link_of(runs);
    let links = report.links();
    let tabs = report
        .branch_names()
        .into_iter()
        .map(|name| {
            let tab = Tab { tally: Some(report.tally(Some(&name), day)), href: link(month, day, &name), name: name.clone() };
            tab.view(name == branch)
        })
        .collect_view();
    let title = match day {
        Some(_) => period_name(month, day),
        None => format!("{}{}", period_name(month, None), if report.complete { "" } else { ", so far" }),
    };
    // Which view of the branch it is, as there are two.
    let title = match (branch.is_empty(), runs) {
        (true, _) => title,
        (false, false) => format!("{title} (Summary)"),
        (false, true) => format!("{title} (Commits and runs)"),
    };
    let (summary_class, runs_class) = if runs { ("", "current") } else { ("current", "") };
    let header = view! {
        {ui::month_steps(title, month, day, branch, link)}
        {ui::tab_bar(link(month, day, ""), branch.is_empty(), tabs)}
        {(!branch.is_empty()).then(|| view! {
            <nav class="views">
                <a class=summary_class href=month_href(month, day, branch)>"Summary"</a>
                <a class=runs_class href=runs_href(month, day, branch)>"Commits and runs"</a>
            </nav>
        })}
    };
    if branch.is_empty() {
        return view! { {header} {all_branches(report, month, day, link)} }.into_any();
    }
    let Some(data) = report.branches.get(branch) else {
        ui::no_headline();
        return view! { {header} {nothing(branch, None)} }.into_any();
    };
    let tally = report.tally(Some(branch), day);
    let tally_of = |date: &str| data.days.get(date).map(Tally::of_day).unwrap_or_default();
    let days = ui::day_strip(month, day, branch, link, &tally_of);
    // The commits are listed whether CI ran on them or not.
    if runs {
        return view! {
            {header}
            {if tally.with_ci > 0 { Some(ui::headline(tally, false)) } else { ui::no_headline(); None }}
            {days}
            {runs_table(&links, &data.history, &data.failures, &[month.to_string()], day, branch)}
        }
        .into_any();
    }
    // A day or month CI did not run on has nothing else to summarise, but the tests of reruns
    // of earlier commits which failed on it.
    if tally.with_ci == 0 {
        ui::no_headline();
        return view! { {header} {days} {nothing(branch, day)} {plugin::period(month, day, branch)} }.into_any();
    }

    let workflows = data.workflows_on(day);
    let failures = model::failures_on(&data.failures, day);
    let allowed = model::failures_on(&data.allowed_failures, day);
    let failed = !failures.is_empty() || !allowed.is_empty();
    // Which of the failed runs are listed, which choosing a workflow or a job sets.
    let filter = Filter::from_url();
    let by_day = day.is_none().then(|| ui::by_day(month, branch, link, &tally_of, tally.rate()));

    view! {
        {header}
        {ui::headline(tally, false)}
        {days}
        {by_day}
        <div class="columns">
            {workflows_table(&workflows, filter)}
            {if failed { most_failed_jobs(&failures, filter).into_any() } else { no_failures().into_any() }}
        </div>
        // The tests which failed, which is by when their runs were, and may be when no commit
        // failed, as a rerun of an earlier one may be.
        {plugin::period(month, day, branch)}
        // The runs which failed, when any did.
        {failed.then(|| view! {
            <section id="failed-runs">
                <h2 class="failed">"Failed runs"</h2>
                {failure_table(&links, &failures, &allowed, filter)}
            </section>
        })}
    }
    .into_any()
}

/// In the place of the jobs which failed, when none did.
fn no_failures() -> impl IntoView + use<> {
    view! {
        <section class="no-failures">
            <span class="tick" aria-hidden="true">"✓"</span>
            <p>"No failures"</p>
        </section>
    }
}

/// The workflows, those which failed most first, each of which that failed lists the runs which
/// did.
fn workflows_table(workflows: &BTreeMap<String, Counts>, filter: Filter) -> impl IntoView + use<> {
    let rows = model::workflow_rows(workflows);
    // Each column is shaded by the most in it.
    let most = |count: fn(&Counts) -> u32| f64::from(rows.iter().map(|(_, c)| count(c)).max().unwrap_or_default());
    let (most_passed, most_failed, most_cancelled) = (most(|c| c.success), most(|c| c.failure), most(|c| c.cancelled));
    let rows = rows
        .into_iter()
        .map(|(name, counts)| {
            let chosen = name.clone();
            let picked = name.clone();
            // Only failed runs are listed, and not those which were cancelled.
            let pickable = counts.failure > 0;
            let quiet = counts.failure + counts.cancelled == 0;
            view! {
                <tr
                    class=move || match (pickable, filter.workflow.get() == Some(picked.clone())) {
                        (false, _) if quiet => "quiet",
                        (false, _) => "",
                        (true, false) => "pick",
                        (true, true) => "pick picked",
                    }
                    title=pickable.then_some("List the runs of this workflow which failed")
                    on:click=move |_| if pickable { filter.choose_failed(Some(chosen.clone()), None) }
                >
                    <th>{name}</th>
                    <td class=format!("cell {}", rate_class(counts.pass_rate))>{rate_text(counts.pass_rate)}</td>
                    {ui::shaded(ui::Shade::Passed, counts.success.to_string(), f64::from(counts.success), most_passed)}
                    {ui::shaded(ui::Shade::Failed, counts.failure.to_string(), f64::from(counts.failure), most_failed)}
                    {ui::shaded(ui::Shade::Cancelled, counts.cancelled.to_string(), f64::from(counts.cancelled), most_cancelled)}
                </tr>
            }
        })
        .collect_view();
    view! {
        <section>
            <h2>"Workflows"</h2>
            <table class="list workflows">
                <thead><tr>
                    <th></th>
                    <th class="num">"Passed"</th>
                    <th class="num passed" title="Runs of the workflow which passed">"✓"</th>
                    <th class="num failed" title="Runs of the workflow which failed">"✗"</th>
                    <th class="num cancelled" title="Runs of the workflow which were cancelled">"⊘"</th>
                </tr></thead>
                <tbody>{rows}</tbody>
            </table>
        </section>
    }
}

/// All the branches in a month, or on a day of it: how each went on each day, and the tests
/// which failed most on any of them.
fn all_branches(report: &Report, month: &str, day: Option<&str>, link: Link) -> AnyView {
    let tally_of = |date: &str| report.tally(None, Some(date));
    let tally = report.tally(None, day);
    let days = ui::day_strip(month, day, "", link, &tally_of);
    // A branch new to the month flashes as a whole, as its cells were not drawn before, and
    // noted even when CI did not run, so the first to come flashes.
    let names = report.branch_names();
    let new = flash::rows(&flash::on_page("branches"), names.iter().map(|name| (name.as_str(), 0)));
    if tally.with_ci == 0 {
        ui::no_headline();
        return view! { {days} {nothing("any branch", day)} {plugin::period(month, day, "")} }.into_any();
    }
    let dates = model::days_of(month);
    let head = dates
        .iter()
        .map(|date| {
            let class = if day == Some(date.as_str()) { "selected" } else { "" };
            view! { <th class=class>{date[8..].to_string()}</th> }
        })
        .collect_view();
    // Read here, so that the grid is drawn again when the day changes.
    let today = super::day();
    let rows = names
        .into_iter()
        .map(|name| {
            // A new row flashes in each of its cells, as each has a background of its own.
            let is_new = new.contains(&name);
            let cells = dates
                .iter()
                .map(|date| {
                    let t = Some(report.tally(Some(&name), Some(date))).filter(|t| t.with_ci > 0);
                    let selected = if day == Some(date.as_str()) { " selected" } else { "" };
                    let title = Tally::describe_day(t, &format!("{name}, {date}"), date, &today);
                    // It flashes when how the day went changes, which the dot shows without text.
                    // Not when the title changes because it is another day.
                    let changed = flash::value(&flash::on_page(&format!("{name} {date}")), &Tally::describe(t, &format!("{name}, {date}"))) || is_new;
                    match t {
                        Some(t) => view! {
                            <td class=format!("cell dot {}{selected}", rate_class(t.rate())) use:flash=changed>
                                <a href=link(month, Some(date), &name) title=title>" "</a>
                            </td>
                        }
                        .into_any(),
                        None => view! { <td class=format!("cell dot rate-none{selected}") title=title use:flash=changed></td> }.into_any(),
                    }
                })
                .collect_view();
            let total = report.tally(Some(&name), day);
            let rate = rate_text(total.rate());
            let changed = flash::value(&flash::on_page(&format!("{name} total")), &rate) || is_new;
            view! {
                <tr use:flash=is_new>
                    <th class="branch"><a href=link(month, day, &name)>{name.clone()}</a></th>
                    {cells}
                    <td class=format!("cell total {}", rate_class(total.rate())) title=total.title() use:flash=changed>
                        {rate}
                    </td>
                </tr>
            }
        })
        .collect_view();
    view! {
        {ui::headline(tally, true)}
        {days}
        {day.is_none().then(|| ui::by_day(month, "", link, &tally_of, tally.rate()))}
        <p class="note">
            "How each branch went on each day. A branch links to it in the month, and a day to the "
            "branch on it."
        </p>
        <table class="year month-grid">
            <thead><tr><th></th>{head}<th>{day.map_or_else(|| month_name(month).to_string(), |d| d[8..].to_string())}</th></tr></thead>
            <tbody>{rows}</tbody>
        </table>
        {plugin::period(month, day, "")}
    }
    .into_any()
}
