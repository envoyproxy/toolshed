//! The tests which failed, from the test results that are collected of runs, as JUnit has them:
//! most failed over a month or year, each time a test failed, what the tests of each commit
//! said, and the commits found by a test which failed on them. A plugin: all that CI's pages have
//! of it is what it has for their slots.

use super::{TestFailure, TestMonth, TestRun, shards};
use crusti::app::fetch::{self, Fetched, Of, has_report, report_months};
use crusti::app::files;
use crusti::app::pages::Section;
use crusti::app::plugin::{self, BranchYear, Column, Commits, Period, Plugin, Searched};
use crusti::app::ui::{self, svg};
use crusti::app::{this_year, today};
use crusti::chart::{self, Point};
use crusti::model::{self, Commit, when};
use crusti::route::{Claim, Route};
use leptos::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;

/// The plugin's name.
pub const NAME: &str = "junit";

/// Whether JUnit is registered. Code that can work without test results must check this
/// first, because asking for them when JUnit is not registered panics.
pub fn there() -> bool {
    plugin::has(NAME)
}

/// The test results of months.
const TESTS: Of<TestMonth> = Of::new(super::TESTS);

/// The plugin: the page of a test target, the tests which failed most under a month, a day and a
/// year, what the tests of each commit said, and the commits which are found by them.
pub fn plugin() -> Plugin {
    Plugin {
        name: NAME,
        data: || {
            for (kind, at) in super::KEPT {
                files::keep(kind, at);
            }
            fetch::register(TESTS, files::source());
        },
        fills: || {},
        provides: || {},
        section: Some(section()),
        period: Some(tests_summary),
        year: Some(year_tests),
        column: Some(Column { title: "Tests", class: "tests", cell: test_cell, shown: tests_shown }),
        search: Some(search),
    }
}

/// The test results of some months, once all of them are fetched, of those there are.
pub struct Tested {
    pub months: Vec<Arc<TestMonth>>,
    /// Whether those of some months could not be had, or are not there.
    pub problems: bool,
    pub missing: bool,
}

impl Tested {
    pub fn runs(&self) -> impl Iterator<Item = &TestRun> {
        self.months.iter().flat_map(|m| &m.runs)
    }
}

pub fn tested(months: &[String]) -> Option<Tested> {
    // All of them are asked for, so that they are fetched at once, before any is waited for.
    let fetched: Vec<Fetched<TestMonth>> = months.iter().map(|month| fetch::fetched(TESTS, month)).collect();
    let mut found = Tested { months: Vec::new(), problems: false, missing: false };
    for (month, fetched) in months.iter().zip(fetched) {
        match fetched {
            Fetched::Loading => return None,
            Fetched::Loaded(tests) => found.months.push(tests),
            // Not there, as it need not be, if there is no report of its month either, as then
            // nothing of it is listed as having failed.
            Fetched::Missing => found.missing |= has_report(month),
            fetched => found.problems |= fetched.is_problem(),
        }
    }
    Some(found)
}

/// The months whose test results a table of commits is of: its own, and the next, as a run may
/// be after its commit, as that was when the table was made.
fn months_of(commits: &Commits) -> Vec<String> {
    model::months_and_next(&commits.months, &commits.today)
}

/// What the tests of a commit's runs said, once they are fetched.
fn test_cell(commits: &Commits, commit: &Commit) -> AnyView {
    let (months, branch, commit) = (months_of(commits), commits.branch.clone(), commit.clone());
    (move || tested(&months).map(|found| tests_of(&commit, &super::runs_of_commit(found.runs(), &branch, &commit.sha)))).into_any()
}

fn tests_of(commit: &Commit, runs: &[TestRun]) -> AnyView {
    if runs.is_empty() {
        return view! { <span></span> }.into_any();
    }
    let failed: Vec<TestFailure> = runs.iter().flat_map(|r| r.failed.clone()).collect();
    let targets: u32 = runs.iter().filter_map(|r| r.tests.as_ref()).map(|t| t.targets).sum();
    let other = super::failed_without_tests(commit, runs);
    let tag = (!other.is_empty()).then(|| {
        view! {
            <span class="tag" title=format!("{} failed, though none of its tests did", other.join(", "))>
                "no test failed"
            </span>
        }
    });
    if failed.is_empty() {
        let text = if targets > 0 { format!("{targets} passed") } else { String::new() };
        return view! { <span class="muted">{text}</span>{tag} }.into_any();
    }
    let count = failed.len();
    view! {
        {failed_tests(failed.into_iter().map(|failure| (failure, None)).collect(), count, None, None)}
        {tag}
    }
    .into_any()
}

