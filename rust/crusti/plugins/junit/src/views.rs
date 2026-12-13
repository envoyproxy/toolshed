//! What JUnit shows, as views for the core to render. Nothing here touches the browser: each
//! function is given the test results it is of.

use super::{TestFailure, TestRun, TestTally, shards};
use crusti_sdk::chart::{self, Point};
use crusti_sdk::model::{self, Commit, when};
use crusti_sdk::route::{Claim, Route};
use crusti_sdk::view::{Cell, Fold, Head, Item, Link, LinkLook, Node, Shade, Table, TableLook, Tone, View, safe_href};

/// Where a test target is: `#/test/<package>:<target>`, which is its name as Bazel has it,
/// without the `//` it starts with.
pub const CLAIM: Claim = Claim { name: "test", rest: true };

/// The link to a test target, if it has a name.
fn href(target: &str) -> Option<String> {
    CLAIM.href(super::target_path(target))
}

fn test_link(target: &str) -> Node {
    Node::Link(Link { href: href(target), text: target.into(), title: Some(target.into()), look: LinkLook::Code, ..Link::default() })
}

/// The link to the log that says why a test failed, if there is one. Whatever answers `LOG_MARK`
/// gives it an icon, if it knows where the log is.
fn log_link(failure: &TestFailure) -> Option<Node> {
    // Only a log the core will link to. The core draws nothing for any other.
    let log = failure.log.clone().filter(|log| safe_href(log))?;
    let icon = super::log_mark(&log);
    Some(Node::Link(Link { href: Some(log), text: "log".into(), title: Some("Test log".into()), look: LinkLook::Pill, icon, ..Link::default() }))
}

/// A target that failed: its link and log, then the job and cases it failed in, then `aside`,
/// then its message.
fn test_failure(f: &TestFailure, aside: Option<String>) -> Item {
    let cases = if f.cases.is_empty() { String::new() } else { format!(": {}", f.cases.join(", ")) };
    // The job and shards, if either is known.
    let of = format!("{}{}", f.job, shards(f));
    let of = of.strip_prefix(", ").unwrap_or(&of);
    let of = if of.is_empty() { String::new() } else { format!(" ({of})") };
    let detail = if of.is_empty() { f.cases.join(", ") } else { format!("{}{cases}", of.trim_start()) };
    Item {
        head: std::iter::once(test_link(&f.target)).chain(log_link(f)).collect(),
        lines: [Some(detail).filter(|detail| !detail.is_empty()), aside].into_iter().flatten().collect(),
        message: Some(f.message.clone()).filter(|message| !message.is_empty()),
    }
}

/// The tests that failed, folded under how many. Each has what is said after it, if anything.
/// `more` says that there are others. With a `key` the fold stays open when the page is drawn
/// again. A key starts with the name of the plugin that gives it, and a `/`.
pub fn failed_tests(failures: Vec<(TestFailure, Option<String>)>, count: usize, more: Option<String>, key: Option<String>) -> Node {
    Node::Fold(Fold {
        key,
        summary: super::failed_count(count),
        tone: Tone::Failed,
        items: failures.into_iter().map(|(failure, aside)| test_failure(&failure, aside)).collect(),
        more,
    })
}

/// What the tests of a commit's runs said.
pub fn tests_of(commit: &Commit, runs: &[TestRun]) -> View {
    if runs.is_empty() {
        return Vec::new();
    }
    let failed: Vec<TestFailure> = runs.iter().flat_map(|r| r.failed.clone()).collect();
    let targets: u32 = runs.iter().filter_map(|r| r.tests.as_ref()).map(|t| t.targets).sum();
    let other = super::failed_without_tests(commit, runs);
    let tag = (!other.is_empty()).then(|| Node::Tag { text: "no test failed".into(), title: format!("{} failed, though none of its tests did", other.join(", ")), color: None });
    let said = if failed.is_empty() {
        Node::Muted(if targets > 0 { format!("{targets} passed") } else { String::new() })
    } else {
        let count = failed.len();
        // Keyed, so it stays open when the test results are fetched again. The branch is in
        // the key because a search lists the same commit on more than one branch.
        let branch = runs.first().map(|run| run.branch.as_str()).unwrap_or_default();
        failed_tests(failed.into_iter().map(|failure| (failure, None)).collect(), count, None, Some(format!("junit/tests {branch} {}", commit.sha)))
    };
    std::iter::once(said).chain(tag).collect()
}

/// That some test results are missing from what is shown.
fn problem(problems: bool) -> Option<Node> {
    problems.then(|| Node::problem("Some of the test results could not be fetched or read."))
}

