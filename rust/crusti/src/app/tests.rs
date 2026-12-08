//! The tests which failed, from the test results that are collected of runs: most failed over
//! a month or year, and each time a test failed.

use super::fetch::{self, report_months};
use super::ui::{self, svg};
use super::{this_year, today};
use crate::chart::{self, Point};
use crate::model::{self, TestFailure, TestRun, shards, when};
use crate::route::Route;
use leptos::prelude::*;

pub fn test_link(target: &str) -> impl IntoView + use<> {
    let href = Route::Test { target: target.to_string() }.href();
    view! { <a href=href><code>{target.to_string()}</code></a> }
}

/// Where why it failed can be read, if that is known.
fn log_link(failure: &TestFailure) -> Option<impl IntoView + use<>> {
    failure.log.clone().map(|log| view! { " " <a href=log title="Test log">"log"</a> })
}

/// The targets which failed, with the jobs, cases and messages they did in.
pub fn test_failures(title: &'static str, failures: &[TestFailure]) -> impl IntoView + use<> {
    let items = failures
        .iter()
        .map(|f| {
            let cases = if f.cases.is_empty() { String::new() } else { format!(": {}", f.cases.join(", ")) };
            view! {
                <li>
                    {test_link(&f.target)}
                    <span class="muted">{format!(" ({}{}){cases}", f.job, shards(f))}</span>
                    {log_link(f)}
                    {(!f.message.is_empty()).then(|| view! { <div class="message">{f.message.clone()}</div> })}
                </li>
            }
        })
        .collect_view();
    (!failures.is_empty()).then(|| view! { <p class="list-title">{title}</p><ul class="tests">{items}</ul> })
}

fn fetching() -> AnyView {
    ui::fetching("the test results".into())
}

pub(super) fn problem(tested: &fetch::Tested) -> Option<impl IntoView + use<>> {
    tested.problems.then(|| view! { <p class="note problem">"Some of the test results could not be fetched or read."</p> })
}

/// The tests which failed most, of a branch, or all of them, over a month or on a day, if any
/// did in the runs whose tests were collected. Runs are by when they were, which may be after
/// their commit.
pub fn tests_summary(month: &str, day: Option<&str>, branch: &str) -> impl IntoView + use<> {
    let months = vec![month.to_string()];
    let period = day.unwrap_or(month).to_string();
    let branch = branch.to_string();
    move || {
        let found = fetch::tested(&months)?;
        let runs = model::runs_in(found.runs(), &branch, &period);
        let tallies = model::most_failed_tests(runs.iter().copied());
        if tallies.is_empty() {
            return problem(&found).map(IntoAny::into_any);
        }
        let most = tallies.first().map_or(0.0, |t| f64::from(t.failed));
        let rows = tallies
            .iter()
            .take(15)
            .map(|t| {
                view! {
                    <tr>
                        <td>{test_link(&t.target)}</td>
                        {ui::shaded(ui::Shade::Failed, t.failed.to_string(), f64::from(t.failed), most)}
                        <td class="muted">{t.jobs.join(", ")}</td>
                        <td class="muted">{when(&t.last)}</td>
                    </tr>
                }
            })
            .collect_view();
        Some(
            view! {
                <section>
                    <h2 class="failed">"Failed tests"</h2>
                    {problem(&found)}
                    <p class="note">{format!("Of {} runs whose tests were collected.", model::with_tests(&runs))}</p>
                    <table class="list">
                        <thead><tr><th></th><th class="num">"Failed"</th><th>"In"</th><th>"Last (UTC)"</th></tr></thead>
                        <tbody>{rows}</tbody>
                    </table>
                </section>
            }
            .into_any(),
        )
    }
}

/// How many times a target failed, by week.
fn test_week_points(starts: &[String], runs: &[&TestRun], target: &str) -> Vec<Point> {
    starts
        .iter()
        .zip(model::failed_by_week(starts, runs, target))
        .map(|(start, failed)| Point {
            value: Some(f64::from(failed)),
            tip: format!("Week of {start}: failed {failed} times"),
            href: Some(Route::Test { target: target.to_string() }.href()),
        })
        .collect()
}