/// A fingerprint of what the tests of each commit said, once they are fetched.
fn tests_shown(commits: &Commits) -> Option<HashMap<String, u64>> {
    let found = tested(&months_of(commits))?;
    let runs: Vec<&TestRun> = found.runs().collect();
    Some(super::tests_shown(&runs, &commits.branch))
}

/// The commits which are found by a test which failed on them, in the months there are reports
/// of, once the test results of them are fetched.
fn search(months: &[String], query: &str) -> Searched {
    let Some(found) = tested(months) else {
        return Searched { fetching: Some("the test results".into()), ..Searched::default() };
    };
    let problem = "Some of the test results could not be fetched or read, so tests which failed in them are not searched.";
    Searched {
        reasons: super::search_tests(found.runs(), query),
        fetching: None,
        problem: found.problems.then(|| problem.to_string()),
    }
}

/// Where a test target is: `#/test/<package>:<target>`, which is its name as Bazel has it,
/// without the `//` it starts with.
const CLAIM: Claim = Claim { name: "test", rest: true };

/// The link to a test target, if it has a name.
fn href(target: &str) -> Option<String> {
    CLAIM.href(super::target_path(target))
}

/// The tests, as a section of the site: the page of a test target.
fn section() -> Section {
    Section {
        claim: CLAIM,
        page: |rest| test_page(super::path_target(rest)),
        crumbs: |rest| {
            let year = this_year();
            vec![
                (year.to_string(), Some(Route::Year(Some(year)).href())),
                ("tests".into(), None),
                (super::path_target(rest), None),
            ]
        },
        header: None,
    }
}

fn test_link(target: &str) -> impl IntoView + use<> {
    let href = href(target);
    view! { <a href=href title=target.to_string()><code>{target.to_string()}</code></a> }
}

/// Where why it failed can be read, if that is known, marked as where it is, if whatever fills
/// `LogMark` knows that.
fn log_link(failure: &TestFailure) -> Option<impl IntoView + use<>> {
    failure.log.clone().map(|log| {
        let mark = super::log_mark(&log).map(ui::icon);
        view! { <a class="log" href=log title="Test log">{mark}"log"</a> }
    })
}

/// A target which failed, with the job, cases and message it did in, its log, and what is said
/// after it, if anything is.
fn test_failure(f: &TestFailure, aside: Option<String>) -> impl IntoView + use<> {
    let cases = if f.cases.is_empty() { String::new() } else { format!(": {}", f.cases.join(", ")) };
    // Of the job, and shards, if either is said, as the job need not be.
    let of = format!("{}{}", f.job, shards(f));
    let of = of.strip_prefix(", ").unwrap_or(&of);
    let of = if of.is_empty() { String::new() } else { format!(" ({of})") };
    // Its log first, beside it, where it is seen, and then what it did in, under it.
    let detail = if of.is_empty() { f.cases.join(", ") } else { format!("{}{cases}", of.trim_start()) };
    view! {
        <li>
            <div class="failed-test">{test_link(&f.target)}{log_link(f)}</div>
            {(!detail.is_empty()).then(|| view! { <div class="muted">{detail}</div> })}
            {aside.map(|aside| view! { <div class="muted">{aside}</div> })}
            {(!f.message.is_empty()).then(|| view! { <div class="message">{f.message.clone()}</div> })}
        </li>
    }
}

