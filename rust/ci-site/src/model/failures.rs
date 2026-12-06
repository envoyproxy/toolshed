//! The runs which failed, as they are listed and filtered.

use super::{Failure, job_labels, when};
use std::collections::BTreeMap;

/// The failures on a day, or all of them, newest first.
pub fn failures_on<'a>(failures: &'a [Failure], day: Option<&str>) -> Vec<&'a Failure> {
    let mut on: Vec<&Failure> = failures.iter().filter(|f| day.is_none_or(|day| f.date.starts_with(day))).collect();
    on.sort_by(|a, b| b.date.cmp(&a.date));
    on
}

/// The latest failed run of a workflow for a commit, as the report lists the runs which failed.
pub fn failure_of<'a>(failures: &'a [Failure], sha: &str, workflow: &str) -> Option<&'a Failure> {
    failures
        .iter()
        .filter(|f| f.sha == sha && f.workflow == workflow)
        .max_by_key(|f| f.run_id.parse::<u64>().unwrap_or(0))
}

/// A run in which jobs failed, as it is listed, once, whether it failed, or only jobs which are
/// allowed to fail did, or both.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FailureRow {
    /// When its commit was, as the reports have it.
    pub when: String,
    pub sha: String,
    pub workflow: String,
    pub run_id: String,
    /// The jobs which failed it.
    pub failed: Vec<String>,
    /// The jobs which failed and are allowed to.
    pub allowed: Vec<String>,
    /// Whether the run failed, as some jobs which are allowed to fail fail in runs which pass.
    pub is_failure: bool,
}

/// The failed runs, and those in which jobs which are allowed to fail did, once each, newest
/// first.
pub fn failure_rows(failures: &[&Failure], allowed: &[&Failure]) -> Vec<FailureRow> {
    // By workflow and run, or, for those whose run is not known, also by commit and when, which
    // are not merged with any other.
    let mut rows: BTreeMap<(String, String, String, String), FailureRow> = BTreeMap::new();
    for (failure, is_allowed) in failures.iter().map(|f| (f, false)).chain(allowed.iter().map(|f| (f, true))) {
        let key = match failure.run_id.is_empty() {
            false => (failure.workflow.clone(), failure.run_id.clone(), String::new(), String::new()),
            true => (failure.workflow.clone(), String::new(), failure.sha.clone(), format!("{}{}", failure.date, is_allowed)),
        };
        let row = rows.entry(key).or_insert_with(|| FailureRow {
            when: when(&failure.date),
            sha: failure.sha.clone(),
            workflow: failure.workflow.clone(),
            run_id: failure.run_id.clone(),
            ..Default::default()
        });
        if is_allowed {
            row.allowed = job_labels(failure);
        } else {
            row.failed = job_labels(failure);
            row.is_failure = true;
        }
    }
    let mut rows: Vec<FailureRow> = rows.into_values().collect();
    rows.sort_by(|a, b| b.when.cmp(&a.when).then_with(|| b.run_id.cmp(&a.run_id)));
    rows
}

/// Whether the jobs which are allowed to fail are listed, which are not counted as failures.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Allowed {
    /// The runs which failed, and the jobs which failed them.
    #[default]
    Without,
    /// Those, and the runs in which jobs that are allowed to fail did, and those jobs.
    With,
    /// The runs in which jobs that are allowed to fail did, and those jobs.
    Only,
}

impl Allowed {
    pub const ALL: [Allowed; 3] = [Allowed::Without, Allowed::With, Allowed::Only];

    /// As it is in the URL.
    pub fn value(self) -> &'static str {
        match self {
            Allowed::Without => "",
            Allowed::With => "with",
            Allowed::Only => "only",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Allowed::Without => "Not those allowed to fail",
            Allowed::With => "With those allowed to fail",
            Allowed::Only => "Only those allowed to fail",
        }
    }

    pub fn from_value(value: &str) -> Allowed {
        Allowed::ALL.into_iter().find(|a| a.value() == value).unwrap_or_default()
    }

    /// Whether a run is listed.
    pub fn lists(self, row: &FailureRow) -> bool {
        match self {
            Allowed::Without => row.is_failure,
            Allowed::With => true,
            Allowed::Only => !row.allowed.is_empty(),
        }
    }

    /// The jobs of a run which are shown, and can be chosen, with whether each is allowed to fail.
    pub fn jobs(self, row: &FailureRow) -> Vec<(&str, bool)> {
        let failed = row.failed.iter().map(|job| (job.as_str(), false));
        let allowed = row.allowed.iter().map(|job| (job.as_str(), true));
        match self {
            Allowed::Without => failed.collect(),
            Allowed::With => failed.chain(allowed).collect(),
            Allowed::Only => allowed.collect(),
        }
    }
}

