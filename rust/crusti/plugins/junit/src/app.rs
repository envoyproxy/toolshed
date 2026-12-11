//! The JUnit plugin as the site registers it. This module fetches the test results and hands
//! them to `views`, which says what to show. It draws nothing itself.

use super::views::{self, CLAIM};
use super::{TestMonth, TestRun};
use crusti::app::fetch::{self, Fetched, Of, has_report, report_months};
use crusti::app::files;
use crusti::app::pages::Section;
use crusti::app::plugin::{self, BranchYear, Column, Commits, Period, Plugin, Searched};
use crusti::app::{this_year, today};
use crusti::model::{self, Commit};
use crusti::route::Route;
use crusti::view::{Node, View};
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
        widgets: &[],
        keeps: &[],
        receive: None,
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

/// The months whose test results a table of commits is of: its own and the next, because a
/// run may be after its commit.
fn months_of(commits: &Commits) -> Vec<String> {
    model::months_and_next(&commits.months, &commits.today)
}

/// What the tests of a commit's runs said, once they are fetched.
fn test_cell(commits: &Commits, commit: &Commit) -> View {
    let Some(found) = tested(&months_of(commits)) else { return Vec::new() };
    views::tests_of(commit, &super::runs_of_commit(found.runs(), &commits.branch, &commit.sha))
}

/// A fingerprint of what the tests of each commit said, once they are fetched.
fn tests_shown(commits: &Commits) -> Option<HashMap<String, u64>> {
    let found = tested(&months_of(commits))?;
    let runs: Vec<&TestRun> = found.runs().collect();
    Some(super::tests_shown(&runs, &commits.branch))
}

/// The commits found by a test that failed on them, in the months there are reports of, once
/// their test results are fetched.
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

/// The tests, as a section of the site: the page of a test target.
fn section() -> Section {
    Section {
        claim: CLAIM,
        page: |rest| test_page(&super::path_target(rest)),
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

/// The tests that failed most, of a branch or all of them, over a month or on a day. Runs are
/// counted by when they ran, which may be after their commit.
fn tests_summary(of: &Period) -> View {
    let Some(found) = tested(std::slice::from_ref(&of.month)) else { return Vec::new() };
    let period = of.day.as_deref().unwrap_or(&of.month);
    views::summary(&super::runs_in(found.runs(), &of.branch, period), found.problems)
}

/// The tests that failed most, of a branch over a year, by week.
fn year_tests(of: &BranchYear) -> View {
    let Some(found) = tested(&of.months) else { return Vec::new() };
    let starts = model::week_starts(of.year, &today());
    views::year(&super::runs_in(found.runs(), &of.branch, ""), &starts, found.problems)
}

/// A test target, each time it failed, on any branch, in the test results there are.
fn test_page(target: &str) -> View {
    let mut page = views::page_head(target);
    match tested(&report_months()) {
        None => page.push(Node::Fetching("the test results".into())),
        Some(found) => {
            let (year, runs) = (this_year(), found.runs().collect::<Vec<_>>());
            page.extend(views::page(target, &runs, year, &model::week_starts(year, &today()), found.problems));
        }
    }
    page
}
