//! The reports of postsubmit CI, as `jq/ci/checks.jq` makes them, and what the site works out
//! from them. None of it has to do with the browser, so all of it is tested natively.

mod commits;
mod dates;
mod failures;
mod flash;
mod junit;
mod manifest;
mod oncall;
mod search;
mod span;
mod tally;

pub use commits::*;
pub use dates::*;
pub use failures::*;
pub use flash::*;
pub use junit::*;
pub use manifest::*;
pub use oncall::*;
pub use search::*;
pub use span::*;
pub use tally::*;

use serde::{Deserialize, Deserializer};
use std::collections::{BTreeMap, BTreeSet};

/// How the runs of a workflow, or of several, concluded.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Counts {
    pub success: u32,
    pub failure: u32,
    pub cancelled: u32,
    pub pending: u32,
    pub other: u32,
    pub pass_rate: Option<f64>,
}

/// A day of a branch.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Day {
    pub commits: u32,
    pub commits_with_ci: u32,
    pub commits_not_green: u32,
    pub commits_pass_rate: Option<f64>,
    pub workflows: BTreeMap<String, Counts>,
}

/// A run of a workflow which failed, or in which jobs that are allowed to fail did, and those
/// jobs.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Failure {
    pub sha: String,
    /// When its commit was.
    pub date: String,
    pub workflow: String,
    #[serde(deserialize_with = "string_or_number")]
    pub run_id: String,
    pub jobs: Vec<String>,
}

/// A commit, and the conclusions of the runs of each workflow on it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Commit {
    pub sha: String,
    pub date: String,
    pub title: String,
    /// How the runs of each workflow concluded, the latest last.
    pub checks: BTreeMap<String, Vec<String>>,
    /// The ids of those runs, in the same order, which older reports do not have.
    pub runs: BTreeMap<String, Vec<String>>,
    /// The workflows none of whose checks have started, as they are still queued.
    pub queued: Vec<String>,
    /// When each of those was last queued, which older reports do not say.
    pub queued_since: BTreeMap<String, String>,
}

/// A branch, over the period of a report.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Branch {
    pub commits: u32,
    pub commits_with_ci: u32,
    pub commits_not_green: u32,
    pub commits_pass_rate: Option<f64>,
    pub total: Counts,
    pub groups: BTreeMap<String, Counts>,
    pub workflows: BTreeMap<String, Counts>,
    pub failures: Vec<Failure>,
    pub allowed_failures: Vec<Failure>,
    pub days: BTreeMap<String, Day>,
    pub history: Vec<Commit>,
}

impl Branch {
    /// How the runs of each workflow concluded, over the month or on a day.
    pub fn workflows_on(&self, day: Option<&str>) -> BTreeMap<String, Counts> {
        match day {
            Some(day) => self.days.get(day).map(|d| d.workflows.clone()).unwrap_or_default(),
            None => self.workflows.clone(),
        }
    }
}

/// A report, of a month.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Report {
    pub schema: u32,
    pub repo: String,
    pub period: String,
    pub frame: String,
    pub complete: bool,
    pub generated: String,
    pub since: String,
    pub until: String,
    pub branches: BTreeMap<String, Branch>,
}

/// A repository on GitHub, as links to what is in it.
#[derive(Clone, Debug, PartialEq)]
pub struct GitHub(String);

impl GitHub {
    pub fn new(repo: &str) -> GitHub {
        GitHub(format!("https://github.com/{repo}"))
    }

    pub fn commit(&self, sha: &str) -> String {
        format!("{}/commit/{sha}", self.0)
    }

    /// The checks of a commit, which is where its runs are if which they were is not known.
    pub fn checks(&self, sha: &str) -> String {
        format!("{}/commit/{sha}/checks", self.0)
    }

    /// A run, if its id is known, as some in the reports are not.
    pub fn run(&self, id: &str) -> Option<String> {
        (!id.is_empty()).then(|| format!("{}/actions/runs/{id}", self.0))
    }
}

impl Report {
    pub fn github(&self) -> GitHub {
        GitHub::new(&self.repo)
    }

    /// The branches CI ran on, `main` first, then the newest release.
    pub fn branch_names(&self) -> Vec<String> {
        branch_order(self.branches.iter().filter(|(_, b)| b.commits_with_ci > 0).map(|(name, _)| name))
    }

    /// How a branch, or all of them, went over the month or on a day of it.
    pub fn tally(&self, branch: Option<&str>, day: Option<&str>) -> Tally {
        self.branches
            .iter()
            .filter(|(name, _)| branch.is_none_or(|b| b == *name))
            .map(|(_, data)| match day {
                Some(day) => data.days.get(day).map(Tally::of_day).unwrap_or_default(),
                None => Tally::of(data),
            })
            .fold(Tally::default(), std::ops::Add::add)
    }
}

