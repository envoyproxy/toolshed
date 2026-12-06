//! Finding commits: by their sha or title, or by a workflow, job, test or test case which failed
//! on them.

use super::{Commit, GitHub, Report, TestRun, failure_of, job_labels};
use std::collections::{BTreeMap, HashMap};

/// Whether every word searched for is in a text, whatever their case.
pub fn words_match(text: &str, query: &str) -> bool {
    let text = text.to_lowercase();
    let query = query.trim().to_lowercase();
    !query.is_empty() && query.split_whitespace().all(|word| text.contains(word))
}

/// Whether a commit is one searched for: by the start of its sha, if what is searched for could
/// be one, or else by every word of it being in its title, whatever their case.
pub fn commit_matches(commit: &Commit, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return false;
    }
    if query.len() >= 4 && query.chars().all(|c| c.is_ascii_hexdigit()) && commit.sha.starts_with(&query) {
        return true;
    }
    words_match(&commit.title, &query)
}

/// What failed on a commit that it was found by: where (`Envoy/Checks/tsan`), what (`failed`, or
/// the test), and the run, if it is known.
#[derive(Clone, Debug, PartialEq, PartialOrd, Eq, Ord)]
pub struct Reason {
    pub place: String,
    pub what: String,
    pub url: Option<String>,
}

/// A commit which was found, and why, if it was by what failed on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// The month of the report it is in.
    pub month: String,
    pub branch: String,
    pub github: GitHub,
    pub commit: Commit,
    pub reasons: Vec<Reason>,
}

/// The commits, of these reports, on any branch, which match what is searched for, newest first.
pub fn search<'a>(
    reports: &[(&str, &Report)],
    runs: impl IntoIterator<Item = &'a TestRun>,
    query: &str,
) -> Vec<Found> {
    // Each commit, by its branch and short sha, as the test results know them, and why it was
    // found: by itself, or by what failed on it.
    let mut commits: HashMap<(String, String), (&str, &Report, &Commit)> = HashMap::new();
    let mut why: BTreeMap<(String, String), Vec<Reason>> = BTreeMap::new();
    for (month, report) in reports {
        for (branch, data) in &report.branches {
            for commit in &data.history {
                let id = (branch.clone(), commit.short());
                if commit_matches(commit, query) {
                    why.entry(id.clone()).or_default();
                }
                // A workflow searched for which was not green, unless the jobs which failed it
                // are known, as they are found below.
                for workflow in commit.checks.keys().filter(|w| words_match(w, query)) {
                    let Some((worst, passed)) = commit.worst(workflow) else { continue };
                    let failure = failure_of(&data.failures, &commit.sha, workflow);
                    if worst == "failure" && failure.is_some_and(|f| !f.jobs.is_empty()) {
                        continue;
                    }
                    // The run which went as it is said, and not a later one which passed.
                    let run_id = failure
                        .map(|f| f.run_id.clone())
                        .filter(|id| !id.is_empty() && worst == "failure")
                        .or_else(|| commit.worst_run(workflow));
                    let what = if passed { format!("{worst}, then passed") } else { worst.to_string() };
                    why.entry(id.clone()).or_default().push(Reason {
                        place: workflow.clone(),
                        what,
                        url: run_id.and_then(|id| report.github().run(&id)),
                    });
                }
                commits.insert(id, (month, report, commit));
            }
            for failure in &data.failures {
                for job in job_labels(failure) {
                    if words_match(&format!("{} {job}", failure.workflow), query) {
                        let id = (branch.clone(), failure.sha.chars().take(7).collect::<String>());
                        why.entry(id).or_default().push(Reason {
                            place: format!("{}/{job}", failure.workflow),
                            what: "failed".into(),
                            url: report.github().run(&failure.run_id).or_else(|| Some(report.github().checks(&failure.sha))),
                        });
                    }
                }
            }
        }
    }
    for run in runs {
        // A test target which failed, or the cases of it which did.
        for failure in &run.failed {
            let what = if words_match(&failure.target, query) {
                failure.target.clone()
            } else {
                let cases: Vec<&str> =
                    failure.cases.iter().filter(|c| words_match(c, query)).map(String::as_str).collect();
                if cases.is_empty() {
                    continue;
                }
                cases.join(", ")
            };
            why.entry((run.branch.clone(), run.short())).or_default().push(Reason {
                place: format!("{}/{}", run.workflow, failure.job),
                what,
                url: run.run_url().map(String::from),
            });
        }
    }
    let mut found: Vec<Found> = why
        .into_iter()
        .filter_map(|(id, mut reasons)| {
            let (month, report, commit) = commits.get(&id)?;
            reasons.sort();
            reasons.dedup();
            Some(Found {
                month: month.to_string(),
                branch: id.0,
                github: report.github(),
                commit: (*commit).clone(),
                reasons,
            })
        })
        .collect();
    found.sort_by(|a, b| b.commit.date.cmp(&a.commit.date).then_with(|| a.branch.cmp(&b.branch)));
    found
}

