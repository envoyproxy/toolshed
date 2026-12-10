//! Finding commits: by their sha or title, or by a workflow, job, test or test case which failed
//! on them.

use super::{Commit, Failure, Links, Report, job_labels};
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
#[derive(Clone, Debug, Default, PartialEq, PartialOrd, Eq, Ord, serde::Serialize, serde::Deserialize)]
#[serde(default)]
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
    pub links: Links,
    pub commit: Commit,
    /// Its failed runs, each with the jobs that failed in it (`failures_of`).
    pub failures: Vec<Failure>,
    pub reasons: Vec<Reason>,
}

/// What failed on a commit, given its failed runs from every report: each failed run once,
/// with the jobs that failed in it. A run that more than one report lists is one run, with the
/// jobs of each listing. A run with no id cannot be told from another, so each listing of one
/// is kept. They are ordered by workflow, and the latest run of each first.
fn failures_of(failures: &[&Failure]) -> Vec<Failure> {
    let mut runs: Vec<Failure> = Vec::new();
    for failure in failures {
        let same = runs.iter_mut().find(|run| !failure.run_id.is_empty() && run.run_id == failure.run_id && run.workflow == failure.workflow);
        match same {
            Some(run) => {
                for job in &failure.jobs {
                    if !run.jobs.contains(job) {
                        run.jobs.push(job.clone());
                    }
                }
            }
            None => runs.push((*failure).clone()),
        }
    }
    let id = |run: &Failure| run.run_id.parse::<u64>().unwrap_or(0);
    runs.sort_by(|a, b| a.workflow.cmp(&b.workflow).then_with(|| id(b).cmp(&id(a))));
    runs
}

