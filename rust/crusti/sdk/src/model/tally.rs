//! Pass and failure rates, and what they add up to over days, weeks, months and years.

use super::{Branch, Counts, Day, Failure, Report, week_days};
use std::collections::BTreeMap;
use std::ops::Add;

/// How many commits CI ran on and how many of them were not all green, which adds up over
/// months, as their rates do not.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tally {
    pub with_ci: u32,
    pub not_green: u32,
}

impl Tally {
    pub fn of(branch: &Branch) -> Self {
        Tally { with_ci: branch.commits_with_ci, not_green: branch.commits_not_green }
    }

    pub fn of_day(day: &Day) -> Self {
        Tally { with_ci: day.commits_with_ci, not_green: day.commits_not_green }
    }

    /// The percentage of the commits which fully passed, if CI ran on any.
    pub fn rate(&self) -> Option<f64> {
        (self.with_ci > 0).then(|| {
            f64::from(self.with_ci.saturating_sub(self.not_green)) * 100.0 / f64::from(self.with_ci)
        })
    }

    /// What it is, as it is said on hover.
    pub fn title(&self) -> String {
        format!("CI ran on {} commits, {} had a failed or cancelled workflow", self.with_ci, self.not_green)
    }

    /// What it is, with its rate, or that CI did not run, as a day or month is said to be.
    pub fn describe(tally: Option<Tally>, what: &str) -> String {
        match tally.filter(|t| t.with_ci > 0) {
            Some(t) => format!("{what}: {}, {}", rate_text(t.rate()), t.title()),
            None => format!("{what}: CI did not run"),
        }
    }

    /// The same for a day (`YYYY-MM-DD`), as of `today`. A day with no CI is still to come if
    /// it is after today, and has had none yet if it is today.
    pub fn describe_day(tally: Option<Tally>, what: &str, date: &str, today: &str) -> String {
        match tally.filter(|t| t.with_ci > 0) {
            None if date > today => format!("{what}: still to come"),
            tally => Tally::describe_so_far(tally, what, date == today),
        }
    }

    /// The same for a day, week or month that is not over yet, if `now`: one with no CI has
    /// had none yet.
    pub fn describe_so_far(tally: Option<Tally>, what: &str, now: bool) -> String {
        match tally.filter(|t| t.with_ci > 0) {
            None if now => format!("{what}: no CI yet"),
            tally => Tally::describe(tally, what),
        }
    }
}

impl Add for Tally {
    type Output = Tally;

    fn add(self, other: Tally) -> Tally {
        Tally {
            with_ci: self.with_ci.saturating_add(other.with_ci),
            not_green: self.not_green.saturating_add(other.not_green),
        }
    }
}

/// The class of a pass rate, on the scale the reports use: all, from 90%, from 80%, and below.
pub fn rate_class(rate: Option<f64>) -> &'static str {
    match rate {
        None => "rate-none",
        Some(rate) if rate >= 100.0 => "rate-100",
        Some(rate) if rate >= 90.0 => "rate-90",
        Some(rate) if rate >= 80.0 => "rate-80",
        Some(_) => "rate-0",
    }
}

/// A pass rate as it is shown: `100%` when all passed, as `100.0%` reads as rounded.
pub fn rate_text(rate: Option<f64>) -> String {
    match rate {
        None => "–".into(),
        Some(rate) if rate >= 100.0 => "100%".into(),
        Some(rate) => format!("{rate:.1}%"),
    }
}

/// How deep a value is, of the most there is, from 0 to 1, as failures are shaded.
pub fn depth(value: f64, max: f64) -> f64 {
    if max > 0.0 { (value / max).clamp(0.0, 1.0) } else { 0.0 }
}

/// A percentage of runs, as the failure rates are shown.
pub fn percent(rate: Option<f64>) -> String {
    rate.map_or_else(|| "–".into(), |rate| format!("{rate:.1}%"))
}

/// The default order of branches, for a site whose `config.json` gives no `branches`: names
/// and globs, in order. A glob has `*` for any text, `/` included.
pub const BRANCHES: [&str; 2] = ["main", "release/v*"];

