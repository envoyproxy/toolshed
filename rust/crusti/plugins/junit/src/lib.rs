//! The test results of runs, as `ci/junit/index.py` in Envoy indexes them by month.
//!
//! JUnit is a plugin that is built on its own: `plugin` is what it tells the core and how it
//! fills CI's pages, and the crate in `plugin/` exports that as the wasm file the site loads.
//! This crate is a library, so that the `oncall` command can read test results with it, and
//! other plugins can name its requests. It depends on the SDK only.

pub mod plugin;
pub mod views;

use crusti_sdk::model::{Commit, Files, Kind, Named, Reason, bad_runs, fingerprint, forge, string_or_number, week_of, words_match};
use crusti_sdk::view::Icon;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// The test results of a month, as a kind of data.
pub const TESTS: Kind = Kind("junit/tests");
/// Where the test results are kept: one file per month.
pub const FILES: Files = Files { at: "junit/months/", named: Named::Each };
/// Every kind the plugin keeps as files, with where. The plugin registers exactly these.
pub const KEPT: [(Kind, Files); 1] = [(TESTS, FILES)];

/// A request for whoever knows where logs are kept. Its arguments are the link to a `log`. The
/// answer is the `Icon` to mark that link with, from a plugin that knows the place.
pub const LOG_MARK: &str = "junit/log-mark";

/// What the link to a log is marked with: the first answer to `LOG_MARK` that is an icon with
/// something to draw, if there is one.
pub fn log_mark(log: &str) -> Option<Icon> {
    let drawn = |icon| serde_json::from_value(icon).ok().filter(|icon: &Icon| !icon.paths.is_empty());
    crusti_sdk::ask::first_that(LOG_MARK, &serde_json::json!({ "log": log }), drawn)
}

/// A request to this plugin, from a plugin that needs or wants it: the runs of some commits,
/// and some runs by their ids, from the test results of some months. Its arguments are a
/// `RunsOf`, and the answer is a `Runs`. There is no answer if this plugin is not there.
pub const RUNS: &str = "junit/runs";

/// Which runs `RUNS` is asked for: those of `branch` on the commits `shas`, each by at least
/// the first seven characters of its sha, and those with the `ids`, on any branch. They are
/// looked for in the test results of `months`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunsOf {
    pub months: Vec<String>,
    pub branch: String,
    pub shas: Vec<String>,
    pub ids: Vec<String>,
}

/// The answer to `RUNS`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Runs {
    /// Whether the test results are still being fetched. Nothing else is said until they are.
    pub fetching: bool,
    pub runs: Vec<TestRun>,
    /// The months whose test results could not be fetched or read.
    pub unread: Vec<String>,
    /// The months that have no test results.
    pub missing: Vec<String>,
    /// The months whose test results are from before they last changed.
    pub old: Vec<String>,
}

/// The runs asked for, of those in some test results.
pub fn runs_asked<'a>(runs: impl IntoIterator<Item = &'a TestRun>, of: &RunsOf) -> Vec<TestRun> {
    let on = |run: &TestRun| run.branch == of.branch && of.shas.iter().any(|sha| sha.get(..7).is_some_and(|sha| run.sha.starts_with(sha)));
    runs.into_iter().filter(|run| on(run) || of.ids.contains(&run.run_id)).cloned().collect()
}

/// The runs of a month whose test results are kept, as `junit/months/<month>.json`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct TestMonth {
    pub month: String,
    pub runs: Vec<TestRun>,
}

/// A run, and what its tests said.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct TestRun {
    #[serde(deserialize_with = "string_or_number")]
    pub run_id: String,
    pub workflow: String,
    pub sha: String,
    pub branch: String,
    pub created_at: String,
    /// The run on the forge.
    pub url: String,
    /// Whether some of the run could not be looked at.
    pub incomplete: bool,
    /// What was tested, if anything was.
    pub tests: Option<TestCounts>,
    pub failed: Vec<TestFailure>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct TestCounts {
    pub targets: u32,
    pub cases: u32,
    pub seconds: f64,
    pub failed: u32,
}