fn failed_count(tally: &TestTally, most: f64) -> Cell {
    Cell::Count { text: tally.failed.to_string(), shade: Some(Shade::Failed), value: f64::from(tally.failed), most }
}

/// The tests that failed most in these runs, over a month or on a day.
pub fn summary(runs: &[&TestRun], problems: bool) -> View {
    let tallies = super::most_failed_tests(runs.iter().copied());
    if tallies.is_empty() {
        return problem(problems).into_iter().collect();
    }
    let most = tallies.first().map_or(0.0, |t| f64::from(t.failed));
    let rows = tallies
        .iter()
        .take(15)
        .map(|t| vec![Cell::Of(vec![test_link(&t.target)]), failed_count(t, most), Cell::Muted(t.jobs.join(", ")), Cell::Muted(when(&t.last))])
        .collect();
    [Some(Node::Heading { text: "Failed tests".into(), tone: Tone::Failed, state: None, why: None, href: None }), problem(problems)]
        .into_iter()
        .flatten()
        .chain([
            Node::note(format!("Of {} runs whose tests were collected.", super::with_tests(runs))),
            Node::Table(Table { look: TableLook::Plain, head: vec![Head::text(""), Head::number("Failed"), Head::text("In"), Head::text("Last (UTC)")], rows, ..Table::default() }),
        ])
        .collect()
}

/// How many times a target failed, by week.
fn week_points(starts: &[String], runs: &[&TestRun], target: &str) -> Vec<Point> {
    starts
        .iter()
        .zip(super::failed_by_week(starts, runs, target))
        .map(|(start, failed)| Point { value: Some(f64::from(failed)), tip: format!("Week of {start}: failed {failed} times"), href: href(target) })
        .collect()
}

/// The tests that failed most in these runs over a year, by week. `starts` is the first day
/// of each week.
pub fn year(runs: &[&TestRun], starts: &[String], problems: bool) -> View {
    let tallies: Vec<TestTally> = super::most_failed_tests(runs.iter().copied()).into_iter().take(20).collect();
    if tallies.is_empty() {
        return problem(problems).into_iter().collect();
    }
    let series: Vec<Vec<Point>> = tallies.iter().map(|t| week_points(starts, runs, &t.target)).collect();
    let max = chart::scale(series.iter().flatten());
    let most = tallies.first().map_or(0.0, |t| f64::from(t.failed));
    let rows = tallies
        .iter()
        .zip(series)
        .map(|(t, points)| {
            let bars = Node::Bars { name: format!("{}, by week", t.target), points, most: max };
            vec![Cell::Of(vec![test_link(&t.target)]), failed_count(t, most), Cell::Of(vec![bars])]
        })
        .collect();
    let first: String = runs.iter().map(|r| r.created_at.as_str()).min().unwrap_or_default().chars().take(10).collect();
    let note = format!(
        "Of {} runs whose tests were collected, since {first}. The bars are how many times, by week, and share a scale, up to {max:.0}.",
        super::with_tests(runs)
    );
    [Some(Node::Heading { text: "Failed tests".into(), tone: Tone::Failed, state: None, why: None, href: None }), problem(problems)]
        .into_iter()
        .flatten()
        .chain([
            Node::note(note),
            Node::Table(Table { look: TableLook::Trends, head: vec![Head::text(""), Head::number("Failed"), Head::text("By week")], rows, ..Table::default() }),
        ])
        .collect()
}

/// What heads the page of a test target, whatever is known of it.
pub fn page_head(target: &str) -> View {
    vec![Node::Title { text: target.into(), code: true, literal: None }, Node::note("Each time it failed, in the runs whose tests were collected.")]
}