/// Whether a branch name matches a pattern, where `*` is any text, `/` included.
pub fn branch_matches(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = name.strip_prefix(first) else { return false };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else { return rest.is_empty() };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.len() >= last.len() && rest.ends_with(last)
}

/// The version a branch name ends in: its last part, with or without a `v`, as numbers split
/// by dots, such as `2.10` of `stable/v2.10`. None if that part is not a version.
fn version_of(name: &str) -> Option<Vec<u64>> {
    let last = name.rsplit('/').next().unwrap_or(name);
    let last = last.strip_prefix('v').unwrap_or(last);
    let number = |part: &str| (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())).then(|| part.parse().ok()).flatten();
    last.split('.').map(number).collect()
}

/// Branches in the order that `order` gives (`BRANCHES` by default). A branch goes where the
/// first name or glob that matches it is. Of those a glob matches, the newest version goes
/// first, and any whose last part is not a version go after them, by name. Branches that
/// nothing matches go last, by name.
pub fn branch_order<'a>(names: impl IntoIterator<Item = &'a String>, order: &[String]) -> Vec<String> {
    let mut names: Vec<String> = names.into_iter().cloned().collect();
    names.sort_by_cached_key(|name| {
        let place = order.iter().position(|pattern| branch_matches(pattern, name)).unwrap_or(order.len());
        // Newer first. Of two versions that start the same, the longer is newer.
        let unmatched = place == order.len();
        let version = if unmatched { None } else { version_of(name) };
        (place, version.is_none(), std::cmp::Reverse(version.unwrap_or_default()), name.clone())
    });
    names.dedup();
    names
}

/// The default order of branches (`BRANCHES`), as owned names.
pub fn default_branches() -> Vec<String> {
    BRANCHES.iter().map(|branch| branch.to_string()).collect()
}

/// The short name of a job, which is what GitHub names it within its workflow and caller:
/// `Check / tsan / ./ci/do_ci.sh tsan` is `tsan`, and `Check / upload / upload (coverage)` is
/// `upload (coverage)`, as there is more than one upload.
pub fn job_label(name: &str) -> String {
    let parts: Vec<&str> = name.split(" / ").map(str::trim).collect();
    match parts.as_slice() {
        [] => String::new(),
        [only] => (*only).into(),
        [caller, _] => (*caller).into(),
        [_, middle @ .., last] => {
            let middle = middle.join(" / ");
            if last.starts_with(&middle) && *last != middle { (*last).into() } else { middle }
        }
    }
}

/// The short names of the jobs of a failure, each once.
pub fn job_labels(failure: &Failure) -> Vec<String> {
    let mut labels: Vec<String> = failure.jobs.iter().map(|job| job_label(job)).collect();
    labels.sort();
    labels.dedup();
    labels
}

/// The jobs which failed most, in these failures, as (workflow, job, in how many runs).
pub fn most_failed(failures: &[&Failure]) -> Vec<(String, String, u32)> {
    let mut counts: BTreeMap<(String, String), u32> = BTreeMap::new();
    for failure in failures {
        for job in job_labels(failure) {
            *counts.entry((failure.workflow.clone(), job)).or_default() += 1;
        }
    }
    let mut jobs: Vec<_> = counts.into_iter().map(|((w, j), n)| (w, j, n)).collect();
    jobs.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| (&a.0, &a.1).cmp(&(&b.0, &b.1))));
    jobs
}

/// The workflows, those with the most failures first.
pub fn workflow_rows(workflows: &BTreeMap<String, Counts>) -> Vec<(String, Counts)> {
    let mut rows: Vec<_> = workflows.iter().map(|(n, c)| (n.clone(), c.clone())).collect();
    rows.sort_by(|a, b| {
        (b.1.failure + b.1.cancelled).cmp(&(a.1.failure + a.1.cancelled)).then_with(|| a.0.cmp(&b.0))
    });
    rows
}

/// A branch over the months of a year.
#[derive(Clone, Debug, PartialEq)]
pub struct YearRow {
    pub branch: String,
    /// What is known of each month, in order, if the branch had CI in it.
    pub months: Vec<Option<Tally>>,
    pub total: Tally,
}