pub(crate) fn string_or_number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Id {
        String(String),
        Number(u64),
    }
    Ok(match Id::deserialize(deserializer)? {
        Id::String(id) => id,
        Id::Number(id) => id.to_string(),
    })
}

/// The months there are reports of, as their names (`YYYY-MM.json`) are in a listing of them,
/// whether that is the bucket's or a directory's.
pub fn report_months(listing: &str) -> BTreeSet<String> {
    let bytes = listing.as_bytes();
    (0..bytes.len().saturating_sub(11))
        .filter(|&i| {
            listing.is_char_boundary(i)
                && listing.get(i..i + 7).is_some_and(is_month)
                && &bytes[i + 7..i + 12] == b".json"
                && (i == 0 || !bytes[i - 1].is_ascii_digit())
        })
        .map(|i| listing[i..i + 7].to_string())
        .collect()
}

/// A shields.io endpoint badge, as the badges workflow writes them.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Badge {
    pub label: String,
    pub message: String,
}

impl Badge {
    /// The pass rate a badge gives, if it is one.
    pub fn rate(&self) -> Option<f64> {
        self.message.strip_suffix('%')?.parse().ok()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn report(json: &str) -> Report {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn months_are_found_in_listings() {
        let api = r#"{"items": [{"name": "stats/month/2026-02.json"}, {"name": "stats/month/2026-11.json"}]}"#;
        assert_eq!(report_months(api).into_iter().collect::<Vec<_>>(), vec!["2026-02", "2026-11"]);
        let dir = r#"<li><a href="2026-03.json">2026-03.json</a></li><li><a href="x12026-04.json">"#;
        assert_eq!(report_months(dir).into_iter().collect::<Vec<_>>(), vec!["2026-03"]);
        assert!(report_months("").is_empty());
        assert!(report_months("2026-13.json 2026-00.json").is_empty());
        assert_eq!(report_months("é2026-01.json").into_iter().collect::<Vec<_>>(), vec!["2026-01"]);
    }

    #[test]
    fn reads_a_report() {
        let report = report(
            r#"{"schema": 7, "repo": "envoyproxy/envoy", "period": "month", "frame": "2026-11",
                "complete": true, "unknown": [1, 2],
                "branches": {"main": {
                    "commits": 3, "commits_with_ci": 3, "commits_not_green": 1,
                    "commits_pass_rate": 66.67,
                    "workflows": {"Envoy/Checks": {"success": 2, "failure": 1, "pass_rate": 66.67}},
                    "failures": [
                        {"sha": "abc", "date": "2026-11-02T10:00:00Z", "workflow": "Envoy/Checks",
                         "run_id": 123, "jobs": ["Check / tsan / ./ci/do_ci.sh tsan"]},
                        {"sha": "def", "date": "2026-11-03T10:00:00Z", "workflow": "Envoy/Checks",
                         "run_id": "456", "jobs": []}],
                    "days": {"2026-11-02": {"commits": 1, "commits_with_ci": 1,
                                            "commits_not_green": 1, "commits_pass_rate": 0}},
                    "history": [{"sha": "abc", "date": "2026-11-02T10:00:00Z",
                                 "checks": {"Envoy/Checks": ["failure", "success"],
                                            "Envoy/Prechecks": ["success"]}}]},
                    "release/v1.40": {"commits": 1}}}"#,
        );
        let main = &report.branches["main"];
        assert_eq!(main.workflows["Envoy/Checks"].failure, 1);
        assert_eq!(main.workflows["Envoy/Checks"].cancelled, 0);
        assert_eq!(main.failures[0].run_id, "123");
        assert_eq!(main.failures[1].run_id, "456");
        assert_eq!(main.days["2026-11-02"].commits_pass_rate, Some(0.0));
        assert_eq!(report.branch_names(), vec!["main"]);
        assert_eq!(report.tally(None, None), Tally { with_ci: 3, not_green: 1 });
        assert_eq!(report.tally(Some("main"), Some("2026-11-02")), Tally { with_ci: 1, not_green: 1 });
        assert_eq!(report.tally(Some("main"), Some("2026-11-03")), Tally::default());
        assert_eq!(report.tally(Some("other"), None), Tally::default());
    }

    #[test]
    fn links_to_github() {
        let github = GitHub::new("envoyproxy/envoy");
        assert_eq!(github.commit("abc"), "https://github.com/envoyproxy/envoy/commit/abc");
        assert_eq!(github.checks("abc"), "https://github.com/envoyproxy/envoy/commit/abc/checks");
        assert_eq!(github.run("1").unwrap(), "https://github.com/envoyproxy/envoy/actions/runs/1");
        assert_eq!(github.run(""), None);
    }

    #[test]
    fn badges_have_rates() {
        let badge: Badge = serde_json::from_str(r#"{"schemaVersion": 1, "label": "x", "message": "73.4%"}"#).unwrap();
        assert_eq!(badge.rate(), Some(73.4));
        assert_eq!(Badge { message: "passing".into(), ..Default::default() }.rate(), None);
    }
}