/// What a test target is in a link to it: its name, as Bazel has it, without the `//` it starts
/// with, if it does, which one of another repository (`@repo//pkg:name`) does not.
pub fn target_path(target: &str) -> &str {
    target.strip_prefix("//").unwrap_or(target)
}

/// The test target which a link to it is to, as `target_path` has it: one of another
/// repository as it is, which is what starts with `@` and has the `//` of its own, as a package
/// of this one whose name starts with `@` does not.
pub fn path_target(path: &str) -> String {
    if path.starts_with('@') && path.contains("//") { path.to_string() } else { format!("//{path}") }
}

/// A target which failed in a job, in some or all of its shards.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct TestFailure {
    pub target: String,
    pub job: String,
    /// How many shards it was run in, and how many of them failed.
    pub shards: u32,
    pub failed_shards: u32,
    pub cases: Vec<String>,
    pub message: String,
    /// Where the log of its run is, if it is known, and an `https://` URL: anything else is
    /// dropped, as it is not followed.
    #[serde(deserialize_with = "https_url")]
    pub log: Option<String>,
}

/// An `https://` URL, of something, if that is what it is, as anything else is not linked to;
/// nor is it a reason that the rest cannot be read.
fn https_url<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value.as_str().filter(|url| is_https(url)).map(String::from))
}

/// Whether it is an `https://` URL, of somewhere, with nothing in it which is not printable.
fn is_https(url: &str) -> bool {
    url.strip_prefix("https://").is_some_and(|rest| {
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        !host.is_empty() && rest.chars().all(|c| c.is_ascii_graphic())
    })
}

impl TestRun {
    /// Whether tests ran, and none failed.
    pub fn all_passed(&self) -> bool {
        !self.incomplete && self.tests.as_ref().is_some_and(|t| t.targets > 0 && t.failed == 0)
    }

    /// The run on the forge, if its URL is one there.
    pub fn run_url(&self) -> Option<&str> {
        forge().link(&self.url)
    }

    /// The commit on the forge, from where the run's URL says it is, if that is on the forge.
    pub fn commit_url(&self) -> Option<String> {
        forge().commit_of_run(self.run_url()?, &self.sha)
    }

    /// Its commit's first seven characters, as some runs only have that much of it.
    pub fn short(&self) -> String {
        self.sha.chars().take(7).collect()
    }
}

/// Why commits are found by what is searched for, of the tests which failed on them: a test
/// target, or the cases of it which did. Each by its branch and the first seven characters of
/// its sha.
pub fn search_tests<'a>(runs: impl IntoIterator<Item = &'a TestRun>, query: &str) -> Vec<((String, String), Reason)> {
    let mut found = Vec::new();
    for run in runs {
        for failure in &run.failed {
            let what = if words_match(&failure.target, query) {
                failure.target.clone()
            } else {
                let cases: Vec<&str> = failure.cases.iter().filter(|c| words_match(c, query)).map(String::as_str).collect();
                if cases.is_empty() {
                    continue;
                }
                cases.join(", ")
            };
            let reason = Reason { place: format!("{}/{}", run.workflow, failure.job), what, url: run.run_url().map(String::from) };
            found.push(((run.branch.clone(), run.short()), reason));
        }
    }
    found
}

/// A fingerprint of what the tests of each commit of a branch said, by the first seven
/// characters of its sha, of those which were tested, to tell which changed.
pub fn tests_shown(runs: &[&TestRun], branch: &str) -> HashMap<String, u64> {
    let mut tests: HashMap<String, Vec<&TestRun>> = HashMap::new();
    for run in runs.iter().filter(|run| run.branch == branch) {
        tests.entry(run.short()).or_default().push(run);
    }
    tests.into_iter().map(|(sha, runs)| (sha, fingerprint(&runs))).collect()
}

