//! Commits, and how the runs of their workflows went.

use super::{Commit, Failure, Report, day_of, failure_of, month_step, seconds_of, time_of};

/// What a run concluded as, of those which say that it failed: it failed, or timed out. One which
/// could not start did not fail, as that is GitHub's doing, but nor did it pass.
pub const FAILED: [&str; 2] = ["failure", "timed_out"];

/// How many hours a run may be queued before it is taken not to have started, as GitHub
/// sometimes does not start one, and then never says so.
pub const STUCK_HOURS: i64 = 6;

/// Whether a run concluded as one which failed, as `FAILED` has them.
pub fn is_failed(outcome: &str) -> bool {
    FAILED.contains(&outcome)
}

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
            .any(|outcome| is_failed(outcome) || outcome == "cancelled")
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

    /// How a workflow which was not green was not: `failure` if any run of it failed, as `FAILED`
    /// has them, else `cancelled`, and whether a later run then passed.
    pub fn worst(&self, workflow: &str) -> Option<(&'static str, bool)> {
        let outcomes = self.checks.get(workflow)?;
        let worst = if outcomes.iter().any(|o| is_failed(o)) {
            "failure"
        } else if outcomes.iter().any(|o| o == "cancelled") {
            "cancelled"
        } else {
            return None;
        };
        Some((worst, outcomes.last().is_some_and(|o| o == "success")))
    }

    /// The workflows still queued, and neither failed nor cancelled, as of `at`, though each
    /// was last queued more than `STUCK_HOURS` before, or, if when is not known, the commit was,
    /// so they did not start, and are to be run again. One which is going, as one run again is,
    /// has started.
    pub fn stuck_workflows(&self, at: &str) -> Vec<&str> {
        let old = |workflow: &str| {
            let since = self.queued_since.get(workflow).unwrap_or(&self.date);
            seconds_of(at).zip(seconds_of(since)).is_some_and(|(at, since)| at - since >= STUCK_HOURS * 3_600)
        };
        let pending = |workflow: &str| self.checks.get(workflow).and_then(|outcomes| outcomes.last()).is_some_and(|o| o == "pending");
        self.queued.iter().map(String::as_str).filter(|workflow| old(workflow) && self.worst(workflow).is_none() && pending(workflow)).collect()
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
            is_failed(&latest.outcome)
                .then(|| failure_of(failures, &self.sha, workflow).map(|f| f.run_id.clone()).filter(|id| !id.is_empty()))?
        })
    }

    /// The latest run of a workflow which went as the worst of it did, if the report has its id.
    pub fn worst_run(&self, workflow: &str) -> Option<String> {
        let (worst, _) = self.worst(workflow)?;
        let outcomes = self.checks.get(workflow)?;
        let ids = self.runs.get(workflow).filter(|ids| ids.len() == outcomes.len())?;
        let went = |o: &str| if worst == "failure" { is_failed(o) } else { o == worst };
        outcomes.iter().zip(ids).rev().find(|(o, id)| went(o) && !id.is_empty()).map(|(_, id)| id.clone())
    }

    /// Its first seven characters, as some runs only have that much of it.
    pub fn short(&self) -> String {
        self.sha.chars().take(7).collect()
    }
}

/// How many of the workflows of a commit failed, were cancelled, and had not passed otherwise,
/// as it is said: `2 failed, 1 cancelled`, `1 unfinished`, or `green` if all of them passed, or
/// that CI did not run, as none of it started.
pub fn outcome(commit: &Commit) -> String {
    if commit.checks.keys().all(|workflow| commit.queued.contains(workflow)) {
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

/// The months whose reports have the commits of the `hours` before `now` (`YYYY-MM-DDTHH:MM:SSZ`):
/// its own, and the one before, if those hours began in it.
pub fn months_back(now: &str, hours: u32) -> Vec<String> {
    let Some(at) = seconds_of(now) else { return Vec::new() };
    let mut months: Vec<String> =
        [time_of(at - i64::from(hours) * 3_600), time_of(at)].iter().filter_map(|time| day_of(time)).map(|day| day[..7].to_string()).collect();
    months.dedup();
    months
}

/// The months whose reports what is failing on a branch is worked out from, as of `now`
/// (`YYYY-MM-DDTHH:MM:SSZ`, or the day): its own, and always the one before, as the runs before
/// those of the last hours, which say whether what failed lately failed before, may be in it.
pub fn failing_months(now: &str) -> Vec<String> {
    let Some(month) = day_of(now).map(|day| day[..7].to_string()) else { return Vec::new() };
    vec![month_step(&month, -1), month]
}

/// Of `months`, those whose reports were not `had`, as they should be: those which are `listed`,
/// and that of `now`, whether it is or not, as what failed lately is in it; though not one which
/// could not be had, `failed`, as that is said otherwise.
pub fn months_missing<'a>(months: &'a [String], now: &str, had: impl Fn(&str) -> bool, listed: impl Fn(&str) -> bool) -> Vec<&'a str> {
    let current = day_of(now).map(|day| day[..7].to_string());
    months.iter().map(String::as_str).filter(|month| !had(month) && (listed(month) || current.as_deref() == Some(*month))).collect()
}

