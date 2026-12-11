//! A year: all the branches by month, and each branch by week.

use super::fetch::{self, has_report};
use super::flash::{self, flash};
use super::plugin;
use super::ui::{self, svg};
use super::today;
use crate::chart::{self, Point};
use crate::model::{self, Trends, month_name, percent, rate_class, rate_text};
use crate::route::{self, Route, month_href, runs_href};
use leptos::prelude::*;

/// The reports of the months of a year, and the branches over them, once they are fetched.
fn year_of(year: i32, keys: &[String]) -> Result<(fetch::Reports, Vec<model::YearRow>), AnyView> {
    let reports = fetch::reports(keys).ok_or_else(|| ui::fetching(format!("the reports of {year}")))?;
    let rows = model::year_rows(&reports.months.iter().map(|(_, r)| r.as_deref()).collect::<Vec<_>>());
    Ok((reports, rows))
}

/// All the branches over a year: how each went by month, and all of them by week.
pub fn year_page(year: i32) -> AnyView {
    let keys = model::months_of(year, &today());
    let table = move || {
        let (reports, rows) = match year_of(year, &keys) {
            Ok(found) => found,
            Err(fetching) => return fetching,
        };
        // A branch new to the year flashes as a whole, as its cells were not drawn before, and noted
        // even when there are none, so the first to come flashes.
        let new = flash::rows(&flash::on_page("branches"), rows.iter().map(|row| (row.branch.as_str(), 0)));
        if rows.is_empty() {
            return view! {
                {ui::problems("reports", &reports.problems)}
                <p class="note">"There are no reports of " {year} "."</p>
            }
            .into_any();
        }
        let weeks = model::weeks(year, &today(), |month| reports.get(month), None);
        let head = keys
            .iter()
            .map(|key| match has_report(key) {
                true => view! { <th><a href=month_href(key, None, "")>{month_name(key)}</a></th> }.into_any(),
                false => view! { <th>{month_name(key)}</th> }.into_any(),
            })
            .collect_view();
        let body = rows
            .iter()
            .map(|row| {
                // A new row flashes in each of its cells, as each has a background of its own.
                let is_new = new.contains(&row.branch);
                let cells = row
                    .months
                    .iter()
                    .zip(keys.iter())
                    .map(|(tally, key)| match tally {
                        Some(tally) => {
                            let rate = rate_text(tally.rate());
                            let changed = flash::value(&flash::on_page(&format!("{} {key}", row.branch)), &rate) || is_new;
                            view! {
                                <td class=format!("cell {}", rate_class(tally.rate())) use:flash=changed>
                                    <a href=month_href(key, None, &row.branch) title=tally.title()>{rate}</a>
                                </td>
                            }
                            .into_any()
                        }
                        // Noted too, so a branch's first result in a month flashes.
                        None => {
                            let changed = flash::value(&flash::on_page(&format!("{} {key}", row.branch)), "–") || is_new;
                            view! { <td class="cell rate-none" use:flash=changed>"–"</td> }.into_any()
                        }
                    })
                    .collect_view();
                let total = rate_text(row.total.rate());
                let changed = flash::value(&flash::on_page(&format!("{} {year}", row.branch)), &total) || is_new;
                view! {
                    <tr use:flash=is_new>
                        <th class="branch">
                            <a href=Route::Branch { year, branch: row.branch.clone() }.href()>{row.branch.clone()}</a>
                        </th>
                        {cells}
                        <td class=format!("cell total {}", rate_class(row.total.rate())) title=row.total.title() use:flash=changed>
                            {total}
                        </td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            {ui::year_tabs(year, &rows, None)}
            {ui::problems("reports", &reports.problems)}
            {ui::by_week(&weeks, "", year, rows.iter().fold(model::Tally::default(), |all, row| all + row.total).rate())}
            <h2>"By branch and month"</h2>
            <p class="note">
                "How many of the commits that CI ran on fully passed, by branch and month. "
                "A branch links to how it went over the year, and a month to the branch in it."
            </p>
            <table class="year">
                <thead><tr><th></th>{head}<th>{year}</th></tr></thead>
                <tbody>{body}</tbody>
            </table>
        }
        .into_any()
    };
    view! {
        {ui::year_steps(year, |year| Route::Year(Some(year)).href())}
        {table}
    }
    .into_any()
}

/// A branch over a year: how it went by week, and its workflows and the jobs which failed most.
pub fn branch_year_page(year: i32, branch: String) -> AnyView {
    let keys = model::months_of(year, &today());
    let page_branch = branch.clone();
    let body = move || {
        let branch = page_branch.clone();
        let (reports, rows) = match year_of(year, &keys) {
            Ok(found) => found,
            Err(fetching) => return fetching,
        };
        let tabs = ui::year_tabs(year, &rows, Some(&branch));
        let Some(row) = rows.iter().find(|row| row.branch == branch) else {
            ui::no_headline();
            return view! {
                {tabs}
                {ui::problems("reports", &reports.problems)}
                <p class="note">"CI did not run on " {branch.clone()} " in " {year} "."</p>
            }
            .into_any();
        };
        let weeks = model::weeks(year, &today(), |month| reports.get(month), Some(&branch));
        let trends = Trends::of(&weeks, 20);

        // Each week of a workflow, and of a job, linked to the month it starts in, filtered.
        let week_link = |week: &model::Week, href: fn(&str, Option<&str>, &str) -> String, pairs: &[(&str, String)]| {
            has_report(week.month()).then(|| route::with_query(&href(week.month(), None, &branch), pairs))
        };
        let workflow_series: Vec<Vec<Point>> = trends
            .workflows
            .iter()
            .map(|(name, _)| {
                weeks
                    .iter()
                    .map(|week| {
                        let runs = week.runs(name);
                        Point {
                            value: runs.rate(),
                            tip: format!("Week of {}: {} of {} runs failed or were cancelled", week.start, runs.bad, runs.runs),
                            href: week_link(week, runs_href, &[("status", "bad".into()), ("workflow", name.clone())]),
                        }
                    })
                    .collect()
            })
            .collect();
        let job_series: Vec<Vec<Point>> = trends
            .jobs
            .iter()
            .map(|(workflow, job, _)| {
                weeks
                    .iter()
                    .map(|week| Point {
                        value: week.job_rate(workflow, job),
                        tip: format!(
                            "Week of {}: failed in {} of {} runs",
                            week.start,
                            week.failed(workflow, job),
                            week.runs(workflow).runs
                        ),
                        href: week_link(week, month_href, &[("workflow", workflow.clone()), ("job", job.clone())]),
                    })
                    .collect()
            })
            .collect();
        let workflow_max = chart::scale(workflow_series.iter().flatten());
        let job_max = chart::scale(job_series.iter().flatten());

        let workflow_most = trends.workflows.iter().filter_map(|(_, runs)| runs.rate()).fold(0.0, f64::max);
        let workflow_rows = trends
            .workflows
            .iter()
            .zip(workflow_series)
            .map(|((name, runs), series)| {
                // Those which never failed are there, but quieter.
                view! {
                    <tr class=(runs.bad == 0).then_some("quiet")>
                        <th>{name.clone()}</th>
                        {ui::shaded(ui::Shade::Failed, percent(runs.rate()), runs.rate().unwrap_or_default(), workflow_most)}
                        <td class="count muted">{format!("{}/{}", runs.bad, runs.runs)}</td>
                        <td>{svg("spark", chart::bars(&format!("{name}, by week"), &series, workflow_max))}</td>
                    </tr>
                }
            })
            .collect_view();
        let job_rates: Vec<Option<f64>> =
            trends.jobs.iter().map(|(workflow, _, count)| model::job_rate(*count, trends.runs(workflow).runs)).collect();
        let job_most = job_rates.iter().flatten().copied().fold(0.0, f64::max);
        let job_rows = trends
            .jobs
            .iter()
            .zip(job_series)
            .zip(job_rates)
            .map(|(((workflow, job, count), series), rate)| {
                view! {
                    <tr>
                        <th>{job.clone()}</th>
                        <td class="muted">{workflow.clone()}</td>
                        {ui::shaded(ui::Shade::Failed, percent(rate), rate.unwrap_or_default(), job_most)}
                        <td class="count muted">{*count}</td>
                        <td>{svg("spark", chart::bars(&format!("{workflow} {job}, by week"), &series, job_max))}</td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            {tabs}
            {ui::problems("reports", &reports.problems)}
            {ui::headline(row.total, false)}
            <div class="days">{month_strip(&keys, row)}</div>
            {ui::by_week(&weeks, &branch, year, row.total.rate())}
            <h2>"Workflows"</h2>
            <p class="note">
                "How many runs of each workflow failed or were cancelled, over the year and by week. "
                {format!("The bars share a scale, up to {}, and darker ones are higher.", percent(Some(workflow_max)))}
            </p>
            <table class="list trends">
                <thead><tr><th></th><th class="num">"Failed"</th><th class="num">"Runs"</th><th>"By week"</th></tr></thead>
                <tbody>{workflow_rows}</tbody>
            </table>
            <h2 class="failed">"Failed jobs"</h2>
            <p class="note">
                "How many runs of its workflow each job failed in, as the reports have the runs of "
                "workflows and not of jobs. "
                {format!("The bars share a scale, up to {}, and darker ones are higher.", percent(Some(job_max)))}
            </p>
            <table class="list trends">
                <thead><tr><th></th><th></th><th class="num">"Failed"</th><th class="num">"Times"</th><th>"By week"</th></tr></thead>
                <tbody>{job_rows}</tbody>
            </table>
            {plugin::year(&keys, year, &branch)}
        }
        .into_any()
    };
    view! {
        {ui::year_steps(year, move |year| Route::Branch { year, branch: branch.clone() }.href())}
        {body}
    }
    .into_any()
}

/// The months of a branch, to go to, coloured as the days are.
fn month_strip(keys: &[String], row: &model::YearRow) -> impl IntoView + use<> {
    let today = super::day();
    keys.iter()
        .zip(&row.months)
        .map(|(key, tally)| {
            let rate = tally.and_then(|t| t.rate());
            // This month is not over yet.
            let title = model::Tally::describe_so_far(*tally, key, today.get(..7) == Some(key.as_str()));
            // It flashes when how the month went changes, which it shows only by its colour.
            // Not when the title changes because it is another month.
            let changed = flash::value(&flash::on_page(&format!("strip {key}")), &model::Tally::describe(*tally, key));
            match tally {
                Some(_) => view! {
                    <a class=format!("day month {}", rate_class(rate)) href=month_href(key, None, &row.branch) title=title use:flash=changed>
                        {month_name(key)}
                    </a>
                }
                .into_any(),
                None => view! { <span class="day month rate-none" title=title use:flash=changed>{month_name(key)}</span> }.into_any(),
            }
        })
        .collect_view()
}