/// The tests which failed most, of a branch over a year, by week, if any did in the runs whose
/// tests were collected.
pub fn year_tests(months: &[String], year: i32, branch: &str) -> impl IntoView + use<> {
    let months = months.to_vec();
    let branch = branch.to_string();
    move || {
        let found = fetch::tested(&months)?;
        let runs = model::runs_in(found.runs(), &branch, "");
        let tallies: Vec<model::TestTally> = model::most_failed_tests(runs.iter().copied()).into_iter().take(20).collect();
        if tallies.is_empty() {
            return problem(&found).map(IntoAny::into_any);
        }
        let starts = model::week_starts(year, &today());
        let series: Vec<Vec<Point>> = tallies.iter().map(|t| test_week_points(&starts, &runs, &t.target)).collect();
        let max = chart::scale(series.iter().flatten());
        let most = tallies.first().map_or(0.0, |t| f64::from(t.failed));
        let rows = tallies
            .iter()
            .zip(series)
            .map(|(t, points)| {
                view! {
                    <tr>
                        <td>{test_link(&t.target)}</td>
                        {ui::shaded(ui::Shade::Failed, t.failed.to_string(), f64::from(t.failed), most)}
                        <td>{svg("spark", chart::bars(&format!("{}, by week", t.target), &points, max))}</td>
                    </tr>
                }
            })
            .collect_view();
        let first: String = runs.iter().map(|r| r.created_at.as_str()).min().unwrap_or_default().chars().take(10).collect();
        Some(
            view! {
                <h2 class="failed">"Failed tests"</h2>
                {problem(&found)}
                <p class="note">
                    {format!("Of {} runs whose tests were collected, since {first}. ", model::with_tests(&runs))}
                    {format!("The bars are how many times, by week, and share a scale, up to {max:.0}.")}
                </p>
                <table class="list trends">
                    <thead><tr><th></th><th class="num">"Failed"</th><th>"By week"</th></tr></thead>
                    <tbody>{rows}</tbody>
                </table>
            }
            .into_any(),
        )
    }
}

/// A test target, each time it failed, on any branch, in the test results there are.
pub fn test_page(target: String) -> AnyView {
    let year = this_year();
    let months = report_months();
    let shown = target.clone();
    let body = move || {
        let Some(found) = fetch::tested(&months) else { return fetching() };
        let runs: Vec<&TestRun> = found.runs().collect();
        let seen = model::occurrences(runs.iter().copied(), &target);
        if seen.is_empty() {
            return view! {
                {problem(&found)}
                <p class="note">"It did not fail in any of the runs whose tests were collected."</p>
            }
            .into_any();
        }
        let names: Vec<String> = seen.iter().map(|(run, _)| run.branch.clone()).collect();
        let by_branch = model::branch_order(&names)
            .into_iter()
            .map(|branch| {
                let on = seen.iter().filter(|(run, _)| run.branch == branch).count();
                view! { <tr><th>{branch}</th><td class="count">{on}</td></tr> }
            })
            .collect_view();
        let starts = model::week_starts(year, &today());
        let labels = model::month_labels(starts.iter().map(String::as_str));
        let points = test_week_points(&starts, &runs, &target);
        let rows = seen
            .iter()
            .map(|(run, failure)| {
                let message = (!failure.message.is_empty()).then(|| view! { <div class="message">{failure.message.clone()}</div> });
                view! {
                    <tr>
                        // Its commit, as it is found, as the run may be on a later day.
                        <td><a href=Route::Search { query: run.short() }.href() title="Find its commit">{when(&run.created_at)}</a></td>
                        <td>{run.branch.clone()}</td>
                        <td>{format!("{} · {}{}", run.workflow, failure.job, shards(failure))}</td>
                        <td>{run.commit_url().map(|href| ui::sha_link(href, &run.sha))}</td>
                        <td>
                            {run.run_url().map(|href| ui::run_link(href.to_string()))}
                            {log_link(failure)}
                        </td>
                        <td class="cases"><span class="muted">{failure.cases.join(", ")}</span>{message}</td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            {problem(&found)}
            <table class="list">
                <thead><tr><th></th><th class="num">"Failed"</th></tr></thead>
                <tbody>{by_branch}</tbody>
            </table>
            <h2>{format!("By week, in {year}")}</h2>
            {svg("chart", chart::columns("How many times it failed, by week", &points, &labels))}
            <h2>"Each time"</h2>
            <table class="list occurrences">
                <thead><tr>
                    <th>"When (UTC)"</th><th>"Branch"</th><th>"In"</th><th>"Commit"</th><th></th><th>"Cases"</th>
                </tr></thead>
                <tbody>{rows}</tbody>
            </table>
        }
        .into_any()
    };
    view! {
        <h1 class="target"><code>{shown}</code></h1>
        <p class="note">"Each time it failed, in the runs whose tests were collected."</p>
        {body}
    }
    .into_any()
}