/// The commits, of these reports, on any branch, which match what is searched for, newest first:
/// by themselves, by what failed on them, as the reports have it, or by `more`, which is why
/// else a commit is found, by its branch and the first seven characters of its sha, as whatever
/// else is searched says.
pub fn search(reports: &[(&str, &Report)], more: impl IntoIterator<Item = ((String, String), Reason)>, query: &str) -> Vec<Found> {
    // Each commit, by its branch and short sha, as the test results know them, and why it was
    // found: by itself, or by what failed on it.
    let mut commits: HashMap<(String, String), (&str, &Report, &Commit)> = HashMap::new();
    let mut why: BTreeMap<(String, String), Vec<Reason>> = BTreeMap::new();
    // The failed runs of each commit, by branch and sha, from every report, because a commit
    // is found by what failed in any of them. They are gathered first, so that a commit of one
    // month knows a run that only the next month's report lists.
    let mut failed: HashMap<(&str, &str), Vec<&Failure>> = HashMap::new();
    for (_, report) in reports {
        for (branch, data) in &report.branches {
            for failure in &data.failures {
                failed.entry((branch.as_str(), failure.sha.as_str())).or_default().push(failure);
            }
        }
    }
    for (month, report) in reports {
        for (branch, data) in &report.branches {
            for commit in &data.history {
                let id = (branch.clone(), commit.short());
                if commit_matches(commit, query) {
                    why.entry(id.clone()).or_default();
                }
                // A workflow searched for which was not green, unless the jobs which failed it
                // are known, as they are found below.
                let runs = failed.get(&(branch.as_str(), commit.sha.as_str())).map(Vec::as_slice).unwrap_or_default();
                for workflow in commit.checks.keys().filter(|w| words_match(w, query)) {
                    let Some((worst, passed)) = commit.worst(workflow) else { continue };
                    let failure = runs.iter().filter(|f| f.workflow == *workflow).max_by_key(|f| f.run_id.parse::<u64>().unwrap_or(0));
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
                        url: run_id.and_then(|id| report.links().run(&id)),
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
                            url: report.links().run(&failure.run_id).or_else(|| Some(report.links().checks(&failure.sha))),
                        });
                    }
                }
            }
        }
    }
    for (id, reason) in more {
        why.entry(id).or_default().push(reason);
    }
    let mut found: Vec<Found> = why
        .into_iter()
        .filter_map(|(id, mut reasons)| {
            let (month, report, commit) = commits.get(&id)?;
            reasons.sort();
            reasons.dedup();
            let failures = failed.get(&(id.0.as_str(), commit.sha.as_str())).map_or_else(Vec::new, |failed| failures_of(failed));
            Some(Found {
                month: month.to_string(),
                branch: id.0,
                links: report.links(),
                commit: (*commit).clone(),
                failures,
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

    fn found(query: &str) -> Vec<(String, Vec<Reason>)> {
        let november = november();
        search(&[("2026-11", &november)], Vec::new(), query).into_iter().map(|f| (f.commit.short(), f.reasons)).collect()
    }

    fn reason(place: &str, what: &str, run: Option<&str>) -> Reason {
        Reason {
            place: place.into(),
            what: what.into(),
            url: run.map(|id| format!("https://github.com/envoyproxy/envoy/actions/runs/{id}")),
        }
    }

    #[test]
    fn by_what_else_is_given_of_a_commit() {
        let november = november();
        let why = |what: &str| Reason { place: "elsewhere".into(), what: what.into(), url: None };
        let more = vec![
            (("main".to_string(), "aaa1111".to_string()), why("one")),
            (("main".to_string(), "aaa1111".to_string()), why("two")),
            // On another branch, and of no report: neither is a commit there is.
            (("release/v1".to_string(), "bbb2222".to_string()), why("other branch")),
            (("main".to_string(), "fff9999".to_string()), why("no such commit")),
        ];
        let found: Vec<(String, Vec<Reason>)> = search(&[("2026-11", &november)], more, "no title has this").into_iter().map(|f| (f.commit.short(), f.reasons)).collect();
        assert_eq!(found, vec![("aaa1111".into(), vec![why("one"), why("two")])]);
    }

    #[test]
    fn by_title_newest_first() {
        assert_eq!(found("deps"), vec![("ccc3333".into(), vec![]), ("aaa1111".into(), vec![])]);
        assert_eq!(found("bbb2"), vec![("bbb2222".into(), vec![])]);
        assert!(found("nothing like it").is_empty());
    }

    #[test]
    fn with_what_failed_on_it() {
        let november = november();
        let found = search(&[("2026-11", &november)], [], "aaa1");
        let runs: Vec<(&str, &str)> = found[0].failures.iter().map(|f| (f.workflow.as_str(), f.run_id.as_str())).collect();
        assert_eq!(runs, [("Envoy/Checks", "1"), ("Envoy/Verify", "2")]);
        assert!(search(&[("2026-11", &november)], [], "ccc3")[0].failures.is_empty());
        // Each failed run of a workflow is kept with its own jobs, the latest first, so that
        // no job is said to have failed in a run it passed in.
        let again = report(
            r#"{"repo": "envoyproxy/envoy", "branches": {"main": {"history": [
                {"sha": "aaa1111000", "date": "2026-11-01T10:00:00Z", "title": "deps: bump",
                 "checks": {"Envoy/Checks": ["failure", "failure"]}}], "failures": [
                {"sha": "aaa1111000", "date": "2026-11-01T10:00:00Z", "workflow": "Envoy/Checks",
                 "run_id": 1, "jobs": ["Check / tsan / x", "Check / msan / x"]},
                {"sha": "aaa1111000", "date": "2026-11-01T10:00:00Z", "workflow": "Envoy/Checks",
                 "run_id": 9, "jobs": ["Check / msan / x"]}]}}}"#,
        );
        let runs = |found: &[Found]| found[0].failures.iter().map(|f| (f.workflow.clone(), f.run_id.clone(), f.jobs.len())).collect::<Vec<_>>();
        let run = |workflow: &str, id: &str, jobs: usize| (workflow.to_string(), id.to_string(), jobs);
        assert_eq!(runs(&search(&[("2026-11", &again)], [], "tsan")), [run("Envoy/Checks", "9", 1), run("Envoy/Checks", "1", 2)]);
        // A run that only another month's report lists counts too. A run that two reports list
        // is one run, with the jobs of both listings.
        let december = report(
            r#"{"repo": "envoyproxy/envoy", "branches": {"main": {"history": [], "failures": [
                {"sha": "aaa1111000", "date": "2026-12-01T00:10:00Z", "workflow": "Envoy/Checks",
                 "run_id": 9, "jobs": ["Check / msan / x"]},
                {"sha": "aaa1111000", "date": "2026-11-01T10:00:00Z", "workflow": "Envoy/Verify",
                 "run_id": 2, "jobs": ["Verify / docs"]}]}}}"#,
        );
        let found = search(&[("2026-11", &november), ("2026-12", &december)], [], "msan");
        assert_eq!(found[0].reasons.len(), 1);
        let november_only = runs(&search(&[("2026-11", &november)], [], "aaa1"));
        let verify_jobs = november_only.iter().find(|(workflow, _, _)| workflow == "Envoy/Verify").map_or(0, |(_, _, jobs)| *jobs);
        let checks_jobs = november_only.iter().find(|(workflow, _, _)| workflow == "Envoy/Checks").map_or(0, |(_, _, jobs)| *jobs);
        assert_eq!(runs(&found), [run("Envoy/Checks", "9", 1), run("Envoy/Checks", "1", checks_jobs), run("Envoy/Verify", "2", verify_jobs + 1)]);
        // Runs with no id cannot be told apart, so each is kept.
        let unnamed = report(
            r#"{"repo": "envoyproxy/envoy", "branches": {"main": {"history": [
                {"sha": "aaa1111000", "date": "2026-11-01T10:00:00Z", "title": "deps: bump",
                 "checks": {"Envoy/Checks": ["failure"]}}], "failures": [
                {"sha": "aaa1111000", "workflow": "Envoy/Checks", "jobs": ["Check / tsan / x"]},
                {"sha": "aaa1111000", "workflow": "Envoy/Checks", "jobs": ["Check / msan / x"]}]}}}"#,
        );
        assert_eq!(search(&[("2026-11", &unnamed)], [], "aaa1")[0].failures.len(), 2);
        // A workflow whose failed jobs only the next month's report lists is found by its
        // jobs, and not also as a workflow that failed.
        let later = report(
            r#"{"repo": "envoyproxy/envoy", "branches": {"main": {"history": [
                {"sha": "aaa1111000", "date": "2026-11-30T23:50:00Z", "title": "deps: bump",
                 "checks": {"Envoy/Checks": ["failure"]}}], "failures": []}}}"#,
        );
        let next = report(
            r#"{"repo": "envoyproxy/envoy", "branches": {"main": {"history": [], "failures": [
                {"sha": "aaa1111000", "workflow": "Envoy/Checks", "run_id": 5, "jobs": ["Check / msan / x"]}]}}}"#,
        );
        let places: Vec<String> = search(&[("2026-11", &later), ("2026-12", &next)], [], "Envoy/Checks")[0].reasons.iter().map(|r| r.place.clone()).collect();
        assert_eq!(places, ["Envoy/Checks/msan"]);
    }

    #[test]
    fn by_the_job_which_failed() {
        assert_eq!(found("tsan"), vec![("aaa1111".into(), vec![reason("Envoy/Checks/tsan", "failed", Some("1"))])]);
    }

    #[test]
    fn by_a_workflow_however_it_was_not_green() {
        assert_eq!(
            found("Envoy/Verify"),
            vec![
                ("bbb2222".into(), vec![reason("Envoy/Verify", "cancelled", Some("5"))]),
                // It failed, though which of its jobs did is not known.
                ("aaa1111".into(), vec![reason("Envoy/Verify", "failure", Some("2"))]),
            ]
        );
        assert_eq!(
            found("Envoy/Checks"),
            vec![
                ("bbb2222".into(), vec![reason("Envoy/Checks/asan", "failed", Some("3"))]),
                ("aaa1111".into(), vec![reason("Envoy/Checks/tsan", "failed", Some("1"))]),
            ]
        );
    }
}
