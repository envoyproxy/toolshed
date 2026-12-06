//! Commits, and how the runs of their workflows went.

use super::{Commit, Failure, failure_of};

/// How a workflow went for a commit: how its latest run concluded, which run that was, if it is
/// known, and how many times it ran.
#[derive(Clone, Debug, PartialEq)]
pub struct Latest {
    pub outcome: String,
    pub run_id: Option<String>,
    pub runs: usize,
}

impl Commit {
    pub fn latest(&self, workflow: &str) -> Option<Latest> {
        let outcomes = self.checks.get(workflow)?;
        let outcome = outcomes.last()?.clone();
        let run_id = self
            .runs
            .get(workflow)
            .filter(|ids| ids.len() == outcomes.len())
            .and_then(|ids| ids.last())
            .filter(|id| !id.is_empty())
            .cloned();
        Some(Latest { outcome, run_id, runs: outcomes.len() })
    }

    /// Whether a run of the workflow, or of any, failed or was cancelled, as the reports count
    /// a commit which was not green.
    pub fn not_green(&self, workflow: Option<&str>) -> bool {
        self.checks
            .iter()
            .filter(|(name, _)| workflow.is_none_or(|w| w == name.as_str()))
            .flat_map(|(_, outcomes)| outcomes)
            .any(|outcome| outcome == "failure" || outcome == "cancelled")
    }

    /// Whether all the latest runs of the workflow, or of all, passed.
    pub fn green(&self, workflow: Option<&str>) -> bool {
        let mut latest = self
            .checks
            .iter()
            .filter(|(name, _)| workflow.is_none_or(|w| w == name.as_str()))
            .map(|(_, outcomes)| outcomes.last().map(String::as_str))
            .peekable();
        latest.peek().is_some() && latest.all(|outcome| outcome == Some("success")) && !self.not_green(workflow)
    }

    /// How a workflow which was not green was not: `failure` if any run of it failed, else
    /// `cancelled`, and whether a later run then passed.
    pub fn worst(&self, workflow: &str) -> Option<(&'static str, bool)> {
        let outcomes = self.checks.get(workflow)?;
        let worst = if outcomes.iter().any(|o| o == "failure") {
            "failure"
        } else if outcomes.iter().any(|o| o == "cancelled") {
            "cancelled"
        } else {
            return None;
        };
        Some((worst, outcomes.last().is_some_and(|o| o == "success")))
    }

    /// The workflows which were not green, as how they were and whether they then passed.
    pub fn not_green_workflows(&self) -> Vec<(&str, &'static str, bool)> {
        self.checks
            .keys()
            .filter_map(|workflow| self.worst(workflow).map(|(worst, passed)| (workflow.as_str(), worst, passed)))
            .collect()
    }

    /// The latest run of a workflow, if the report has its id, or else the run which failed, if
    /// it did.
    pub fn run_of(&self, workflow: &str, failures: &[Failure]) -> Option<String> {
        let latest = self.latest(workflow)?;
        latest.run_id.or_else(|| {
            (latest.outcome == "failure")
                .then(|| failure_of(failures, &self.sha, workflow).map(|f| f.run_id.clone()).filter(|id| !id.is_empty()))?
        })
    }

    /// The latest run of a workflow which went as the worst of it did, if the report has its id.
    pub fn worst_run(&self, workflow: &str) -> Option<String> {
        let (worst, _) = self.worst(workflow)?;
        let outcomes = self.checks.get(workflow)?;
        let ids = self.runs.get(workflow).filter(|ids| ids.len() == outcomes.len())?;
        outcomes.iter().zip(ids).rev().find(|(o, id)| *o == worst && !id.is_empty()).map(|(_, id)| id.clone())
    }

    /// Its first seven characters, as some runs only have that much of it.
    pub fn short(&self) -> String {
        self.sha.chars().take(7).collect()
    }
}

