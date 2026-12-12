//! How on-call is going, worked out from what was read: the task lists, the reports and the
//! test results. The site reads those from the bucket as they change, and the `oncall` command
//! reads them from files, so both say the same.

use crate::{Had, Known, List, Repeat, Source, Status, Tasks, known};
use crusti::model::{self, Kind, Report};
use crusti_junit::{TestMonth, TestRun};
use std::sync::Arc;

/// The default branch.
pub const BRANCH: &str = "main";
/// How many hours back the list of what failed on it goes.
pub const FAILING_HOURS: u32 = 24;

/// The reports of some months. A month with no report has `None`. `problems` are the months
/// whose report could not be fetched or read.
pub struct Reports {
    pub months: Vec<(String, Option<Arc<Report>>)>,
    pub problems: Vec<String>,
}

/// The test results of some months.
#[derive(Default)]
pub struct Tested {
    pub months: Vec<Arc<TestMonth>>,
    /// Whether some could not be fetched or read.
    pub problems: bool,
    /// Whether some are not there, of months that have a report.
    pub missing: bool,
}

impl Tested {
    pub fn runs(&self) -> impl Iterator<Item = &TestRun> {
        self.months.iter().flat_map(|month| &month.runs)
    }
}

/// Where the status is read from. A `None` means it is still being fetched.
pub trait Inputs {
    fn reports(&self, months: &[String]) -> Option<Reports>;
    fn tested(&self, months: &[String]) -> Option<Tested>;
    /// Whether what is had of a month is from before it last changed.
    fn old(&self, kind: Kind, month: &str) -> bool;
    /// Whether there is a report of a month.
    fn has_report(&self, month: &str) -> bool;
    /// Whether there are test results at all.
    fn with_tests(&self) -> bool;
}

/// What is failing on the default branch, as a list, how much of what it is from is known, and
/// what to say of the reports or test results that could not be read.
#[derive(Clone, PartialEq)]
pub struct Failed {
    pub list: List,
    pub known: Known,
    pub said: Vec<&'static str>,
}

/// The jobs that failed twice in a row on the default branch, as of a day (`YYYY-MM-DD`).
pub fn repeats(day: &str, read: &impl Inputs) -> Option<Vec<Repeat>> {
    let reports = read.reports(&model::failing_months(day))?;
    let found: Vec<&Report> = reports.months.iter().filter_map(|(_, report)| report.as_deref()).collect();
    let history = model::history_of(&found, BRANCH);
    // The reports alone say whether anything failed twice in a row. When runs were made only
    // tells those apart, so the test results are not needed if nothing did.
    if crate::repeated(&history, BRANCH, &[], &[]).is_empty() {
        return Some(Vec::new());
    }
    // Without test results nothing dates the runs, so use the reports alone.
    if !read.with_tests() {
        return Some(crate::repeated(&history, BRANCH, &crate::gaps(&found), &[]));
    }
    let tested = read.tested(&crate::ran_months(&format!("{day}T23:59:59Z")))?;
    let runs: Vec<&TestRun> = tested.runs().collect();
    Some(crate::repeated(&history, BRANCH, &crate::gaps(&found), &runs))
}