/// The runs which tested a commit of a branch, found by its first seven characters.
pub fn runs_of_commit<'a>(runs: impl IntoIterator<Item = &'a TestRun>, branch: &str, sha: &str) -> Vec<TestRun> {
    let short: String = sha.chars().take(7).collect();
    runs.into_iter().filter(|run| run.branch == branch && run.sha.starts_with(&short)).cloned().collect()
}

/// How often a target failed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TestTally {
    pub target: String,
    pub failed: u32,
    /// When it last did.
    pub last: String,
    /// The jobs it did in.
    pub jobs: Vec<String>,
}

/// The targets which failed in these runs, those which failed most first.
pub fn most_failed_tests<'a>(runs: impl IntoIterator<Item = &'a TestRun>) -> Vec<TestTally> {
    let mut by: BTreeMap<String, TestTally> = BTreeMap::new();
    for run in runs {
        for failure in &run.failed {
            let tally = by
                .entry(failure.target.clone())
                .or_insert_with(|| TestTally { target: failure.target.clone(), ..Default::default() });
            tally.failed += 1;
            if run.created_at > tally.last {
                tally.last = run.created_at.clone();
            }
            if !tally.jobs.contains(&failure.job) {
                tally.jobs.push(failure.job.clone());
            }
        }
    }
    let mut tallies: Vec<TestTally> = by.into_values().collect();
    for tally in &mut tallies {
        tally.jobs.sort();
    }
    tallies.sort_by(|a, b| b.failed.cmp(&a.failed).then_with(|| a.target.cmp(&b.target)));
    tallies
}

/// Each time a target failed in these runs, newest first.
pub fn occurrences<'a>(
    runs: impl IntoIterator<Item = &'a TestRun>,
    target: &str,
) -> Vec<(&'a TestRun, &'a TestFailure)> {
    let mut found: Vec<(&TestRun, &TestFailure)> = runs
        .into_iter()
        .flat_map(|run| run.failed.iter().map(move |f| (run, f)))
        .filter(|(_, f)| f.target == target)
        .collect();
    found.sort_by(|a, b| b.0.created_at.cmp(&a.0.created_at));
    found
}

/// The workflows of a commit which failed though none of the tests of the runs which did failed,
/// which is most likely something other than the tests. Only those whose failed runs are known,
/// and all of whose test results there are, can be said to be.
pub fn failed_without_tests(commit: &Commit, runs: &[TestRun]) -> Vec<String> {
    commit
        .checks
        .keys()
        .filter(|workflow| commit.not_green(Some(workflow.as_str())))
        .filter(|workflow| {
            let Some(bad) = bad_runs(commit, workflow).filter(|bad| !bad.is_empty()) else {
                return false;
            };
            bad.iter().all(|id| runs.iter().any(|r| &r.run_id == id && r.all_passed()))
        })
        .cloned()
        .collect()
}

/// The runs of a branch, or of all of them, in a period (`YYYY-MM` or `YYYY-MM-DD`), by when
/// they were, which may be after their commit.
pub fn runs_in<'a>(runs: impl IntoIterator<Item = &'a TestRun>, branch: &str, period: &str) -> Vec<&'a TestRun> {
    runs.into_iter().filter(|r| (branch.is_empty() || r.branch == branch) && r.created_at.starts_with(period)).collect()
}

/// How many of these runs have test results.
pub fn with_tests(runs: &[&TestRun]) -> usize {
    runs.iter().filter(|r| r.tests.is_some()).count()
}

/// How many times a target failed in each of the weeks that start on these days.
pub fn failed_by_week(starts: &[String], runs: &[&TestRun], target: &str) -> Vec<u32> {
    let mut counts = vec![0u32; starts.len()];
    for (run, _) in occurrences(runs.iter().copied(), target) {
        if let Some(week) = week_of(starts, &run.created_at) {
            counts[week] += 1;
        }
    }
    counts
}

