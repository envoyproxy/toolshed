//! The index of a year: what the pages of a year read of the reports of its months, and no
//! more, in one small file, `stats/year/<YYYY>.json`. The reports of a year are megabytes, and
//! its pages draw a few hundred numbers from them.
//!
//! The index has each month as a report with only what the pages of a year read: for each
//! branch, how many commits CI ran on and how many were not green, over the month and on each
//! day, how the runs of each workflow concluded on each day, and the jobs of each failed run, by
//! the day of its commit. So the pages read it as they read the reports.
//!
//! It has the hash of each month's report as it was read too, as the manifest gives it (MD5 in
//! base64), so that a page can tell which months the index is out of date for, if any: those
//! the manifest lists with another hash. A page reads those months' reports in full.
//!
//! ```json
//! {"version": 1, "year": 2026, "hashes": {"2026-11": "cTSjQMFsMY8/WH71faQ/9w=="},
//!  "months": {"2026-11": {"generated": "...", "branches": {"main": {
//!   "commits_with_ci": 260, "commits_not_green": 67,
//!   "days": {"2026-11-02": {"commits_with_ci": 9, "commits_not_green": 2,
//!                           "workflows": {"Envoy/Checks": {"success": 8, "failure": 1}}}},
//!   "failures": [{"date": "2026-11-02", "workflow": "Envoy/Checks", "jobs": ["tsan"]}]}}}}}
//! ```

use super::{Branch, Counts, Report, is_month};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The version of the index that this reads and writes. An index of another version is not
/// read: the pages use the reports.
pub const VERSION: u32 = 1;

/// The index of a year, as it is read.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct YearIndex {
    pub version: u32,
    pub year: i32,
    /// Each month there is a report of, as a report with only what the pages of a year read.
    pub months: BTreeMap<String, Arc<Report>>,
    /// The hash of each month's report that the index was made from.
    pub hashes: BTreeMap<String, String>,
}

impl YearIndex {
    /// Whether this can be read as an index of `year`.
    pub fn is_of(&self, year: i32) -> bool {
        self.version == VERSION && self.year == year
    }

    /// A month as the index has it, if the index is not out of date for it: `listed` is the
    /// hash of the month's report that the manifest lists, if there is a manifest that lists
    /// it. Without one, there is nothing to say that the index is out of date.
    pub fn month(&self, month: &str, listed: Option<&str>) -> Option<&Arc<Report>> {
        let report = self.months.get(month)?;
        match listed {
            Some(listed) => (self.hashes.get(month).map(String::as_str) == Some(listed)).then_some(report),
            None => Some(report),
        }
    }
}

/// A month's report, as the index is made from it.
pub struct MonthReport<'a> {
    /// `YYYY-MM`.
    pub month: &'a str,
    pub report: &'a Report,
    /// The hash of the file it was read from, as the manifest gives it.
    pub hash: &'a str,
}

/// Whether a text is a year (`YYYY`).
pub fn is_year(text: &str) -> bool {
    text.len() == 4 && text.chars().all(|c| c.is_ascii_digit())
}

/// The index of a year, from the reports of its months. Reports of other years are left out.
/// The same reports give the same index, whatever order they are in.
pub fn year_index(year: i32, reports: &[MonthReport]) -> Value {
    let prefix = format!("{year}-");
    let of_year: Vec<&MonthReport> = reports.iter().filter(|m| is_month(m.month) && m.month.starts_with(&prefix)).collect();
    let months: BTreeMap<&str, Value> = of_year.iter().map(|m| (m.month, month_of(m.report))).collect();
    let hashes: BTreeMap<&str, &str> = of_year.iter().filter(|m| !m.hash.is_empty()).map(|m| (m.month, m.hash)).collect();
    json!({ "version": VERSION, "year": year, "hashes": hashes, "months": months })
}

/// The years there are reports of, from their months, oldest first.
pub fn years_of<'a>(months: impl IntoIterator<Item = &'a str>) -> Vec<i32> {
    let mut years: Vec<i32> = months.into_iter().filter(|month| is_month(month)).filter_map(|month| month[..4].parse().ok()).collect();
    years.sort_unstable();
    years.dedup();
    years
}

/// A month's report with only what the pages of a year read.
fn month_of(report: &Report) -> Value {
    let mut month = Map::new();
    // What says how old it is, so that a page can tell it from a newer report of the month.
    put(&mut month, "schema", json!(report.schema), report.schema != 0);
    for (name, text) in [("repo", &report.repo), ("generated", &report.generated), ("since", &report.since), ("until", &report.until)] {
        put(&mut month, name, json!(text), !text.is_empty());
    }
    put(&mut month, "complete", json!(true), report.complete);
    let branches: Map<String, Value> = report.branches.iter().map(|(name, branch)| (name.clone(), branch_of(branch))).collect();
    month.insert("branches".into(), Value::Object(branches));
    Value::Object(month)
}