/// What is failing, as of `now`: the commits of the default branch that were not green lately,
/// and those of what is still failing, whenever they were. `repeats` is what `repeats` found.
/// `heard` is when whatever makes the reports was last heard from (`known::heard`): the
/// reports are not out of date while it is still running (`of_reports_at`).
pub fn failed(now: &str, heard: Option<&str>, repeats: Vec<Repeat>, read: &impl Inputs) -> Option<Failed> {
    let months = model::failing_months(now);
    let reports = read.reports(&months)?;
    let found: Vec<&Report> = reports.months.iter().filter_map(|(_, report)| report.as_deref()).collect();
    let fetched: Vec<(&str, Option<&Report>)> = reports.months.iter().map(|(month, report)| (month.as_str(), report.as_deref())).collect();
    let of_reports =
        crate::of_failing_reports(&fetched, &reports.problems, heard, now, FAILING_HOURS, |month| read.old(model::MONTHS, month), |month| read.has_report(month));
    // The test results of the months of the last hours say what failed, and those of the last
    // days say when the latest runs were. They are only read if something failed.
    let history = model::history_of(&found, BRANCH);
    let (lately, recent) = (model::months_back(now, FAILING_HOURS), crate::ran_months(now));
    // Without test results the list comes from the reports alone and names no failed tests.
    let with_tests = read.with_tests();
    let any = with_tests && !crate::failing_commits(&history, now, heard, FAILING_HOURS, &repeats).is_empty();
    let (tested, ran) = if any { (Some(read.tested(&lately)?), Some(read.tested(&recent)?)) } else { (None, None) };
    let runs: Vec<&TestRun> = ran.iter().flat_map(|ran| ran.runs()).collect();
    let repeated = repeats.iter().any(|repeat| repeat.latest);
    // Whether each is still failing, by when the latest runs were made. Without test results
    // there are no run times, so nothing is aged out.
    let repeats = if with_tests { crate::as_of(repeats, now, &runs) } else { repeats };
    let commits = crate::failing_commits(&history, now, heard, FAILING_HOURS, &repeats);
    let had = |problems: bool, missing: bool| match (problems, missing) {
        (true, _) => Had::Failed,
        (false, true) => Had::Missing,
        (false, false) => Had::Loaded,
    };
    let old = |month: &str| read.old(crusti_junit::TESTS, month);
    let of = |tested: &Tested, months: &[String]| had(tested.problems || months.iter().any(|month| old(month)), tested.missing);
    let of_tests = match (&tested, &ran) {
        (Some(tested), Some(ran)) => crate::of_failing_tests(of(tested, &lately), of(ran, &recent), repeated),
        _ => Known::Complete,
    };
    let (all, said) = crate::of_failing(of_reports, of_tests, repeated || !commits.is_empty());
    // The test results of the other months of the commits listed, each on its own, so that
    // the commits of a month whose results could not be read can be marked.
    let before: Vec<(String, Option<Tested>)> = crate::test_months(&commits, now, &lately)
        .into_iter()
        .filter(|_| with_tests)
        .map(|month| {
            let tested = read.tested(std::slice::from_ref(&month));
            (month, tested)
        })
        .collect();
    let had: Vec<(String, Option<bool>)> =
        before.iter().map(|(month, tested)| (month.clone(), tested.as_ref().map(|tested| !tested.problems && !tested.missing && !old(month)))).collect();
    let untested = crate::untested(&commits, now, &had)?;
    let earlier = before.iter().filter(|(month, _)| !recent.contains(month)).filter_map(|(_, tested)| tested.as_ref());
    let runs: Vec<&TestRun> = runs.into_iter().chain(earlier.flat_map(|tested| tested.runs())).collect();
    let mut list = List::failing(&commits, BRANCH, FAILING_HOURS, now, heard, with_tests.then_some(&runs), all, &repeats);
    list.untested(&untested);
    Some(Failed { list, known: all, said })
}

/// The lists of what is waiting, how much of them is known, and the task lists they are from,
/// if those were read.
pub struct Waiting {
    pub tasks: Option<Arc<Tasks>>,
    pub of_tasks: Known,
    pub lists: Vec<List>,
}

/// The lists of what is waiting, as of `now`. `tasks` is the task lists, if they were read,
/// and `fetched` says why not if they were not. `old` is whether they are from before they
/// last changed. Nothing while they are still being fetched.
pub fn waiting(now: &str, tasks: Option<Arc<Tasks>>, fetched: Had, old: bool) -> Option<Waiting> {
    let had = match tasks.as_ref().map(|tasks| tasks.had()) {
        Some(Had::Loaded) if old => Had::Partial,
        Some(had) => had,
        None => fetched,
    };
    let of_tasks = known(Source::Tasks, had, true);
    if of_tasks == Known::Waiting {
        return None;
    }
    // Only task lists that are known, at least in part. None of the rest is shown as clear.
    let tasks = tasks.filter(|_| matches!(of_tasks, Known::Complete | Known::Partial(_)));
    // Every list is there even when its contents are not known, so that can be said of each.
    let lists = match (&tasks, of_tasks.said()) {
        // An empty list is not clear if the task lists are old.
        (Some(tasks), _) => crate::as_known(tasks.lists(now), tasks.known_at(now, of_tasks)),
        (None, said) => Tasks::unknown(now, said.unwrap_or_default()),
    };
    Some(Waiting { tasks, of_tasks, lists })
}

/// How on-call is going overall, as the header badge says. `failed` is what is failing, once
/// that is known.
pub fn overall(waiting: Waiting, failed: Option<Failed>) -> Status {
    let mut lists = waiting.lists;
    let known = match failed {
        Some(failed) => {
            lists.push(failed.list);
            failed.known
        }
        None => Known::Waiting,
    };
    crate::oncall_status(&lists, known)
}
