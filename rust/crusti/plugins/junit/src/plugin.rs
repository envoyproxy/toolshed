//! The JUnit plugin as the core loads it: what it says of itself, and how it fills the slots
//! on CI's pages. Each slot reads the test results it needs and hands them to `views`, which
//! says what to show. The core fetches the test results and gives them to the plugin
//! (`crusti_sdk::data`).

use super::views::{self, CLAIM};
use super::{TestMonth, TestRun};
use crusti_sdk::abi::Plugin;
use crusti_sdk::data::{self, Fetched};
use crusti_sdk::model;
use crusti_sdk::route::Route;
use crusti_sdk::slot::{self, BranchYear, Cell, Commits, Crumb, Page, Period, Search, Searched};
use crusti_sdk::view::{Node, View};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::rc::Rc;

/// The plugin's name.
pub const NAME: &str = "junit";

/// The plugin: the page of a test target, the tests that failed most under a month, a day and
/// a year, what the tests of each commit said, and the commits found by a test that failed on
/// them.
pub static PLUGIN: Plugin = Plugin {
    answers: &[
        (slot::PERIOD, |args| answered(args, period)),
        (slot::YEAR, |args| answered(args, year)),
        (slot::CELL, |args| answered(args, cell)),
        (slot::SHOWN, |args| answered(args, shown)),
        (slot::SEARCH, |args| answered(args, search)),
        (slot::PAGE, |args| answered(args, page)),
        (slot::CRUMBS, |args| answered(args, crumbs)),
    ],
    data: &[(super::TESTS.0, super::FILES.at)],
    section: Some((CLAIM.name, CLAIM.rest)),
    column: Some(("Tests", "tests")),
    ..Plugin::named(NAME)
};

/// Answers a request with what `with` makes of its arguments. There is no answer if the
/// arguments are not what the request takes, or `with` has none.
fn answered<A: DeserializeOwned, T: Serialize>(args: &Value, with: fn(&A) -> Option<T>) -> Option<Value> {
    let args = serde::Deserialize::deserialize(args).ok()?;
    serde_json::to_value(with(&args)?).ok()
}

/// The test results of some months, once all of them are fetched.
pub struct Tested {
    pub months: Vec<Rc<TestMonth>>,
    /// Whether the test results of some months could not be fetched or read.
    pub problems: bool,
}

impl Tested {
    pub fn runs(&self) -> impl Iterator<Item = &TestRun> {
        self.months.iter().flat_map(|month| &month.runs)
    }
}

/// The test results of some months. None until all of them are fetched. A month that has
/// none is left out.
pub fn tested(months: &[String]) -> Option<Tested> {
    // All of them are asked for before any is waited for, so that they are fetched at once.
    let fetched: Vec<Fetched<TestMonth>> = months.iter().map(|month| data::fetched(super::TESTS.0, month)).collect();
    let mut found = Tested { months: Vec::new(), problems: false };
    for fetched in fetched {
        match fetched {
            Fetched::Loading => return None,
            Fetched::Loaded(tests) => found.months.push(tests),
            fetched => found.problems |= fetched.is_problem(),
        }
    }
    Some(found)
}

/// The months whose test results a table of commits needs: its own and the next, because a
/// run may be after its commit.
fn months_of(commits: &Commits) -> Vec<String> {
    model::months_and_next(&commits.months, &commits.today)
}

/// What the tests of a commit's runs said, once they are fetched.
fn cell(of: &Cell) -> Option<View> {
    let found = tested(&months_of(&of.commits))?;
    Some(views::tests_of(&of.commit, &super::runs_of_commit(found.runs(), &of.commits.branch, &of.commit.sha)))
}

/// A fingerprint of what the tests of each commit said, once they are fetched.
fn shown(commits: &Commits) -> Option<std::collections::HashMap<String, u64>> {
    let found = tested(&months_of(commits))?;
    let runs: Vec<&TestRun> = found.runs().collect();
    Some(super::tests_shown(&runs, &commits.branch))
}

/// The commits found by a test that failed on them, once the test results are fetched.
fn search(of: &Search) -> Option<Searched> {
    let Some(found) = tested(&of.months) else {
        return Some(Searched { fetching: Some("the test results".into()), ..Searched::default() });
    };
    let problem = "Some of the test results could not be fetched or read, so tests which failed in them are not searched.";
    Some(Searched { reasons: super::search_tests(found.runs(), &of.query), fetching: None, problem: found.problems.then(|| problem.to_string()) })
}

/// The tests that failed most, of a branch or all of them, over a month or on a day. Runs are
/// counted by when they ran, which may be after their commit.
fn period(of: &Period) -> Option<View> {
    let found = tested(std::slice::from_ref(&of.month))?;
    let period = of.day.as_deref().unwrap_or(&of.month);
    Some(views::summary(&super::runs_in(found.runs(), &of.branch, period), found.problems))
}

/// The tests that failed most, of a branch over a year, by week.
fn year(of: &BranchYear) -> Option<View> {
    let found = tested(&of.months)?;
    let starts = model::week_starts(of.year, &of.today);
    Some(views::year(&super::runs_in(found.runs(), &of.branch, ""), &starts, found.problems))
}

/// A test target: each time it failed, on any branch, in the test results there are.
fn page(of: &Page) -> Option<View> {
    let target = super::path_target(&of.rest);
    let mut page = views::page_head(&target);
    match tested(&of.months) {
        None => page.push(Node::Fetching("the test results".into())),
        Some(found) => {
            let runs = found.runs().collect::<Vec<_>>();
            page.extend(views::page(&target, &runs, of.year, &model::week_starts(of.year, &of.today), found.problems));
        }
    }
    Some(page)
}