/// The tests which failed, folded under how many, as they may be many: of each, what
/// `test_failure` says, with what is said after it, if anything is; and then that there are
/// `more`, if there are. Whether it is open is kept by `opened`, under a key, if it is given.
pub fn failed_tests(
    failures: Vec<(TestFailure, Option<String>)>,
    count: usize,
    more: Option<String>,
    opened: Option<(RwSignal<std::collections::BTreeSet<String>>, String)>,
) -> impl IntoView + use<> {
    let open = opened.as_ref().is_some_and(|(opened, key)| opened.with_untracked(|opened| opened.contains(key)));
    let toggled = move |event: leptos::ev::Event| {
        use wasm_bindgen::JsCast;
        let now = event.target().and_then(|target| target.dyn_into::<web_sys::Element>().ok()).is_some_and(|details| details.has_attribute("open"));
        if let Some((opened, key)) = &opened {
            opened.update(|opened| if now { opened.insert(key.clone()); } else { opened.remove(key); });
        }
    };
    let items = failures.into_iter().map(|(failure, aside)| test_failure(&failure, aside)).collect_view();
    let more = more.map(|more| view! { <li class="muted">{more}</li> });
    view! {
        <details class="failed-tests" open=open on:toggle=toggled>
            <summary class="tests-failed">{super::failed_count(count)}</summary>
            <ul class="tests">{items}{more}</ul>
        </details>
    }
}

fn fetching() -> AnyView {
    ui::fetching("the test results".into())
}

fn problem(tested: &Tested) -> Option<impl IntoView + use<>> {
    tested.problems.then(|| view! { <p class="note problem">"Some of the test results could not be fetched or read."</p> })
}

/// The tests which failed most, of a branch, or all of them, over a month or on a day, if any
/// did in the runs whose tests were collected. Runs are by when they were, which may be after
/// their commit.
fn tests_summary(of: &Period) -> AnyView {
    let months = vec![of.month.clone()];
    let period = of.day.clone().unwrap_or_else(|| of.month.clone());
    let branch = of.branch.clone();
    (move || {
        let found = tested(&months)?;
        let runs = super::runs_in(found.runs(), &branch, &period);
        let tallies = super::most_failed_tests(runs.iter().copied());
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
                    <p class="note">{format!("Of {} runs whose tests were collected.", super::with_tests(&runs))}</p>
                    <table class="list">
                        <thead><tr><th></th><th class="num">"Failed"</th><th>"In"</th><th>"Last (UTC)"</th></tr></thead>
                        <tbody>{rows}</tbody>
                    </table>
                </section>
            }
            .into_any(),
        )
    })
    .into_any()
}

/// How many times a target failed, by week.
fn test_week_points(starts: &[String], runs: &[&TestRun], target: &str) -> Vec<Point> {
    starts
        .iter()
        .zip(super::failed_by_week(starts, runs, target))
        .map(|(start, failed)| Point {
            value: Some(f64::from(failed)),
            tip: format!("Week of {start}: failed {failed} times"),
            href: href(target),
        })
        .collect()
}

/// The tests which failed most, of a branch over a year, by week, if any did in the runs whose
/// tests were collected.
fn year_tests(of: &BranchYear) -> AnyView {
    let (months, year, branch) = (of.months.clone(), of.year, of.branch.clone());
    (move || {
        let found = tested(&months)?;
        let runs = super::runs_in(found.runs(), &branch, "");
        let tallies: Vec<super::TestTally> = super::most_failed_tests(runs.iter().copied()).into_iter().take(20).collect();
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
                    {format!("Of {} runs whose tests were collected, since {first}. ", super::with_tests(&runs))}
                    {format!("The bars are how many times, by week, and share a scale, up to {max:.0}.")}
                </p>
                <table class="list trends">
                    <thead><tr><th></th><th class="num">"Failed"</th><th>"By week"</th></tr></thead>
                    <tbody>{rows}</tbody>
                </table>
            }
            .into_any(),
        )
    })
    .into_any()
}

/// A test target, each time it failed, on any branch, in the test results there are.
fn test_page(target: String) -> AnyView {
    let year = this_year();
    let months = report_months();
    let shown = target.clone();
    let body = move || {
        let Some(found) = tested(&months) else { return fetching() };
        let runs: Vec<&TestRun> = found.runs().collect();
        let seen = super::occurrences(runs.iter().copied(), &target);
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
                            {log_link(failure).map(|log| view! { " " {log} })}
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