/// How many of the workflows of a commit failed, were cancelled, and had not passed otherwise,
/// as it is said: `2 failed, 1 cancelled`, `1 unfinished`, or `green` if all of them passed, or
/// that CI did not run.
pub fn outcome(commit: &Commit) -> String {
    if commit.checks.is_empty() {
        return "CI did not run".into();
    }
    if commit.green(None) {
        return "green".into();
    }
    let not_green = commit.not_green_workflows();
    let failed = not_green.iter().filter(|(_, worst, _)| *worst == "failure").count();
    let cancelled = not_green.len() - failed;
    // Those which neither passed nor were not green, as they are pending or concluded otherwise.
    let unfinished = commit
        .checks
        .iter()
        .filter(|(workflow, outcomes)| commit.worst(workflow).is_none() && outcomes.last().is_none_or(|o| o != "success"))
        .count();
    [(failed, "failed"), (cancelled, "cancelled"), (unfinished, "unfinished")]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The runs of a workflow on a commit which did not pass, by their ids, if the report has the
/// ids of all of them.
pub fn bad_runs(commit: &Commit, workflow: &str) -> Option<Vec<String>> {
    let outcomes = commit.checks.get(workflow)?;
    let ids = commit.runs.get(workflow).filter(|ids| ids.len() == outcomes.len())?;
    outcomes
        .iter()
        .zip(ids)
        .filter(|(outcome, _)| *outcome != "success")
        .map(|(_, id)| (!id.is_empty()).then(|| id.clone()))
        .collect()
}

/// The commits of a month, or of a day, newest first.
pub fn commits_on<'a>(history: &'a [Commit], day: Option<&str>) -> Vec<&'a Commit> {
    let mut on: Vec<&Commit> = history.iter().filter(|c| day.is_none_or(|day| c.date.starts_with(day))).collect();
    on.sort_by(|a, b| b.date.cmp(&a.date));
    on
}

/// The workflows which ran for any of these commits, in order of name.
pub fn workflows_of(commits: &[&Commit]) -> Vec<String> {
    let mut names: Vec<String> = commits.iter().flat_map(|c| c.checks.keys().cloned()).collect();
    names.sort();
    names.dedup();
    names
}