/// The jobs that can be chosen, of the runs which are listed.
pub fn job_choices<'a>(rows: impl IntoIterator<Item = &'a FailureRow>, allowed: Allowed) -> Vec<String> {
    let mut jobs: Vec<String> =
        rows.into_iter().flat_map(|row| allowed.jobs(row)).map(|(job, _)| job.to_string()).collect();
    jobs.sort();
    jobs.dedup();
    jobs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(sha: &str, workflow: &str, run_id: &str, date: &str, jobs: &[&str]) -> Failure {
        Failure {
            sha: sha.into(),
            date: date.into(),
            workflow: workflow.into(),
            run_id: run_id.into(),
            jobs: jobs.iter().map(|j| format!("Check / {j} / x")).collect(),
        }
    }

    #[test]
    fn failed_runs_of_commits() {
        let failures = vec![
            failure("abc", "Envoy/Checks", "9", "", &[]),
            failure("abc", "Envoy/Checks", "10", "", &[]),
            failure("abc", "Envoy/Verify", "11", "", &[]),
            failure("def", "Envoy/Checks", "12", "", &[]),
        ];
        assert_eq!(failure_of(&failures, "abc", "Envoy/Checks").unwrap().run_id, "10");
        assert_eq!(failure_of(&failures, "abc", "Envoy/Prechecks"), None);
    }

    #[test]
    fn failures_on_a_day_newest_first() {
        let failures = vec![
            failure("a", "W", "1", "2026-11-01T01:00:00Z", &[]),
            failure("b", "W", "2", "2026-11-02T01:00:00Z", &[]),
            failure("c", "W", "3", "2026-11-02T02:00:00Z", &[]),
        ];
        assert_eq!(failures_on(&failures, None)[0].sha, "c");
        assert_eq!(failures_on(&failures, Some("2026-11-02")).len(), 2);
    }

    #[test]
    fn runs_are_listed_once() {
        // Run 103 failed, and a job which is allowed to fail did too, so it is in both.
        let failures = [
            failure("ccc", "Envoy/Checks", "103", "2026-11-03T00:00:00Z", &["tsan"]),
            failure("aaa", "Envoy/Checks", "101", "2026-11-01T00:00:00Z", &["asan"]),
        ];
        let allowed = [
            failure("ccc", "Envoy/Checks", "103", "2026-11-03T00:00:00Z", &["coverage"]),
            failure("bbb", "Envoy/Checks", "102", "2026-11-02T00:00:00Z", &["coverage"]),
        ];
        let rows = failure_rows(&failures.iter().collect::<Vec<_>>(), &allowed.iter().collect::<Vec<_>>());
        assert_eq!(rows.iter().map(|r| r.run_id.as_str()).collect::<Vec<_>>(), vec!["103", "102", "101"]);
        assert_eq!((rows[0].failed.clone(), rows[0].allowed.clone()), (vec!["tsan".into()], vec!["coverage".into()]));
        assert!(rows[0].is_failure && !rows[1].is_failure);
        assert_eq!(rows[0].when, "2026-11-03 00:00");

        let listed = |allowed: Allowed| -> Vec<&str> {
            rows.iter().filter(|r| allowed.lists(r)).map(|r| r.run_id.as_str()).collect()
        };
        assert_eq!(listed(Allowed::Without), vec!["103", "101"]);
        assert_eq!(listed(Allowed::With), vec!["103", "102", "101"]);
        assert_eq!(listed(Allowed::Only), vec!["103", "102"]);
        assert_eq!(Allowed::Without.jobs(&rows[0]), vec![("tsan", false)]);
        assert_eq!(Allowed::With.jobs(&rows[0]), vec![("tsan", false), ("coverage", true)]);
        assert_eq!(Allowed::Only.jobs(&rows[0]), vec![("coverage", true)]);
        assert_eq!(job_choices(&rows, Allowed::Without), vec!["asan", "tsan"]);
        assert_eq!(job_choices(&rows, Allowed::Only), vec!["coverage"]);
    }

    #[test]
    fn runs_which_are_not_known_are_not_merged() {
        let unknown = |sha: &str, date: &str, job: &str| Failure {
            sha: sha.into(),
            date: date.into(),
            workflow: "Envoy/Checks".into(),
            run_id: String::new(),
            jobs: vec![format!("Check / {job} / ./ci/do_ci.sh {job}")],
        };
        let failures = [unknown("a", "2026-11-01T00:00:00Z", "tsan"), unknown("b", "2026-11-02T00:00:00Z", "asan")];
        let rows = failure_rows(&failures.iter().collect::<Vec<_>>(), &[]);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].sha.as_str(), rows[0].failed.clone()), ("b", vec!["asan".to_string()]));
        assert_eq!((rows[1].sha.as_str(), rows[1].failed.clone()), ("a", vec!["tsan".to_string()]));
    }

    #[test]
    fn allowed_is_in_the_url() {
        for allowed in Allowed::ALL {
            assert_eq!(Allowed::from_value(allowed.value()), allowed);
        }
        assert_eq!(Allowed::from_value("nonsense"), Allowed::Without);
    }
}