/// The branches over the months of a year, from the reports of those months there are.
/// They are in the order `order` gives (`branch_order`).
pub fn year_rows(months: &[Option<&Report>], order: &[String]) -> Vec<YearRow> {
    let names = branch_order(months.iter().flatten().flat_map(|report| report.branches.keys()), order);
    names
        .into_iter()
        .map(|branch| {
            let cells: Vec<Option<Tally>> = months
                .iter()
                .map(|report| {
                    report
                        .and_then(|report| report.branches.get(&branch))
                        .map(Tally::of)
                        .filter(|tally| tally.with_ci > 0)
                })
                .collect();
            let total = cells.iter().flatten().fold(Tally::default(), |sum, t| sum + *t);
            YearRow { branch, months: cells, total }
        })
        .filter(|row| row.total.with_ci > 0)
        .collect()
}

/// How many runs there were, and how many did not pass.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Runs {
    pub runs: u32,
    pub bad: u32,
}

impl Runs {
    pub fn of(counts: &Counts) -> Runs {
        Runs {
            runs: counts.success + counts.failure + counts.cancelled,
            bad: counts.failure + counts.cancelled,
        }
    }

    /// The percentage of the runs which did not pass, if there were any.
    pub fn rate(&self) -> Option<f64> {
        (self.runs > 0).then(|| f64::from(self.bad.min(self.runs)) * 100.0 / f64::from(self.runs))
    }
}

impl Add for Runs {
    type Output = Runs;

    fn add(self, other: Runs) -> Runs {
        Runs { runs: self.runs.saturating_add(other.runs), bad: self.bad.saturating_add(other.bad) }
    }
}

/// The percentage of the runs of its workflow in which a job failed, as the reports have the
/// runs of workflows and not of jobs.
pub fn job_rate(failed: u32, runs: u32) -> Option<f64> {
    (runs > 0).then(|| f64::from(failed.min(runs)) * 100.0 / f64::from(runs))
}

/// A branch, or all of them, over some days of a year.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Week {
    pub start: String,
    pub tally: Tally,
    pub workflows: BTreeMap<String, Runs>,
    /// How many runs each job failed in, by workflow and job.
    pub jobs: BTreeMap<(String, String), u32>,
}

impl Week {
    /// The month it starts in.
    pub fn month(&self) -> &str {
        self.start.get(..7).unwrap_or_default()
    }

    pub fn runs(&self, workflow: &str) -> Runs {
        self.workflows.get(workflow).copied().unwrap_or_default()
    }

    pub fn failed(&self, workflow: &str, job: &str) -> u32 {
        self.jobs.get(&(workflow.to_string(), job.to_string())).copied().unwrap_or(0)
    }

    pub fn job_rate(&self, workflow: &str, job: &str) -> Option<f64> {
        job_rate(self.failed(workflow, job), self.runs(workflow).runs)
    }

    pub fn add(&mut self, other: &Week) {
        self.tally = self.tally + other.tally;
        for (name, runs) in &other.workflows {
            let total = self.workflows.entry(name.clone()).or_default();
            *total = *total + *runs;
        }
        for (job, count) in &other.jobs {
            *self.jobs.entry(job.clone()).or_default() += count;
        }
    }
}

/// Branches over the weeks of a year up to `today`, from the reports of its months: one, or
/// all of them together if none is given.
pub fn weeks<'a>(
    year: i32,
    today: &str,
    report_of: impl Fn(&str) -> Option<&'a Report>,
    branch: Option<&str>,
) -> Vec<Week> {
    week_days(year, today)
        .into_iter()
        .map(|days| {
            let mut week = Week { start: days[0].clone(), ..Default::default() };
            for date in &days {
                let Some(report) = report_of(&date[..7]) else { continue };
                for (_, data) in report.branches.iter().filter(|(name, _)| branch.is_none_or(|b| b == *name)) {
                    if let Some(day) = data.days.get(date) {
                        week.tally = week.tally + Tally::of_day(day);
                        for (name, counts) in &day.workflows {
                            let runs = week.workflows.entry(name.clone()).or_default();
                            *runs = *runs + Runs::of(counts);
                        }
                    }
                    for failure in data.failures.iter().filter(|f| f.date.starts_with(date.as_str())) {
                        for job in job_labels(failure) {
                            *week.jobs.entry((failure.workflow.clone(), job)).or_default() += 1;
                        }
                    }
                }
            }
            week
        })
        .collect()
}