/// Which commits are listed, by how they went: all, those which were not green, or those which
/// were, of all workflows or of one.
pub fn status_matches(commit: &Commit, status: &str, workflow: Option<&str>) -> bool {
    if workflow.is_some_and(|w| !commit.checks.contains_key(w)) {
        return false;
    }
    match status {
        "bad" => commit.not_green(workflow),
        "good" => commit.green(workflow),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::report;
    use super::*;

    fn commit(checks: &[(&str, &[&str])]) -> Commit {
        Commit {
            sha: "abc1234def".into(),
            checks: checks
                .iter()
                .map(|(w, outcomes)| (w.to_string(), outcomes.iter().map(|o| o.to_string()).collect()))
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn commits_have_their_latest_runs() {
        let main = report(
            r#"{"branches": {"main": {"history": [
                {"sha": "abc", "date": "2026-11-02T10:00:00Z", "title": "a",
                 "checks": {"Envoy/Checks": ["failure", "success"], "Envoy/Verify": ["cancelled"],
                            "Mobile/iOS": ["success"]},
                 "runs": {"Envoy/Checks": ["1", "2"], "Envoy/Verify": [""]}},
                {"sha": "def", "date": "2026-11-03T10:00:00Z",
                 "checks": {"Envoy/Checks": ["success"]}}]}}}"#,
        );
        let history = &main.branches["main"].history;
        let commits = commits_on(history, None);
        assert_eq!(commits[0].sha, "def");
        assert_eq!(commits_on(history, Some("2026-11-02")).len(), 1);
        assert_eq!(workflows_of(&commits), vec!["Envoy/Checks", "Envoy/Verify", "Mobile/iOS"]);
        let abc = commits[1];
        assert_eq!(abc.latest("Envoy/Checks"), Some(Latest { outcome: "success".into(), run_id: Some("2".into()), runs: 2 }));
        assert_eq!(abc.latest("Envoy/Verify").unwrap().run_id, None);
        assert_eq!(abc.latest("Mobile/iOS").unwrap().run_id, None);
        assert_eq!(abc.latest("Mobile/Android"), None);
        assert_eq!(commits[0].latest("Envoy/Checks").unwrap().run_id, None);
        assert!(abc.not_green(None));
        assert!(abc.not_green(Some("Envoy/Checks")));
        assert!(!abc.not_green(Some("Mobile/iOS")));
        assert!(!commits[0].not_green(None));
    }

    #[test]
    fn workflows_link_to_their_runs() {
        let known = Commit { runs: [("A".to_string(), vec!["7".to_string()])].into_iter().collect(), ..commit(&[("A", &["failure"])]) };
        let unknown = commit(&[("A", &["failure"]), ("B", &["cancelled"])]);
        let failures = [Failure { sha: "abc1234def".into(), workflow: "A".into(), run_id: "9".into(), ..Default::default() }];
        assert_eq!(known.run_of("A", &failures), Some("7".into()));
        assert_eq!(unknown.run_of("A", &failures), Some("9".into()));
        assert_eq!(unknown.run_of("B", &failures), None);
        assert_eq!(unknown.run_of("C", &failures), None);
    }

    #[test]
    fn green_is_all_passed() {
        let passed = commit(&[("A", &["success"]), ("B", &["success"])]);
        let pending = commit(&[("A", &["success"]), ("B", &["pending"])]);
        let retried = commit(&[("A", &["failure", "success"])]);
        assert!(passed.green(None));
        assert!(!pending.green(None));
        assert!(pending.green(Some("A")));
        assert!(!retried.green(None));
        assert!(!commit(&[]).green(None));
        assert!(status_matches(&passed, "good", None));
        assert!(!status_matches(&pending, "good", None));
        assert!(!status_matches(&pending, "bad", None));
        assert!(status_matches(&retried, "bad", Some("A")));
        assert!(!status_matches(&retried, "", Some("B")));
        assert!(status_matches(&pending, "", None));
    }

    #[test]
    fn outcomes_count_what_failed_even_if_it_then_passed() {
        let retried = commit(&[("A", &["failure", "success"]), ("B", &["cancelled"]), ("C", &["success"])]);
        assert_eq!(retried.worst("A"), Some(("failure", true)));
        assert_eq!(retried.worst("B"), Some(("cancelled", false)));
        assert_eq!(retried.worst("C"), None);
        assert_eq!(retried.not_green_workflows(), vec![("A", "failure", true), ("B", "cancelled", false)]);
        assert_eq!(outcome(&retried), "1 failed, 1 cancelled");
        assert_eq!(outcome(&commit(&[("C", &["success"])])), "green");
        assert_eq!(outcome(&commit(&[])), "CI did not run");
        assert_eq!(outcome(&commit(&[("C", &["success"]), ("D", &["pending"])])), "1 unfinished");
        assert_eq!(outcome(&commit(&[("A", &["failure"]), ("D", &["other"])])), "1 failed, 1 unfinished");
        let ids = Commit { runs: [("A".to_string(), vec!["1".to_string(), "2".to_string()])].into_iter().collect(), ..retried.clone() };
        assert_eq!(bad_runs(&ids, "A"), Some(vec!["1".to_string()]));
        assert_eq!(bad_runs(&retried, "A"), None);
        assert_eq!(ids.worst_run("A"), Some("1".to_string()));
        let unknown = Commit {
            runs: [("A".to_string(), vec![String::new(), "2".to_string()])].into_iter().collect(),
            ..commit(&[("A", &["failure", "failure"])])
        };
        assert_eq!(bad_runs(&unknown, "A"), None);
        assert_eq!(unknown.worst_run("A"), Some("2".to_string()));
        let cancelled = Commit {
            runs: [("B".to_string(), vec!["5".to_string(), "6".to_string()])].into_iter().collect(),
            ..commit(&[("B", &["cancelled", "success"])])
        };
        assert_eq!(cancelled.worst_run("B"), Some("5".to_string()));
        assert_eq!(retried.short(), "abc1234");
    }
}