fn branch_of(branch: &Branch) -> Value {
    let mut out = Map::new();
    put(&mut out, "commits_with_ci", json!(branch.commits_with_ci), branch.commits_with_ci != 0);
    put(&mut out, "commits_not_green", json!(branch.commits_not_green), branch.commits_not_green != 0);
    let days: Map<String, Value> = branch
        .days
        .iter()
        .map(|(date, day)| {
            let mut out = Map::new();
            put(&mut out, "commits_with_ci", json!(day.commits_with_ci), day.commits_with_ci != 0);
            put(&mut out, "commits_not_green", json!(day.commits_not_green), day.commits_not_green != 0);
            let workflows: Map<String, Value> = day.workflows.iter().map(|(name, counts)| (name.clone(), counts_of(counts))).collect();
            put(&mut out, "workflows", Value::Object(workflows), !day.workflows.is_empty());
            (date.clone(), Value::Object(out))
        })
        .collect();
    put(&mut out, "days", Value::Object(days), !branch.days.is_empty());
    // A run is counted on the day of its commit, so that day is all that is kept of its date.
    let failures: Vec<Value> = branch
        .failures
        .iter()
        .map(|failure| json!({ "date": failure.date.get(..10).unwrap_or(&failure.date), "workflow": failure.workflow, "jobs": failure.jobs }))
        .collect();
    put(&mut out, "failures", Value::Array(failures), !branch.failures.is_empty());
    Value::Object(out)
}

/// How the runs of a workflow concluded, as far as the pages of a year count them.
fn counts_of(counts: &Counts) -> Value {
    let mut out = Map::new();
    for (name, count) in [("success", counts.success), ("failure", counts.failure), ("cancelled", counts.cancelled)] {
        put(&mut out, name, json!(count), count != 0);
    }
    Value::Object(out)
}