/// The steps to the page of a test target.
fn crumbs(of: &Page) -> Option<Vec<Crumb>> {
    Some(vec![(of.year.to_string(), Some(Route::Year(Some(of.year)).href())), ("tests".into(), None), (super::path_target(&of.rest), None)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crusti_sdk::data::Given;
    use serde_json::json;

    /// A month of test results in which `//a:test` failed once, on `c0ffee1` of `main`.
    const MONTH: &str = r#"{"runs": [{"sha": "c0ffee1234", "branch": "main", "workflow": "Checks", "run_id": "7", "created_at": "2026-03-02T10:00:00Z",
        "tests": {"total": 3, "failed": 1}, "failed": [{"job": "tsan", "target": "//a:test", "log": "https://logs.example/1"}]}]}"#;

    #[test]
    fn it_says_what_it_fills_and_reads() {
        let manifest = PLUGIN.manifest();
        assert_eq!(manifest.name, "junit");
        assert_eq!(manifest.answers, [slot::PERIOD, slot::YEAR, slot::CELL, slot::SHOWN, slot::SEARCH, slot::PAGE, slot::CRUMBS]);
        assert_eq!(manifest.data.iter().map(|data| (data.kind.as_str(), data.at.as_str())).collect::<Vec<_>>(), [("junit/tests", "junit/months/")]);
        assert_eq!(manifest.section.map(|section| (section.name, section.rest)), Some(("test".to_string(), true)));
        assert_eq!(manifest.column.map(|column| column.title), Some("Tests".to_string()));
    }

    #[test]
    fn a_slot_has_nothing_until_its_test_results_are_given() {
        let period = json!({ "month": "2026-03", "branch": "main" });
        crusti_sdk::data::read();
        assert_eq!(PLUGIN.ask(slot::PERIOD, &period), None);
        // What it read is what the core then fetches.
        assert_eq!(crusti_sdk::data::read(), [("junit/tests".to_string(), "2026-03".to_string())]);
        crusti_sdk::data::give("junit/tests", "2026-03", Given::Loaded(MONTH.into()));
        let view: View = serde_json::from_value(PLUGIN.ask(slot::PERIOD, &period).unwrap()).unwrap();
        assert!(matches!(&view[0], Node::Heading { text, .. } if text == "Failed tests"), "{view:?}");
        // The page of a test target says it is fetching, and its steps need nothing.
        let page = json!({ "rest": "a:test", "months": ["2026-03", "2026-04"], "year": 2026, "today": "2026-04-02" });
        let fetching: View = serde_json::from_value(PLUGIN.ask(slot::PAGE, &page).unwrap()).unwrap();
        assert!(fetching.iter().any(|node| matches!(node, Node::Fetching(_))), "{fetching:?}");
        let crumbs: Vec<Crumb> = serde_json::from_value(PLUGIN.ask(slot::CRUMBS, &page).unwrap()).unwrap();
        assert_eq!(crumbs.last(), Some(&("//a:test".to_string(), None)));
        // A month with no test results is left out, and one that could not be had is said.
        crusti_sdk::data::give("junit/tests", "2026-04", Given::Missing);
        let found: View = serde_json::from_value(PLUGIN.ask(slot::PAGE, &page).unwrap()).unwrap();
        assert!(!found.iter().any(|node| matches!(node, Node::Fetching(_))), "{found:?}");
        crusti_sdk::data::give("junit/tests", "2026-04", Given::Failed);
        assert!(tested(&["2026-03".to_string(), "2026-04".to_string()]).is_some_and(|tested| tested.problems && tested.months.len() == 1));
    }

    #[test]
    fn it_searches_and_fills_the_column_of_a_table_of_commits() {
        crusti_sdk::data::give("junit/tests", "2026-05", Given::Loaded(MONTH.replace("2026-03", "2026-05")));
        let searching: Searched = serde_json::from_value(PLUGIN.ask(slot::SEARCH, &json!({ "months": ["2026-05", "2026-06"], "query": "a:test" })).unwrap()).unwrap();
        assert_eq!(searching.fetching.as_deref(), Some("the test results"));
        let searched: Searched = serde_json::from_value(PLUGIN.ask(slot::SEARCH, &json!({ "months": ["2026-05"], "query": "a:test" })).unwrap()).unwrap();
        assert_eq!(searched.reasons.iter().map(|(commit, _)| commit.clone()).collect::<Vec<_>>(), [("main".to_string(), "c0ffee1".to_string())]);
        let commits = json!({ "months": ["2026-05"], "branch": "main", "today": "2026-05-20T00:00:00Z" });
        let shown: std::collections::HashMap<String, u64> = serde_json::from_value(PLUGIN.ask(slot::SHOWN, &commits).unwrap()).unwrap();
        assert_eq!(shown.keys().collect::<Vec<_>>(), ["c0ffee1"]);
        let cell = json!({ "commits": commits, "commit": { "sha": "c0ffee1234", "checks": { "Checks": ["failure"] }, "runs": { "Checks": ["7"] } } });
        let view: View = serde_json::from_value(PLUGIN.ask(slot::CELL, &cell).unwrap()).unwrap();
        assert!(!view.is_empty());
        // Arguments that are not what a slot takes get no answer.
        assert_eq!(PLUGIN.ask(slot::CELL, &json!(7)), None);
    }
}
