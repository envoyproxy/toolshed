//! A branch over some days, such as the 7 or 30 up to one, which may be of more than one month,
//! from the reports of each.

use super::{Commit, Failure, Report, Tally, day_step_by};
use std::collections::BTreeMap;

/// The `count` days up to a day (`YYYY-MM-DD`), it included, oldest first, as the "last week"
/// and "last month" badges are of the 7 and 30 up to today.
pub fn days_to(end: &str, count: i64) -> Vec<String> {
    (1 - count..=0).map(|step| day_step_by(end, step)).collect()
}

/// The last days of the `count` days before those to `end`, and of those after, which there
/// are only if `end` is before `today`, and then not past it. Each is `count` days from `end`,
/// so that they undo each other, but for one which stops at today.
pub fn steps_to(end: &str, count: i64, today: &str) -> (String, Option<String>) {
    let after = (end < today).then(|| day_step_by(end, count).min(today.to_string()));
    (day_step_by(end, -count), after)
}

/// The months some days (`YYYY-MM-DD`) are in, in order, each once.
pub fn months_in(days: &[String]) -> Vec<String> {
    let mut months: Vec<String> = days.iter().filter_map(|day| day.get(..7)).map(String::from).collect();
    months.dedup();
    months
}

/// A branch over some days, from the reports of the months they are in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    /// How each of the days went, oldest first.
    pub days: Vec<(String, Tally)>,
    /// How all of them went, as the badges count it: by the commits of each day.
    pub tally: Tally,
    /// The commits on the days, each once, newest first.
    pub history: Vec<Commit>,
    /// The runs which failed on the days, each once.
    pub failures: Vec<Failure>,
}