/// Adds a field only if it says something, which keeps the index small.
fn put(object: &mut Map<String, Value>, name: &str, value: Value, says: bool) {
    if says {
        object.insert(name.into(), value);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::report;
    use super::super::{Tally, default_branches, weeks, year_rows};
    use super::*;

    fn november() -> Report {
        report(
            r#"{"schema": 7, "repo": "example/repo", "period": "month", "frame": "2026-11", "generated": "2026-11-30T23:00:00Z",
                "complete": true, "branches": {
                "main": {"commits": 4, "commits_with_ci": 3, "commits_not_green": 1, "commits_pass_rate": 66.7,
                    "total": {"success": 9, "failure": 1}, "groups": {"build": {"success": 3}},
                    "workflows": {"Build": {"success": 3, "failure": 1}},
                    "days": {"2026-11-02": {"commits": 2, "commits_with_ci": 2, "commits_not_green": 1,
                                            "workflows": {"Build": {"success": 1, "failure": 1, "pending": 2, "pass_rate": 50.0}}},
                             "2026-11-09": {"commits": 2, "commits_with_ci": 1,
                                            "workflows": {"Build": {"success": 2, "cancelled": 0}}}},
                    "failures": [{"sha": "aaa1111000", "date": "2026-11-02T10:00:00Z", "workflow": "Build", "run_id": 7,
                                  "jobs": ["Check / lint / x"]}],
                    "allowed_failures": [{"sha": "aaa1111000", "date": "2026-11-02T10:00:00Z", "workflow": "Build", "run_id": 7,
                                          "jobs": ["flaky"]}],
                    "history": [{"sha": "aaa1111000", "date": "2026-11-02T10:00:00Z", "title": "a title",
                                 "checks": {"Build": ["failure"]}}]},
                "release/v1.2": {"commits": 1, "commits_with_ci": 1,
                    "days": {"2026-11-03": {"commits": 1, "commits_with_ci": 1, "workflows": {"Build": {"success": 1}}}}}}}"#,
        )
    }

    fn december() -> Report {
        report(
            r#"{"generated": "2026-12-01T01:00:00Z", "branches": {"main": {"commits_with_ci": 1,
                "days": {"2026-12-01": {"commits_with_ci": 1, "workflows": {"Build": {"success": 1}}}}}}}"#,
        )
    }

    fn of<'a>(month: &'a str, report: &'a Report) -> MonthReport<'a> {
        MonthReport { month, report, hash: "hash" }
    }

    fn read(index: &Value) -> YearIndex {
        serde_json::from_value(index.clone()).unwrap()
    }

    #[test]
    fn the_pages_of_a_year_read_the_same_from_the_index_as_from_the_reports() {
        let (november, december) = (november(), december());
        let index = read(&year_index(2026, &[of("2026-11", &november), of("2026-12", &december)]));
        assert!(index.is_of(2026));
        assert_eq!(index.months.keys().collect::<Vec<_>>(), ["2026-11", "2026-12"]);
        let full = [Some(&november), Some(&december)];
        let slim: Vec<Option<&Report>> = ["2026-11", "2026-12"].iter().map(|m| index.months.get(*m).map(|r| &**r)).collect();
        let order = default_branches();
        assert_eq!(year_rows(&slim, &order), year_rows(&full, &order));
        let by_month = |m: &str| match m {
            "2026-11" => Some(&november),
            "2026-12" => Some(&december),
            _ => None,
        };
        for branch in [None, Some("main"), Some("release/v1.2")] {
            let of_index = weeks(2026, "2026-12-31", |m| index.months.get(m).map(|r| &**r), branch);
            assert_eq!(of_index, weeks(2026, "2026-12-31", by_month, branch), "{branch:?}");
            assert!(of_index.iter().any(|week| week.tally.with_ci > 0), "{branch:?}");
        }
        let main = &index.months["2026-11"].branches["main"];
        assert_eq!(Tally::of(main), Tally { with_ci: 3, not_green: 1 });
        assert_eq!(index.months["2026-11"].tally(None, None), november.tally(None, None));
    }

    #[test]
    fn the_index_keeps_only_what_the_pages_of_a_year_read() {
        let index = year_index(2026, &[of("2026-11", &november())]);
        let main = &index["months"]["2026-11"]["branches"]["main"];
        for gone in ["history", "allowed_failures", "groups", "total", "workflows", "commits", "commits_pass_rate"] {
            assert!(main.get(gone).is_none(), "{gone}");
        }
        assert_eq!(main["failures"], json!([{"date": "2026-11-02", "workflow": "Build", "jobs": ["Check / lint / x"]}]));
        assert_eq!(main["days"]["2026-11-02"]["workflows"]["Build"], json!({"success": 1, "failure": 1}));
        // Nothing is written that says nothing.
        assert_eq!(main["days"]["2026-11-09"], json!({"commits_with_ci": 1, "workflows": {"Build": {"success": 2}}}));
        assert_eq!(index["months"]["2026-11"]["generated"], "2026-11-30T23:00:00Z");
        assert_eq!(index["version"], VERSION);
    }

    #[test]
    fn the_same_reports_give_the_same_index() {
        let (november, december) = (november(), december());
        let one = serde_json::to_string(&year_index(2026, &[of("2026-11", &november), of("2026-12", &december)])).unwrap();
        let other = serde_json::to_string(&year_index(2026, &[of("2026-12", &december), of("2026-11", &november)])).unwrap();
        assert_eq!(one, other);
        // Of a year, only its own months.
        let index = read(&year_index(2026, &[of("2025-12", &december), of("2026-11", &november), of("not a month", &december)]));
        assert_eq!(index.months.keys().collect::<Vec<_>>(), ["2026-11"]);
    }

    #[test]
    fn a_month_is_read_from_the_index_only_if_the_manifest_lists_the_report_it_was_made_from() {
        let november = november();
        let index = read(&year_index(2026, &[MonthReport { month: "2026-11", report: &november, hash: "one" }]));
        assert_eq!(index.hashes["2026-11"], "one");
        assert!(index.month("2026-11", Some("one")).is_some());
        assert!(index.month("2026-11", Some("two")).is_none());
        assert!(index.month("2026-11", None).is_some());
        assert!(index.month("2026-10", None).is_none());
        // An index without hashes is out of date for any month a manifest lists.
        let unhashed = read(&year_index(2026, &[MonthReport { month: "2026-11", report: &november, hash: "" }]));
        assert!(unhashed.hashes.is_empty() && unhashed.month("2026-11", Some("one")).is_none());
    }

    #[test]
    fn an_index_of_another_version_or_year_is_not_read() {
        let index = read(&json!({"version": VERSION + 1, "year": 2026}));
        assert!(!index.is_of(2026));
        assert!(!read(&json!({"version": VERSION, "year": 2025})).is_of(2026));
        assert!(!YearIndex::default().is_of(0));
    }

    #[test]
    fn years_are_found_from_months() {
        assert_eq!(years_of(["2026-11", "2025-01", "2026-01", "nonsense", "2026-13"]), [2025, 2026]);
        assert!(is_year("2026") && !is_year("26") && !is_year("2026-11"));
    }
}