/// The commits of a branch in the reports, the newest first, each once, with the report it is
/// in, of those whose dates are times.
pub fn history_of<'a>(reports: &[&'a Report], branch: &str) -> Vec<(&'a Report, &'a Commit)> {
    let mut found: Vec<(&Report, &Commit)> = reports
        .iter()
        .filter_map(|report| Some((*report, report.branches.get(branch)?)))
        .flat_map(|(report, branch)| branch.history.iter().map(move |commit| (report, commit)))
        .filter(|(_, commit)| seconds_of(&commit.date).is_some())
        .collect();
    // As a commit may be in the reports of two months, if they overlap, of which the one made
    // last is kept, as it has the most of what ran of it.
    found.sort_by(|(r, a), (s, b)| b.date.cmp(&a.date).then_with(|| s.generated.cmp(&r.generated)));
    let mut seen = std::collections::BTreeSet::new();
    found.retain(|(_, commit)| seen.insert(commit.sha.clone()));
    found
}

/// The commits of a branch which were not green, as the reports count them, of the `hours`
/// before `now` (`YYYY-MM-DDTHH:MM:SSZ`), the newest first, each with the report it is in: of
/// `history_of` them, so that one which was not green, in an older report, is not kept if it
/// was in the newer.
pub fn not_green_since<'a>(reports: &[&'a Report], branch: &str, now: &str, hours: u32) -> Vec<(&'a Report, &'a Commit)> {
    let Some(since) = seconds_of(now).map(|now| now - i64::from(hours) * 3_600) else { return Vec::new() };
    let mut found = history_of(reports, branch);
    found.retain(|(_, commit)| seconds_of(&commit.date).is_some_and(|date| date >= since) && commit.not_green(None));
    found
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
    fn what_was_not_green_lately() {
        let history = |commits: &str| report(&format!(r#"{{"repo": "envoyproxy/envoy", "branches": {{"main": {{"history": [{commits}]}},
            "release/v1.40": {{"history": [{{"sha": "rel", "date": "2026-12-01T10:00:00Z", "checks": {{"A": ["failure"]}}}}]}}}}}}"#));
        let november = history(
            r#"{"sha": "old", "date": "2026-11-30T11:59:59Z", "checks": {"A": ["failure"]}},
               {"sha": "late", "date": "2026-11-30T20:00:00Z", "checks": {"A": ["success"], "B": ["cancelled", "success"]}}"#,
        );
        let december = history(
            r#"{"sha": "new", "date": "2026-12-01T09:00:00Z", "checks": {"A": ["failure"]}},
               {"sha": "green", "date": "2026-12-01T10:00:00Z", "checks": {"A": ["success"]}},
               {"sha": "late", "date": "2026-11-30T20:00:00Z", "checks": {"A": ["success"], "B": ["cancelled", "success"]}},
               {"sha": "odd", "date": "soon", "checks": {"A": ["failure"]}}"#,
        );
        let now = "2026-12-01T12:00:00Z";
        assert_eq!(months_back(now, 24), vec!["2026-11", "2026-12"]);
        assert_eq!(months_back("2026-12-02T12:00:00Z", 24), vec!["2026-12"]);
        assert!(months_back("now", 24).is_empty());
        assert_eq!(failing_months("2026-12-31T12:00:00Z"), vec!["2026-11", "2026-12"]);
        assert_eq!(failing_months("2027-01-01"), vec!["2026-12", "2027-01"]);
        assert!(failing_months("now").is_empty());
        let found = not_green_since(&[&november, &december], "main", now, 24);
        assert_eq!(found.iter().map(|(_, c)| c.sha.as_str()).collect::<Vec<_>>(), vec!["new", "late"]);
        assert_eq!(found[0].0.github().commit("new"), "https://github.com/envoyproxy/envoy/commit/new");
        assert!(not_green_since(&[&december], "other", now, 24).is_empty());
        assert!(not_green_since(&[&december], "main", "now", 24).is_empty());
        // Of a commit in both, that of the report made last, whichever is first.
        let late = |found: &[(&Report, &Commit)]| found.iter().find(|(_, c)| c.sha == "late").map(|(r, _)| r.generated.clone());
        let (november, december) = (Report { generated: "2026-12-01T00:10:00Z".into(), ..november }, Report { generated: "2026-12-01T11:00:00Z".into(), ..december });
        assert_eq!(late(&not_green_since(&[&november, &december], "main", now, 24)).as_deref(), Some("2026-12-01T11:00:00Z"));
        assert_eq!(late(&not_green_since(&[&december, &november], "main", now, 24)).as_deref(), Some("2026-12-01T11:00:00Z"));
        // Nor is one which failed, as the older says, if the newer says it is green.
        let older = Report { generated: "2026-12-01T00:10:00Z".into(), ..history(r#"{"sha": "fixed", "date": "2026-12-01T09:30:00Z", "checks": {"A": ["failure"]}}"#) };
        let newer = Report { generated: "2026-12-01T11:00:00Z".into(), ..history(r#"{"sha": "fixed", "date": "2026-12-01T09:30:00Z", "checks": {"A": ["success"]}}"#) };
        assert!(not_green_since(&[&older, &newer], "main", now, 24).is_empty());
        assert!(not_green_since(&[&newer, &older], "main", now, 24).is_empty());
    }

    #[test]
    fn the_report_of_now_is_always_expected() {
        let months = months_back("2026-12-01T12:00:00Z", 24);
        let none = |_: &str| false;
        // That of now, even if it is not listed; that before, only if it is.
        assert_eq!(months_missing(&months, "2026-12-01T12:00:00Z", none, none), vec!["2026-12"]);
        assert_eq!(months_missing(&months, "2026-12-01T12:00:00Z", none, |_| true), vec!["2026-11", "2026-12"]);
        assert!(months_missing(&months, "2026-12-01T12:00:00Z", |_| true, |_| true).is_empty());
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
        // A run which timed out failed.
        let timed_out = Commit {
            runs: [("A".to_string(), vec!["5".to_string(), "6".to_string()])].into_iter().collect(),
            ..commit(&[("A", &["startup_failure", "timed_out"])])
        };
        assert!(timed_out.not_green(None));
        assert_eq!((timed_out.worst("A"), timed_out.worst_run("A")), (Some(("failure", false)), Some("6".to_string())));
        assert_eq!(outcome(&timed_out), "1 failed");
        // One which could not start did not fail, nor was it cancelled.
        let unstarted = commit(&[("A", &["startup_failure"])]);
        assert!(!unstarted.not_green(None));
        assert_eq!(outcome(&unstarted), "1 unfinished");
        // One still queued long after its commit did not start, unless it failed or was
        // cancelled, as then it is said as that; but one which is going started.
        let queued = ["A", "B", "C"].map(String::from).to_vec();
        let checks = commit(&[("A", &["pending"]), ("B", &["cancelled", "pending"]), ("C", &["success"]), ("D", &["pending"])]);
        let pending = Commit { date: "2026-12-07T00:00:00Z".into(), queued, ..checks };
        assert_eq!(pending.stuck_workflows("2026-12-07T06:00:00Z"), vec!["A"]);
        // From when they were queued, if that is known, as a commit may be pushed long after.
        // and each from when it was, as one may be requested again.
        let since = [("A", "2026-12-07T05:00:00Z")].map(|(w, at)| (w.to_string(), at.to_string())).into();
        let late = Commit { queued_since: since, ..pending.clone() };
        assert!(late.stuck_workflows("2026-12-07T06:00:00Z").is_empty());
        assert_eq!(late.stuck_workflows("2026-12-07T11:00:00Z"), vec!["A"]);
        // One whose time is not known is from its commit, whatever the others are.
        let since = [("A", "2026-12-07T05:00:00Z")].map(|(w, at)| (w.to_string(), at.to_string())).into();
        let two = Commit {
            date: "2026-12-07T00:00:00Z".into(),
            queued: vec!["A".into(), "B".into()],
            queued_since: since,
            ..commit(&[("A", &["pending"]), ("B", &["pending"])])
        };
        assert_eq!(two.stuck_workflows("2026-12-07T07:00:00Z"), vec!["B"]);
        assert_eq!(two.stuck_workflows("2026-12-07T11:00:00Z"), vec!["A", "B"]);
        let read: Commit = serde_json::from_str(r#"{"sha": "a", "date": "d", "title": "t", "checks": {}, "queued_since": {"A": "2026-12-07T05:00:00Z"}}"#).unwrap();
        assert_eq!(read.queued_since.get("A").map(String::as_str), Some("2026-12-07T05:00:00Z"));
        // CI did not run of a commit none of whose workflows started.
        let unstarted = Commit { queued: vec!["A".into()], ..commit(&[("A", &["pending"])]) };
        assert_eq!(outcome(&unstarted), "CI did not run");
        assert_eq!(outcome(&Commit { queued: vec!["A".into()], ..commit(&[("A", &["pending"]), ("B", &["pending"])]) }), "2 unfinished");
        assert!(pending.stuck_workflows("2026-12-07T05:59:59Z").is_empty());
        assert!(pending.stuck_workflows("not a time").is_empty());
    }
}