#[cfg(test)]
mod tests {
    use super::super::tests::report;
    use super::super::TestMonth;
    use super::*;

    #[test]
    fn commits_are_found_by_sha_or_title() {
        let commit = Commit { sha: "abc1234def".into(), title: "http: Fix the Upstream pool".into(), ..Default::default() };
        assert!(commit_matches(&commit, "abc12"));
        assert!(commit_matches(&commit, " ABC1234 "));
        assert!(!commit_matches(&commit, "abd1"));
        assert!(commit_matches(&commit, "upstream fix"));
        assert!(!commit_matches(&commit, "upstream router"));
        assert!(!commit_matches(&commit, "  "));
        assert!(words_match("Compile time options (noadmin)", "TIME noadmin"));
        assert!(!words_match("tsan", "asan"));
    }

    fn november() -> Report {
        report(
            r#"{"repo": "envoyproxy/envoy", "branches": {"main": {
                "history": [
                    {"sha": "aaa1111000", "date": "2026-11-01T10:00:00Z", "title": "deps: Bump a thing",
                     "checks": {"Envoy/Checks": ["failure"], "Envoy/Verify": ["failure"]},
                     "runs": {"Envoy/Checks": ["1"], "Envoy/Verify": ["2"]}},
                    {"sha": "bbb2222000", "date": "2026-11-02T10:00:00Z", "title": "http: Fix it",
                     "checks": {"Envoy/Checks": ["failure", "success"], "Envoy/Verify": ["cancelled"]},
                     "runs": {"Envoy/Checks": ["3", "4"], "Envoy/Verify": ["5"]}},
                    {"sha": "ccc3333000", "date": "2026-11-03T10:00:00Z", "title": "docs: deps",
                     "checks": {"Envoy/Checks": ["success"]}}],
                "failures": [
                    {"sha": "aaa1111000", "date": "2026-11-01T10:00:00Z", "workflow": "Envoy/Checks",
                     "run_id": 1, "jobs": ["Check / tsan / x"]},
                    {"sha": "aaa1111000", "date": "2026-11-01T10:00:00Z", "workflow": "Envoy/Verify",
                     "run_id": 2, "jobs": []},
                    {"sha": "bbb2222000", "date": "2026-11-02T10:00:00Z", "workflow": "Envoy/Checks",
                     "run_id": 3, "jobs": ["Check / asan / x"]}]}}}"#,
        )
    }

    fn found(query: &str, runs: &[TestRun]) -> Vec<(String, Vec<Reason>)> {
        let november = november();
        search(&[("2026-11", &november)], runs, query).into_iter().map(|f| (f.commit.short(), f.reasons)).collect()
    }

    fn reason(place: &str, what: &str, run: Option<&str>) -> Reason {
        Reason {
            place: place.into(),
            what: what.into(),
            url: run.map(|id| format!("https://github.com/envoyproxy/envoy/actions/runs/{id}")),
        }
    }

    #[test]
    fn by_title_newest_first() {
        assert_eq!(found("deps", &[]), vec![("ccc3333".into(), vec![]), ("aaa1111".into(), vec![])]);
        assert_eq!(found("bbb2", &[]), vec![("bbb2222".into(), vec![])]);
        assert!(found("nothing like it", &[]).is_empty());
    }

    #[test]
    fn by_the_job_which_failed() {
        assert_eq!(found("tsan", &[]), vec![("aaa1111".into(), vec![reason("Envoy/Checks/tsan", "failed", Some("1"))])]);
    }

    #[test]
    fn by_a_workflow_however_it_was_not_green() {
        assert_eq!(
            found("Envoy/Verify", &[]),
            vec![
                ("bbb2222".into(), vec![reason("Envoy/Verify", "cancelled", Some("5"))]),
                // It failed, though which of its jobs did is not known.
                ("aaa1111".into(), vec![reason("Envoy/Verify", "failure", Some("2"))]),
            ]
        );
        assert_eq!(
            found("Envoy/Checks", &[]),
            vec![
                ("bbb2222".into(), vec![reason("Envoy/Checks/asan", "failed", Some("3"))]),
                ("aaa1111".into(), vec![reason("Envoy/Checks/tsan", "failed", Some("1"))]),
            ]
        );
    }

    #[test]
    fn by_the_test_or_case_which_failed() {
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
        assert_eq!(
            found("noinitialstreams", &month.runs),
            vec![("aaa1111".into(), vec![reason("Envoy/Checks/msan", "Pool.NoInitialStreams", Some("9"))])]
        );
        // Not a commit of any report, and a run whose link is not to GitHub.
        assert_eq!(
            found("b_test", &month.runs),
            vec![
                ("bbb2222".into(), vec![reason("Envoy/Checks/tsan", "//test/a:b_test", None)]),
                ("aaa1111".into(), vec![reason("Envoy/Checks/msan", "//test/a:b_test", Some("9"))]),
            ]
        );
    }
}