/// How many tests failed, as it is said wherever they are listed.
pub fn failed_count(n: usize) -> String {
    format!("{n} failed")
}

/// Which of a target's shards failed, if it has more than one: `, 2 of 4 shards`.
pub fn shards(failure: &TestFailure) -> String {
    if failure.shards > 1 { format!(", {} of {} shards", failure.failed_shards, failure.shards) } else { String::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_is_marked_by_the_first_answer_that_is_an_icon() {
        use serde_json::json;
        assert_eq!(log_mark("https://logs.example/1"), None);
        // Neither of these is an icon with something to draw, so they are passed over.
        crusti_sdk::ask::host(|_, _, skip| [json!(true), json!({})].get(skip as usize).cloned());
        assert_eq!(log_mark("https://logs.example/1"), None);
        crusti_sdk::ask::host(|name, args, skip| match skip {
            0 => Some(json!(true)),
            1 => Some(json!({})),
            2 => (name == LOG_MARK && args["log"] == "https://logs.example/1").then(|| json!({ "paths": ["M0 0"] })),
            _ => None,
        });
        assert_eq!(log_mark("https://logs.example/1").map(|icon| icon.paths), Some(vec!["M0 0".to_string()]));
        assert_eq!(log_mark("https://logs.example/2"), None);
    }

    #[test]
    fn a_target_is_what_its_link_is_to() {
        for target in ["//test/integration:some_test", "//:top", "@envoy_api//test:foo", "@repo//:x", "//@scope/pkg:t", "//@scope:t"] {
            assert_eq!(path_target(target_path(target)), target);
        }
        assert_eq!(target_path("//test/integration:some_test"), "test/integration:some_test");
        assert_eq!(target_path("@envoy_api//test:foo"), "@envoy_api//test:foo");
    }

    #[test]
    fn only_https_logs_are_kept() {
        let log = |log: &str| -> Option<String> {
            let failure: TestFailure = serde_json::from_str(&format!(r#"{{"target": "//test:a", "log": {log}}}"#)).unwrap();
            assert_eq!(failure.target, "//test:a");
            failure.log
        };
        assert_eq!(log(r#""https://logs.example/invocation/1?x=y#z""#).as_deref(), Some("https://logs.example/invocation/1?x=y#z"));
        for dropped in [
            r#""http://logs.example/1""#,
            r#""javascript:alert(1)""#,
            r#""HTTPS://logs.example/1""#,
            r#""https://""#,
            r#""https:///path""#,
            r#""https://logs.example/a b""#,
            r#""//logs.example/1""#,
            r#""/relative""#,
            "\"\"",
            "null",
            "1",
            "[]",
        ] {
            assert_eq!(log(dropped), None, "{dropped}");
        }
        let none: TestFailure = serde_json::from_str(r#"{"target": "//test:a"}"#).unwrap();
        assert_eq!(none.log, None);
    }

    #[test]
    fn tests_are_found_by_commit() {
        let month: TestMonth = serde_json::from_str(
            r#"{"month": "2026-12", "runs": [
                {"run_id": 1, "workflow": "Envoy/Checks", "sha": "abcdef0123", "branch": "main",
                 "tests": {"targets": 10, "failed": 0}},
                {"run_id": "2", "workflow": "Envoy/Prechecks", "sha": "abcdef0", "branch": "main",
                 "url": "https://github.com/envoyproxy/envoy/actions/runs/2",
                 "tests": {"targets": 3, "failed": 1},
                 "failed": [{"target": "//test:a", "job": "format", "cases": ["A.b"]}]},
                {"run_id": 3, "workflow": "Envoy/Checks", "sha": "abcdef0123", "branch": "release/v1.40"}]}"#,
        )
        .unwrap();
        let runs = &runs_of_commit(&month.runs, "main", "abcdef0123456");
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[1].commit_url().unwrap(), "https://github.com/envoyproxy/envoy/commit/abcdef0");
        assert_eq!(runs[0].commit_url(), None);
        // Nor of a run whose link is not to the forge, which is not followed.
        for url in ["javascript:alert(1)//x/actions/1", "https://github.com.evil/x/y/actions/runs/1", ""] {
            let run = TestRun { url: url.into(), sha: "abcdef0".into(), ..TestRun::default() };
            assert_eq!((run.run_url(), run.commit_url()), (None, None), "{url}");
        }
        assert!(runs[0].all_passed());
        assert!(!runs[1].all_passed());
        assert_eq!(runs[1].failed[0].cases, vec!["A.b"]);
        let commit = Commit {
            sha: "abcdef0123".into(),
            checks: [
                ("Envoy/Checks".to_string(), vec!["failure".to_string()]),
                ("Envoy/Prechecks".to_string(), vec!["failure".to_string()]),
                ("Envoy/Verify".to_string(), vec!["failure".to_string()]),
            ]
            .into_iter()
            .collect(),
            runs: [
                ("Envoy/Checks".to_string(), vec!["1".to_string()]),
                ("Envoy/Prechecks".to_string(), vec!["2".to_string()]),
                ("Envoy/Verify".to_string(), vec!["4".to_string()]),
            ]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        assert_eq!(failed_without_tests(&commit, runs), vec!["Envoy/Checks"]);
        let untested = TestRun { incomplete: true, ..runs[0].clone() };
        assert!(failed_without_tests(&commit, &[untested]).is_empty());
        // Only the retry, which passed, was tested, which says nothing of the run which failed.
        let retried = Commit {
            checks: [("Envoy/Checks".to_string(), vec!["failure".to_string(), "success".to_string()])].into_iter().collect(),
            runs: [("Envoy/Checks".to_string(), vec!["5".to_string(), "1".to_string()])].into_iter().collect(),
            ..commit.clone()
        };
        assert!(failed_without_tests(&retried, runs).is_empty());
        // Nor can it be said without the ids of the runs.
        let unknown = Commit { runs: Default::default(), ..commit };
        assert!(failed_without_tests(&unknown, runs).is_empty());
    }

    #[test]
    fn tests_which_failed_most_first() {
        let failure = |target: &str, job: &str| TestFailure { target: target.into(), job: job.into(), ..Default::default() };
        let runs = vec![
            TestRun {
                created_at: "2026-11-20T01:00:00Z".into(),
                failed: vec![failure("//a", "tsan"), failure("//b", "asan")],
                ..Default::default()
            },
            TestRun {
                created_at: "2026-11-21T01:00:00Z".into(),
                failed: vec![failure("//b", "tsan"), failure("//c", "asan")],
                ..Default::default()
            },
        ];
        let tallies = most_failed_tests(&runs);
        assert_eq!(tallies.iter().map(|t| t.target.as_str()).collect::<Vec<_>>(), vec!["//b", "//a", "//c"]);
        assert_eq!(tallies[0].failed, 2);
        assert_eq!(tallies[0].jobs, vec!["asan", "tsan"]);
        assert_eq!(tallies[0].last, "2026-11-21T01:00:00Z");
        let b = occurrences(&runs, "//b");
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].0.created_at, "2026-11-21T01:00:00Z");
        assert_eq!(b[0].1.job, "tsan");
        assert_eq!(occurrences(&runs, "//a").len(), 1);
        let starts = vec!["2026-11-19".to_string(), "2026-11-21".to_string()];
        let all: Vec<&TestRun> = runs.iter().collect();
        assert_eq!(failed_by_week(&starts, &all, "//b"), vec![1, 1]);
        assert_eq!(failed_by_week(&starts, &all, "//z"), vec![0, 0]);
        assert_eq!(runs_in(&runs, "", "2026-11-21").len(), 1);
        assert_eq!(runs_in(&runs, "main", "2026-11").len(), 0);
        assert_eq!(with_tests(&all), 0);
        let sharded = TestFailure { shards: 4, failed_shards: 2, ..Default::default() };
        assert_eq!(shards(&sharded), ", 2 of 4 shards");
        assert_eq!(shards(&TestFailure::default()), "");
    }

    #[test]
    fn what_is_shown_of_a_commit_is_of_its_branch_and_changes_with_its_tests() {
        let tested = |branch: &str, failed: u32| TestRun {
            sha: "aaaaaaa111".into(),
            branch: branch.into(),
            tests: Some(TestCounts { targets: 3, failed, ..TestCounts::default() }),
            ..TestRun::default()
        };
        let (passed, failed, elsewhere) = (tested("main", 0), tested("main", 1), tested("release/v1", 2));
        let shown = tests_shown(&[&passed], "main");
        // By the first seven characters of the sha.
        assert_eq!(shown.keys().collect::<Vec<_>>(), ["aaaaaaa"]);
        // A run on another branch changes nothing, and a change in what failed does.
        assert_eq!(tests_shown(&[&passed, &elsewhere], "main"), shown);
        assert_ne!(tests_shown(&[&failed], "main"), shown);
        assert!(tests_shown(&[&elsewhere], "main").is_empty());
    }

    #[test]
    fn commits_are_found_by_the_test_or_case_which_failed() {
        let november: crusti_sdk::model::Report = serde_json::from_str(
            r#"{"repo": "envoyproxy/envoy", "branches": {"main": {"history": [
                {"sha": "aaa1111000", "date": "2026-11-01T10:00:00Z", "title": "deps: Bump a thing"},
                {"sha": "bbb2222000", "date": "2026-11-02T10:00:00Z", "title": "http: Fix it"}]}}}"#,
        )
        .unwrap();
        let month: TestMonth = serde_json::from_str(
            r#"{"runs": [{"run_id": 9, "workflow": "Envoy/Checks", "sha": "aaa1111", "branch": "main",
                          "url": "https://github.com/envoyproxy/envoy/actions/runs/9",
                          "failed": [{"target": "//test/a:b_test", "job": "msan",
                                      "cases": ["Pool.NoInitialStreams", "Pool.Other"]}]},
                         {"run_id": 10, "workflow": "Envoy/Checks", "sha": "fff9999", "branch": "main",
                          "failed": [{"target": "//test/a:b_test", "job": "msan"}]},
                         {"run_id": 11, "workflow": "Envoy/Checks", "sha": "bbb2222", "branch": "main",
                          "url": "javascript:alert(1)",
                          "failed": [{"target": "//test/a:b_test", "job": "tsan"}]}]}"#,
        )
        .unwrap();
        let found = |query: &str| -> Vec<(String, Vec<Reason>)> {
            let reasons = search_tests(&month.runs, query);
            crusti_sdk::model::search(&[("2026-11", &november)], reasons, query).into_iter().map(|f| (f.commit.short(), f.reasons)).collect()
        };
        let reason = |place: &str, what: &str, run: Option<&str>| Reason {
            place: place.into(),
            what: what.into(),
            url: run.map(|id| format!("https://github.com/envoyproxy/envoy/actions/runs/{id}")),
        };
        assert_eq!(found("noinitialstreams"), vec![("aaa1111".into(), vec![reason("Envoy/Checks/msan", "Pool.NoInitialStreams", Some("9"))])]);
        // Not a commit of any report, and a run whose link is not to GitHub.
        assert_eq!(
            found("b_test"),
            vec![
                ("bbb2222".into(), vec![reason("Envoy/Checks/tsan", "//test/a:b_test", None)]),
                ("aaa1111".into(), vec![reason("Envoy/Checks/msan", "//test/a:b_test", Some("9"))]),
            ]
        );
    }
}