/// The workflows and the jobs which failed most, over some weeks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trends {
    /// Those which failed most first, and of those as often, those which failed the most of
    /// their runs.
    pub workflows: Vec<(String, Runs)>,
    /// (workflow, job, in how many runs), in the same order.
    pub jobs: Vec<(String, String, u32)>,
}

impl Trends {
    pub fn of(weeks: &[Week], most_jobs: usize) -> Trends {
        let mut all = Week::default();
        for week in weeks {
            all.add(week);
        }
        let runs_of = |workflow: &str| all.runs(workflow).runs;
        let mut jobs: Vec<(String, String, u32)> = all.jobs.iter().map(|((w, j), n)| (w.clone(), j.clone(), *n)).collect();
        jobs.sort_by(|a, b| {
            let rate = |job: &(String, String, u32)| job_rate(job.2, runs_of(&job.0)).unwrap_or(0.0);
            b.2.cmp(&a.2).then_with(|| rate(b).total_cmp(&rate(a))).then_with(|| (&a.0, &a.1).cmp(&(&b.0, &b.1)))
        });
        jobs.truncate(most_jobs);
        let mut workflows: Vec<(String, Runs)> = all.workflows.into_iter().filter(|(_, r)| r.runs > 0).collect();
        workflows.sort_by(|a, b| {
            let rate = |r: &Runs| r.rate().unwrap_or(0.0);
            b.1.bad.cmp(&a.1.bad).then_with(|| rate(&b.1).total_cmp(&rate(&a.1))).then_with(|| a.0.cmp(&b.0))
        });
        Trends { workflows, jobs }
    }