impl Span {
    /// Each day is of the report of its month, as a month's report has only its own. A commit,
    /// or a failed run, which more than one report has is taken from the last of them.
    pub fn of<'a>(days: &[String], branch: &str, report_of: impl Fn(&str) -> Option<&'a Report>) -> Span {
        let on = |time: &str| time.get(..10).is_some_and(|day| days.iter().any(|d| d == day));
        let mut span = Span::default();
        let mut commits: BTreeMap<&str, &Commit> = BTreeMap::new();
        let mut failures: BTreeMap<(&str, &str, &str), &Failure> = BTreeMap::new();
        for month in months_in(days) {
            let Some(data) = report_of(&month).and_then(|report| report.branches.get(branch)) else { continue };
            for commit in data.history.iter().filter(|c| on(&c.date)) {
                commits.insert(&commit.sha, commit);
            }
            for failure in data.failures.iter().filter(|f| on(&f.date)) {
                failures.insert((&failure.sha, &failure.workflow, &failure.run_id), failure);
            }
        }
        for day in days {
            let tally = report_of(day.get(..7).unwrap_or_default())
                .and_then(|report| report.branches.get(branch))
                .and_then(|data| data.days.get(day))
                .map(Tally::of_day)
                .unwrap_or_default();
            span.tally = span.tally + tally;
            span.days.push((day.clone(), tally));
        }
        span.history = commits.into_values().cloned().collect();
        span.history.sort_by(|a, b| b.date.cmp(&a.date));
        span.failures = failures.into_values().cloned().collect();
        span
    }

    /// How a day of them went, if it is one of them.
    pub fn on(&self, day: &str) -> Tally {
        self.days.iter().find(|(d, _)| d == day).map(|(_, tally)| *tally).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Branch, Day};

    /// A report, whose commits and failed runs say which it is of, by `of`.
    fn report(of: &str, days: &[(&str, u32, u32)], commits: &[(&str, &str)]) -> Report {
        let data = Branch {
            days: days
                .iter()
                .map(|(day, with_ci, not_green)| {
                    (day.to_string(), Day { commits_with_ci: *with_ci, commits_not_green: *not_green, ..Default::default() })
                })
                .collect(),
            history: commits
                .iter()
                .map(|(sha, date)| Commit { sha: sha.to_string(), date: date.to_string(), title: of.into(), ..Default::default() })
                .collect(),
            failures: commits
                .iter()
                .map(|(sha, date)| Failure {
                    sha: sha.to_string(),
                    date: date.to_string(),
                    workflow: "w".into(),
                    jobs: vec![of.into()],
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        Report { branches: [("main".to_string(), data)].into(), ..Default::default() }
    }

    #[test]
    fn days_to_a_day_and_the_months_they_are_in() {
        assert_eq!(days_to("2026-12-08", 7), ["2026-12-02", "2026-12-03", "2026-12-04", "2026-12-05", "2026-12-06", "2026-12-07", "2026-12-08"]);
        let across = days_to("2027-01-03", 7);
        assert_eq!((across[0].as_str(), across.len()), ("2026-12-28", 7));
        assert_eq!(months_in(&across), ["2026-12", "2027-01"]);
        assert_eq!(months_in(&days_to("2026-12-08", 7)), ["2026-12"]);
        assert_eq!(days_to("2028-03-01", 7)[0], "2028-02-24");
        let month = days_to("2026-12-08", 30);
        assert_eq!((month[0].as_str(), month.len()), ("2026-11-09", 30));
        // 30 days may be of three months.
        assert_eq!(months_in(&days_to("2026-03-01", 30)), ["2026-01", "2026-02", "2026-03"]);
    }

    #[test]
    fn steps_undo_each_other_but_stop_at_today() {
        let today = "2026-12-08";
        assert_eq!(steps_to("2026-11-20", 7, today), ("2026-11-13".into(), Some("2026-11-27".into())));
        assert_eq!(steps_to("2026-11-27", 7, today).0, "2026-11-20");
        assert_eq!(steps_to("2026-11-01", 30, today), ("2026-10-02".into(), Some("2026-12-01".into())));
        assert_eq!(steps_to("2026-12-01", 30, today).0, "2026-11-01");
        // Not past today, and not after it.
        assert_eq!(steps_to("2026-12-05", 7, today), ("2026-11-28".into(), Some(today.into())));
        assert_eq!(steps_to(today, 7, today), ("2026-12-01".into(), None));
        // Days still to come have those before them, but none after.
        assert_eq!(steps_to("2026-12-20", 7, today), ("2026-12-13".into(), None));
    }

    /// November and December, December's report having the last commit of November again, as
    /// it may, and as it was later.
    fn november_and_december() -> (Report, Report) {
        let november = report(
            "november",
            &[("2026-11-25", 9, 9), ("2026-11-26", 4, 1), ("2026-11-30", 6, 2)],
            &[("a", "2026-11-25T10:00:00Z"), ("b", "2026-11-26T10:00:00Z"), ("c", "2026-11-30T23:00:00Z")],
        );
        let december = report(
            "december",
            &[("2026-12-01", 5, 0), ("2026-12-03", 9, 3), ("2026-12-04", 7, 7)],
            &[("c", "2026-11-30T23:00:00Z"), ("d", "2026-12-03T09:00:00Z"), ("e", "2026-12-04T09:00:00Z")],
        );
        (november, december)
    }

    #[test]
    fn a_span_counts_its_days_as_the_badges_do() {
        let (november, december) = november_and_december();
        let report_of = |month: &str| match month {
            "2026-11" => Some(&november),
            "2026-12" => Some(&december),
            _ => None,
        };
        let span = Span::of(&days_to("2026-12-03", 7), "main", report_of);
        // 27 November to 3 December: 6 + 5 + 9 commits, of which 2 + 3 were not green, and not
        // those of the days before or after.
        assert_eq!(span.tally, Tally { with_ci: 20, not_green: 5 });
        assert_eq!(span.tally.rate(), Some(75.0));
        assert_eq!(span.days.len(), 7);
        assert_eq!(span.on("2026-11-30"), Tally { with_ci: 6, not_green: 2 });
        assert_eq!(span.on("2026-12-02"), Tally::default());
        assert_eq!(span.on("2026-11-25"), Tally::default());
        // 30 days, 9 November to 8 December: (9 + 4 + 6 + 5 + 9 + 7) commits, of which
        // (9 + 1 + 2 + 3 + 7) were not green.
        let month = Span::of(&days_to("2026-12-08", 30), "main", report_of);
        assert_eq!(month.tally, Tally { with_ci: 40, not_green: 22 });
        assert_eq!(month.tally.rate(), Some(45.0));
        // Of another branch, there is nothing, nor of a month there is no report of.
        assert_eq!(Span::of(&days_to("2026-12-03", 7), "release/v1.40", report_of).tally, Tally::default());
        assert!(Span::of(&days_to("2027-01-07", 7), "main", report_of).history.is_empty());
    }

    #[test]
    fn a_span_has_each_commit_and_failed_run_once_as_last_reported() {
        let (november, december) = november_and_december();
        let report_of = |month: &str| match month {
            "2026-11" => Some(&november),
            "2026-12" => Some(&december),
            _ => None,
        };
        let span = Span::of(&days_to("2026-12-03", 7), "main", report_of);
        let shas: Vec<&str> = span.history.iter().map(|c| c.sha.as_str()).collect();
        assert_eq!(shas, ["d", "c"]);
        assert_eq!(span.history[1].title, "december");
        assert_eq!(span.failures.len(), 2);
        let c = span.failures.iter().find(|f| f.sha == "c").unwrap();
        assert_eq!(c.jobs, ["december"]);
        assert_eq!(Span::of(&days_to("2026-12-08", 30), "main", report_of).history.len(), 5);
    }

    #[test]
    fn a_span_of_three_months_is_of_those_reported() {
        // 30 days to 1 March 2026 are 31 January to 1 March.
        let january = report("january", &[("2026-01-30", 8, 8), ("2026-01-31", 4, 1)], &[("a", "2026-01-31T10:00:00Z")]);
        let february = report("february", &[("2026-02-14", 6, 2)], &[("b", "2026-02-14T10:00:00Z")]);
        let march = report("march", &[("2026-03-01", 10, 0)], &[("c", "2026-03-01T10:00:00Z")]);
        let days = days_to("2026-03-01", 30);
        let all = Span::of(&days, "main", |month| match month {
            "2026-01" => Some(&january),
            "2026-02" => Some(&february),
            "2026-03" => Some(&march),
            _ => None,
        });
        assert_eq!(all.tally, Tally { with_ci: 20, not_green: 3 });
        assert_eq!(all.history.iter().map(|c| c.sha.as_str()).collect::<Vec<_>>(), ["c", "b", "a"]);
        // Without February's, its days are of none, and the others are as they were.
        let gap = Span::of(&days, "main", |month| match month {
            "2026-01" => Some(&january),
            "2026-03" => Some(&march),
            _ => None,
        });
        assert_eq!(gap.tally, Tally { with_ci: 14, not_green: 1 });
        assert_eq!(gap.on("2026-02-14"), Tally::default());
        assert_eq!(gap.history.iter().map(|c| c.sha.as_str()).collect::<Vec<_>>(), ["c", "a"]);
    }
}