/// Each time a test target failed in these runs, on any branch. `starts` is the first day of
/// each week of `year`.
pub fn page(target: &str, runs: &[&TestRun], year: i32, starts: &[String], problems: bool) -> View {
    let seen = super::occurrences(runs.iter().copied(), target);
    if seen.is_empty() {
        return problem(problems).into_iter().chain([Node::note("It did not fail in any of the runs whose tests were collected.")]).collect();
    }
    let names: Vec<String> = seen.iter().map(|(run, _)| run.branch.clone()).collect();
    let by_branch = model::branch_order(&names, &crusti_sdk::core::branches())
        .into_iter()
        .map(|branch| {
            let on = seen.iter().filter(|(run, _)| run.branch == branch).count();
            vec![Cell::Name(branch), Cell::Count { text: on.to_string(), shade: None, value: 0.0, most: 0.0 }]
        })
        .collect();
    let labels = model::month_labels(starts.iter().map(String::as_str));
    let points = week_points(starts, runs, target);
    let rows = seen
        .iter()
        .map(|(run, failure)| {
            // The link finds its commit, because the run may be on a later day.
            let found = Link { href: Some(Route::Search { query: run.short() }.href()), text: when(&run.created_at), title: Some("Find its commit".into()), ..Link::default() };
            let links: View = [run.run_url().map(|href| Node::Run { href: href.to_string() }), log_link(failure)].into_iter().flatten().collect();
            let links = links.into_iter().flat_map(|link| [Node::text(" "), link]).skip(1).collect();
            let cases = std::iter::once(Node::Muted(failure.cases.join(", "))).chain(Some(failure.message.clone()).filter(|m| !m.is_empty()).map(Node::Message)).collect();
            vec![
                Cell::Of(vec![Node::Link(found)]),
                Cell::Of(vec![Node::text(run.branch.clone())]),
                Cell::Of(vec![Node::text(format!("{} · {}{}", run.workflow, failure.job, shards(failure)))]),
                Cell::Of(run.commit_url().map(|href| Node::Commit { href, sha: run.sha.clone() }).into_iter().collect()),
                Cell::Of(links),
                Cell::Of(cases),
            ]
        })
        .collect();
    let head = ["When (UTC)", "Branch", "In", "Commit", "", "Cases"].map(Head::text).to_vec();
    problem(problems)
        .into_iter()
        .chain([
            Node::Table(Table { look: TableLook::Plain, head: vec![Head::text(""), Head::number("Failed")], rows: by_branch, ..Table::default() }),
            Node::Heading { text: format!("By week, in {year}"), tone: Tone::Plain, state: None, why: None, href: None },
            Node::Columns { name: "How many times it failed, by week".into(), points, labels },
            Node::Heading { text: "Each time".into(), tone: Tone::Plain, state: None, why: None, href: None },
            Node::Table(Table { look: TableLook::Events, head, rows, ..Table::default() }),
        ])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TestMonth;

    fn runs() -> Vec<TestRun> {
        let month: TestMonth = serde_json::from_str(
            r#"{"runs": [
                {"run_id": 1, "workflow": "Envoy/Checks", "sha": "aaa1111000", "branch": "main", "created_at": "2026-11-02T10:00:00Z",
                 "tests": {"targets": 40},
                 "failed": [{"target": "//test:a", "job": "linux", "cases": ["One", "Two"], "message": "boom", "log": "https://logs.example/1"}]},
                {"run_id": 2, "workflow": "Envoy/Checks", "sha": "bbb2222000", "branch": "main", "created_at": "2026-11-03T10:00:00Z",
                 "tests": {"targets": 40},
                 "failed": [{"target": "//test:a", "job": "linux"}, {"target": "//test:b", "job": "mac"}]},
                {"run_id": 3, "workflow": "Envoy/Checks", "sha": "ccc3333000", "branch": "main", "created_at": "2026-11-04T10:00:00Z",
                 "tests": {"targets": 40}}]}"#,
        )
        .unwrap();
        month.runs
    }

    fn link(target: &str) -> Node {
        let href = Some(format!("#/test/{}", target.trim_start_matches("//")));
        Node::Link(Link { href, text: target.into(), title: Some(target.into()), look: LinkLook::Code, ..Link::default() })
    }

    #[test]
    fn a_failed_test_is_an_item_with_its_log_and_what_it_failed_in() {
        let runs = runs();
        let failure = runs[0].failed[0].clone();
        let Node::Fold(fold) = failed_tests(vec![(failure, Some("also on main".into()))], 3, Some("and 2 more".into()), Some("junit/k".into())) else {
            panic!("not a fold");
        };
        assert_eq!((fold.key.as_deref(), fold.summary.as_str(), fold.more.as_deref()), (Some("junit/k"), "3 failed", Some("and 2 more")));
        assert_eq!(fold.tone, Tone::Failed);
        let log = Link { href: Some("https://logs.example/1".into()), text: "log".into(), title: Some("Test log".into()), look: LinkLook::Pill, ..Link::default() };
        let item = Item {
            head: vec![link("//test:a"), Node::Link(log)],
            lines: vec!["(linux): One, Two".into(), "also on main".into()],
            message: Some("boom".into()),
        };
        assert_eq!(fold.items, vec![item]);
    }

    #[test]
    fn a_log_the_core_will_not_link_to_is_left_out() {
        let mut failure = runs()[0].failed[0].clone();
        failure.log = Some("https://logs.example/a\\b".into());
        assert_eq!(test_failure(&failure, None).head, vec![link("//test:a")]);
    }

    #[test]
    fn a_commit_shows_how_many_passed_or_what_failed() {
        let runs = runs();
        let commit = Commit { sha: "bbb2222000".into(), ..Commit::default() };
        assert_eq!(tests_of(&commit, &[]), Vec::new());
        assert_eq!(tests_of(&commit, &runs[2..]), vec![Node::Muted("40 passed".into())]);
        let failed = tests_of(&commit, &runs[1..2]);
        let [Node::Fold(fold)] = failed.as_slice() else { panic!("not one fold: {failed:?}") };
        assert_eq!((fold.summary.as_str(), fold.items.len(), fold.key.as_deref()), ("2 failed", 2, Some("junit/tests main bbb2222000")));
    }

    #[test]
    fn the_summary_lists_the_most_failed_first() {
        let runs = runs();
        let all: Vec<&TestRun> = runs.iter().collect();
        let view = summary(&all, true);
        assert_eq!(view[0], Node::Heading { text: "Failed tests".into(), tone: Tone::Failed, state: None, why: None, href: None });
        assert_eq!(view[1], Node::problem("Some of the test results could not be fetched or read."));
        assert_eq!(view[2], Node::note("Of 3 runs whose tests were collected."));
        let Node::Table(table) = &view[3] else { panic!("not a table") };
        assert_eq!(table.head.len(), 4);
        let firsts: Vec<&Cell> = table.rows.iter().map(|row| &row[0]).collect();
        assert_eq!(firsts, vec![&Cell::Of(vec![link("//test:a")]), &Cell::Of(vec![link("//test:b")])]);
        assert_eq!(table.rows[0][1], Cell::Count { text: "2".into(), shade: Some(Shade::Failed), value: 2.0, most: 2.0 });
        assert_eq!(table.rows[1][1], Cell::Count { text: "1".into(), shade: Some(Shade::Failed), value: 1.0, most: 2.0 });
        // With nothing failed it says only that some results are missing, if they are.
        assert_eq!(summary(&all[2..], false), Vec::new());
        assert_eq!(summary(&all[2..], true), vec![Node::problem("Some of the test results could not be fetched or read.")]);
    }

    #[test]
    fn the_year_has_a_bar_per_week_on_a_shared_scale() {
        let runs = runs();
        let all: Vec<&TestRun> = runs.iter().collect();
        let starts = vec!["2026-10-25".to_string(), "2026-11-01".to_string()];
        let view = year(&all, &starts, false);
        let Node::Table(table) = view.last().unwrap() else { panic!("not a table") };
        assert_eq!(table.look, TableLook::Trends);
        let Cell::Of(bars) = &table.rows[0][2] else { panic!("not a chart") };
        let [Node::Bars { points, most, .. }] = bars.as_slice() else { panic!("not bars") };
        assert_eq!(points.iter().map(|point| point.value).collect::<Vec<_>>(), vec![Some(0.0), Some(2.0)]);
        assert_eq!(points[1].tip, "Week of 2026-11-01: failed 2 times");
        let Cell::Of(other) = &table.rows[1][2] else { panic!("not a chart") };
        let [Node::Bars { most: shared, .. }] = other.as_slice() else { panic!("not bars") };
        assert_eq!(most, shared);
    }

    #[test]
    fn the_page_of_a_target_lists_each_time_it_failed() {
        let runs = runs();
        let all: Vec<&TestRun> = runs.iter().collect();
        let starts = vec!["2026-11-01".to_string()];
        assert_eq!(page("//test:none", &all, 2026, &starts, false), vec![Node::note("It did not fail in any of the runs whose tests were collected.")]);
        let view = page("//test:a", &all, 2026, &starts, false);
        let Node::Table(by_branch) = &view[0] else { panic!("not a table") };
        assert_eq!(by_branch.rows, vec![vec![Cell::Name("main".into()), Cell::Count { text: "2".into(), shade: None, value: 0.0, most: 0.0 }]]);
        assert_eq!(view[1], Node::Heading { text: "By week, in 2026".into(), tone: Tone::Plain, state: None, why: None, href: None });
        let Node::Table(each) = view.last().unwrap() else { panic!("not a table") };
        assert_eq!((each.look, each.rows.len(), each.head.len()), (TableLook::Events, 2, 6));
        // The cases, then the message under them.
        let with_message = each.rows.iter().find(|row| row[5] == Cell::Of(vec![Node::Muted("One, Two".into()), Node::Message("boom".into())]));
        assert!(with_message.is_some(), "{:?}", each.rows);
    }
}