    /// The runs of a workflow, over all the weeks.
    pub fn runs(&self, workflow: &str) -> Runs {
        self.workflows.iter().find(|(name, _)| name == workflow).map_or_else(Runs::default, |(_, runs)| *runs)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::report;
    use super::*;

    #[test]
    fn branches_are_in_the_order_given() {
        let names: Vec<String> = ["lts/v3", "stable/v2.9", "other", "stable/main", "stable/v2.10", "lts/v10", "stable/next", "stable/v2.10.1", "alpha"]
            .map(String::from)
            .to_vec();
        let order = |patterns: &[&str]| branch_order(&names, &patterns.iter().map(|p| p.to_string()).collect::<Vec<_>>());
        // A name first, then the versions of a glob newest first, then those of it that are
        // not versions, by name. Then another glob, then what nothing matches, by name.
        assert_eq!(
            order(&["stable/main", "stable/*", "lts/*"]),
            ["stable/main", "stable/v2.10.1", "stable/v2.10", "stable/v2.9", "stable/next", "lts/v10", "lts/v3", "alpha", "other"]
        );
        // A branch goes where the first pattern that matches it is. Within a glob, versions
        // are compared whatever comes before them.
        assert_eq!(order(&["*/v*", "stable/main"])[..6], ["lts/v10", "lts/v3", "stable/v2.10.1", "stable/v2.10", "stable/v2.9", "stable/main"]);
        // A version without a `v` is one too.
        let plain: Vec<String> = ["stable/1.9", "stable/1.40", "stable/main", "stable/1.39"].map(String::from).to_vec();
        let given: Vec<String> = ["stable/main", "stable/*"].map(String::from).to_vec();
        assert_eq!(branch_order(&plain, &given), ["stable/main", "stable/1.40", "stable/1.39", "stable/1.9"]);
        // With no order, all are by name.
        assert_eq!(order(&[])[..3], ["alpha", "lts/v10", "lts/v3"]);
        // The default is main, then the release branches, newest first, then any others.
        let names: Vec<String> = ["release/v1.9", "zeta", "main", "release/v1.40", "alpha", "release/v1.39"].map(String::from).to_vec();
        assert_eq!(branch_order(&names, &default_branches()), ["main", "release/v1.40", "release/v1.39", "release/v1.9", "alpha", "zeta"]);
    }

    #[test]
    fn globs_match_any_text() {
        assert!(branch_matches("release/v*", "release/v1.40"));
        assert!(!branch_matches("release/v*", "release/1.40"));
        assert!(branch_matches("*", "a/b"));
        assert!(branch_matches("a*b*c", "a/x/b/y/c"));
        assert!(!branch_matches("a*b*c", "a/x/c"));
        assert!(branch_matches("main", "main"));
        assert!(!branch_matches("main", "mainline"));
        assert!(!branch_matches("ab*ba", "aba"));
        assert!(branch_matches("x*", "x"));
        assert_eq!(version_of("stable/v2.10"), Some(vec![2, 10]));
        assert_eq!(version_of("stable/1.40"), Some(vec![1, 40]));
        assert_eq!(version_of("stable/v+2"), None);
        assert_eq!(version_of("stable/v1.40-rc"), None);
        assert_eq!(version_of("stable/v"), None);
    }

    #[test]
    fn depth_is_of_the_most() {
        assert_eq!(depth(2.0, 4.0), 0.5);
        assert_eq!(depth(5.0, 4.0), 1.0);
        assert_eq!(depth(1.0, 0.0), 0.0);
    }

    #[test]
    fn tallies_add_up_to_a_rate() {
        assert_eq!(Tally::default().rate(), None);
        let tally = Tally { with_ci: 478, not_green: 119 } + Tally { with_ci: 108, not_green: 36 };
        assert_eq!(tally, Tally { with_ci: 586, not_green: 155 });
        assert_eq!(rate_text(tally.rate()), "73.5%");
        assert_eq!(rate_text(Tally { with_ci: 3, not_green: 0 }.rate()), "100%");
        assert_eq!(rate_text(None), "–");
        // A report which says more were not green than CI ran on has none that passed.
        assert_eq!(Tally { with_ci: 1, not_green: 2 }.rate(), Some(0.0));
        assert_eq!(Tally::describe(None, "2026-11-05"), "2026-11-05: CI did not run");
        let day = |date: &str| Tally::describe_day(None, date, date, "2026-11-05");
        assert_eq!(day("2026-11-04"), "2026-11-04: CI did not run");
        assert_eq!(day("2026-11-05"), "2026-11-05: no CI yet");
        assert_eq!(day("2026-11-06"), "2026-11-06: still to come");
        assert_eq!(Tally::describe_so_far(None, "Nov", true), "Nov: no CI yet");
        assert_eq!(Tally::describe_so_far(None, "Nov", false), "Nov: CI did not run");
        let ran = Some(Tally { with_ci: 4, not_green: 1 });
        assert_eq!(Tally::describe_day(ran, "d", "2026-11-06", "2026-11-05"), Tally::describe(ran, "d"));
        assert_eq!(
            Tally::describe(Some(Tally { with_ci: 4, not_green: 1 }), "Nov"),
            "Nov: 75.0%, CI ran on 4 commits, 1 had a failed or cancelled workflow"
        );
    }

    #[test]
    fn rates_have_the_scale_of_the_reports() {
        assert_eq!(rate_class(None), "rate-none");
        assert_eq!(rate_class(Some(100.0)), "rate-100");
        assert_eq!(rate_class(Some(99.9)), "rate-90");
        assert_eq!(rate_class(Some(90.0)), "rate-90");
        assert_eq!(rate_class(Some(80.0)), "rate-80");
        assert_eq!(rate_class(Some(79.9)), "rate-0");
        assert_eq!(percent(None), "–");
        assert_eq!(percent(Some(100.0)), "100.0%");
    }

    #[test]
    fn branches_are_main_then_newest_release() {
        let names: Vec<String> = ["release/v1.9", "other", "release/v1.40", "main", "release/v1.39"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(branch_order(&names, &default_branches()), vec!["main", "release/v1.40", "release/v1.39", "release/v1.9", "other"]);
    }

    #[test]
    fn jobs_have_short_names() {
        assert_eq!(job_label("Check / tsan / ./ci/do_ci.sh tsan"), "tsan");
        assert_eq!(job_label("Check / OpenSSL (asan) / ./ci/do_ci.sh openssl.asan"), "OpenSSL (asan)");
        assert_eq!(job_label("Check / upload / upload (coverage)"), "upload (coverage)");
        assert_eq!(job_label("Check / upload / upload (fuzz_coverage)"), "upload (fuzz_coverage)");
        assert_eq!(job_label("Build / Server (x64) / Docker OCI / [x64] ./ci/do_ci.sh docker"), "Server (x64) / Docker OCI");
        assert_eq!(job_label("tsan / tsan / bazel tsan"), "tsan");
        assert_eq!(job_label("ios-tests (Run swift library tests) / bazel swift-tests"), "ios-tests (Run swift library tests)");
        assert_eq!(job_label("build"), "build");
        let failure = Failure {
            jobs: vec!["Check / upload / upload".into(), "Check / upload / upload".into(), "Check / tsan / x".into()],
            ..Default::default()
        };
        assert_eq!(job_labels(&failure), vec!["tsan", "upload"]);
    }

    #[test]
    fn most_failed_counts_runs_of_jobs_by_workflow() {
        let failure = |date: &str, jobs: &[&str]| Failure {
            date: date.into(),
            workflow: "Envoy/Checks".into(),
            jobs: jobs.iter().map(|j| format!("Check / {j} / ./ci/do_ci.sh {j}")).collect(),
            ..Default::default()
        };
        let failures = [
            failure("2026-11-01T01:00:00Z", &["tsan", "asan"]),
            failure("2026-11-02T01:00:00Z", &["tsan", "tsan"]),
            failure("2026-11-02T02:00:00Z", &["msan"]),
        ];
        let all: Vec<&Failure> = failures.iter().collect();
        assert_eq!(
            most_failed(&all),
            vec![
                ("Envoy/Checks".into(), "tsan".into(), 2),
                ("Envoy/Checks".into(), "asan".into(), 1),
                ("Envoy/Checks".into(), "msan".into(), 1),
            ]
        );
    }

    #[test]
    fn workflows_with_most_failures_first() {
        let counts = |failure, cancelled| Counts { failure, cancelled, ..Default::default() };
        let workflows: BTreeMap<String, Counts> =
            [("a".to_string(), counts(0, 0)), ("b".to_string(), counts(1, 3)), ("c".to_string(), counts(2, 0))]
                .into_iter()
                .collect();
        let names: Vec<String> = workflow_rows(&workflows).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, vec!["b", "c", "a"]);
    }

    #[test]
    fn years_are_rows_of_branches_by_month() {
        let november = report(
            r#"{"branches": {"main": {"commits_with_ci": 10, "commits_not_green": 2},
                             "release/v1.40": {"commits_with_ci": 0},
                             "release/v1.39": {"commits_with_ci": 4, "commits_not_green": 0}}}"#,
        );
        let december = report(r#"{"branches": {"main": {"commits_with_ci": 5, "commits_not_green": 5}}}"#);
        let rows = year_rows(&[None, Some(&november), Some(&december)], &default_branches());
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].branch, "main");
        assert_eq!(
            rows[0].months,
            vec![None, Some(Tally { with_ci: 10, not_green: 2 }), Some(Tally { with_ci: 5, not_green: 5 })]
        );
        assert_eq!(rows[0].total, Tally { with_ci: 15, not_green: 7 });
        assert_eq!(rows[1].branch, "release/v1.39");
        assert_eq!(rows[1].months[2], None);
    }

    fn january() -> Report {
        report(
            r#"{"branches": {
                "main": {
                    "days": {
                        "2026-01-01": {"commits_with_ci": 2, "commits_not_green": 1,
                                       "workflows": {"Envoy/Checks": {"success": 1, "failure": 1}}},
                        "2026-01-07": {"commits_with_ci": 2, "commits_not_green": 0,
                                       "workflows": {"Envoy/Checks": {"success": 2}}},
                        "2026-01-08": {"commits_with_ci": 4, "commits_not_green": 2,
                                       "workflows": {"Envoy/Checks": {"success": 2, "cancelled": 2}}}},
                    "failures": [
                        {"date": "2026-01-01T10:00:00Z", "workflow": "Envoy/Checks",
                         "jobs": ["Check / tsan / x", "Check / asan / x"]},
                        {"date": "2026-01-08T10:00:00Z", "workflow": "Envoy/Checks",
                         "jobs": ["Check / tsan / x"]}]},
                "release/v1.40": {
                    "days": {
                        "2026-01-02": {"commits_with_ci": 1, "commits_not_green": 1,
                                       "workflows": {"Envoy/Checks": {"failure": 1}}}},
                    "failures": [
                        {"date": "2026-01-02T10:00:00Z", "workflow": "Envoy/Checks",
                         "jobs": ["Check / tsan / x"]}]}}}"#,
        )
    }

    #[test]
    fn weeks_are_of_days_from_the_first_of_the_year() {
        let january = january();
        let report_of = |month: &str| (month == "2026-01").then_some(&january);
        let weeks = weeks(2026, "2026-02-03T12:00:00Z", report_of, Some("main"));
        assert_eq!(weeks.len(), 5);
        assert_eq!(weeks[0].start, "2026-01-01");
        assert_eq!(weeks[0].tally, Tally { with_ci: 4, not_green: 1 });
        assert_eq!(weeks[0].workflows["Envoy/Checks"], Runs { runs: 4, bad: 1 });
        assert_eq!(weeks[0].job_rate("Envoy/Checks", "tsan"), Some(25.0));
        assert_eq!(weeks[1].start, "2026-01-08");
        assert_eq!(weeks[1].workflows["Envoy/Checks"].rate(), Some(50.0));
        assert_eq!(weeks[1].job_rate("Envoy/Checks", "tsan"), Some(25.0));
        assert_eq!(weeks[1].job_rate("Envoy/Checks", "asan"), Some(0.0));
        assert_eq!(weeks[4].start, "2026-01-29");
        assert_eq!(weeks[4].month(), "2026-01");
        assert_eq!(weeks[4].tally.rate(), None);
        assert_eq!(weeks[4].job_rate("Envoy/Checks", "tsan"), None);
    }

    #[test]
    fn weeks_of_all_branches_add_them_up() {
        let january = january();
        let report_of = |month: &str| (month == "2026-01").then_some(&january);
        let weeks = weeks(2026, "2026-01-10", report_of, None);
        assert_eq!(weeks[0].tally, Tally { with_ci: 5, not_green: 2 });
        assert_eq!(weeks[0].workflows["Envoy/Checks"], Runs { runs: 5, bad: 2 });
        assert_eq!(weeks[0].failed("Envoy/Checks", "tsan"), 2);
    }

    #[test]
    fn trends_are_most_failed_first() {
        let january = january();
        let report_of = |month: &str| (month == "2026-01").then_some(&january);
        let trends = Trends::of(&weeks(2026, "2026-01-31", report_of, Some("main")), 20);
        assert_eq!(trends.workflows, vec![("Envoy/Checks".to_string(), Runs { runs: 8, bad: 3 })]);
        assert_eq!(
            trends.jobs,
            vec![("Envoy/Checks".to_string(), "tsan".to_string(), 2), ("Envoy/Checks".to_string(), "asan".to_string(), 1)]
        );
        assert_eq!(trends.runs("Envoy/Checks").runs, 8);
        assert_eq!(trends.runs("Envoy/Verify").runs, 0);
        // As often, the one which failed more of its fewer runs first.
        let week = Week {
            workflows: [("A".to_string(), Runs { runs: 10, bad: 1 }), ("B".to_string(), Runs { runs: 2, bad: 1 })]
                .into_iter()
                .collect(),
            jobs: [(("A".to_string(), "x".to_string()), 1), (("B".to_string(), "y".to_string()), 1)].into_iter().collect(),
            ..Default::default()
        };
        let trends = Trends::of(&[week], 20);
        assert_eq!(trends.workflows[0].0, "B");
        assert_eq!(trends.jobs[0].1, "y");
        assert_eq!(job_rate(5, 2), Some(100.0));
    }
}
