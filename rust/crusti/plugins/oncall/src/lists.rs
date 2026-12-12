//! What whoever is on-call has to do, as the page shows it: a list of each, one at a time, of
//! what is in `oncall/tasks.json`, and of the commits of the default branch which were not
//! green lately, from the reports.

use super::{Ci, Decision, Deploy, Issue, Known, Pull, Tasks, Viewed, is_branch, viewed_key};
use crusti_sdk::model::{Commit, Report, age_since, day_number, failure_of, is_failed, job_label, job_labels, seconds_of};
use crusti_junit::{TestFailure, TestRun, failed_count, runs_of_commit};
use std::collections::{BTreeMap, BTreeSet};

/// How many of the tests which failed of a commit are named.
pub const NAMED_TESTS: usize = 5;

/// How long something may wait before it is overdue, in hours.
pub const OVERDUE_HOURS: i64 = 24;

/// How long a pull request may have been stalled, since it was last updated, before it is
/// overdue, in hours: as it is stalled already, it is to be seen to, but not at once.
pub const STALLED_OVERDUE_HOURS: i64 = 4 * 24;

/// How long a run may wait for approval before it is overdue, in hours. Whoever is on-call has
/// to check its code first, and that can take some days.
pub const APPROVAL_OVERDUE_HOURS: i64 = 4 * 24;

/// How many of the listed commits of the default branch may have a failed workflow before the
/// list is red. Above this the list is red even if nothing failed in the latest runs and every
/// failure was run again to a pass, because that much flakiness needs looking at.
pub const FAILED_COMMITS: usize = 3;

/// What the list of what is failing on the default branch is called in the URL.
pub const FAILING: &str = "failing";

/// What the list of what is failing says, as its chip is: red if a job failed in the latest two
/// runs of its workflow, or more than `FAILED_COMMITS` commits failed, and else orange.
pub const FAILING_LATEST: &str = "Failing on the latest runs";
pub const FAILED_OFTEN: &str = "Failed on more than 3 commits";
// What `FAILED_OFTEN` says has to be `FAILED_COMMITS`.
const _: () = assert!(FAILED_COMMITS == 3);
pub const FAILED_EARLIER: &str = "Failed, but not on the latest runs";
pub const CANCELLED_UNPASSED: &str = "Cancelled, and not run again to a pass";
pub const UNSTARTED: &str = "Didn't start, and not run again";

/// What is said of each job which failed, as it is marked: red if it failed in two runs of its
/// workflow in a row, whenever that was, or tests failed in it, even once; and else orange, as
/// it failed once, otherwise than of its tests; and of a workflow which was only cancelled.
pub const REPEATED: &str = "Failed on consecutive runs";
pub const TESTS_FAILED: &str = "Tests failed";
pub const ONCE: &str = "Failed once, with no failed tests";
/// As `ONCE`, when there are no test results to check, so nothing is claimed about tests.
pub const ONCE_UNTESTED: &str = "Failed once";
pub const CANCELLED: &str = "Cancelled";
pub const DID_NOT_START: &str = "Didn't start";

/// What is said of a commit whose test results could not be had.
pub const UNTESTED: &str = "Its test results couldn't be fetched, so failed tests may not be named.";

/// How a list is going, which its chip is shaded by, from the best to the worst.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    /// There is nothing in it.
    Clear,
    /// There is, but it can wait.
    Soon,
    /// There is, and it cannot.
    Overdue,
}

impl Status {
    /// The shade of it, as the site has those of rates.
    pub fn class(self) -> &'static str {
        match self {
            Status::Clear => "rate-100",
            Status::Soon => "rate-80",
            Status::Overdue => "rate-0",
        }
    }

    /// The class of text which says it, by its colour: green, amber or red.
    pub fn text_class(self) -> &'static str {
        match self {
            Status::Clear => "clear",
            Status::Soon => "soon",
            Status::Overdue => "overdue",
        }
    }

    /// What it says of how on-call is going, to those who do not see its colour.
    pub fn oncall_said(self) -> &'static str {
        match self {
            Status::Clear => "nothing is overdue",
            Status::Soon => "something is due soon",
            Status::Overdue => "something is overdue",
        }
    }
}

/// Whether `now` (`YYYY-MM-DD…`, UTC) is on a Saturday or a Sunday.
pub fn weekend(now: &str) -> bool {
    // 1970-01-01 was a Thursday, so a day number of 2 or 3 after a multiple of 7 is a
    // Saturday or a Sunday.
    now.get(..10).and_then(day_number).is_some_and(|day| matches!(day.rem_euclid(7), 2 | 3))
}

/// How on-call is going, as of `now`, as the header says: the worst of the lists of what is
/// waiting. What is failing on the default branch counts only if that list is red. A few
/// failures that happened once may be flaky, and are not what to do first. At a weekend (UTC)
/// what is waiting can wait, so a list that is red because something waited too long makes
/// on-call amber at most. A list that is red because what is in it is not known (the lists
/// could not be had, are out of date, or GitHub did not return all of one) still makes it
/// red, as does failing on the default branch. Each list keeps its own colour.
pub fn overall(lists: &[List], now: &str) -> Status {
    let counted = |list: &&List| list.key != FAILING || list.status == Status::Overdue;
    let weekend = weekend(now);
    let status = |list: &List| if weekend && list.waited_too_long() { list.status.min(Status::Soon) } else { list.status };
    lists.iter().filter(counted).map(status).max().unwrap_or(Status::Clear)
}

/// How on-call is going, as the header says, as `overall` has it, of what is failing only if all
/// it is of is known, `failing`: if it is not, it is not known to be failing, so it is no part of
/// it, and it is as the rest are. What is waiting is as its lists say, whether they were had or
/// not, as the page says the same.
pub fn oncall_status(lists: &[List], failing: Known, now: &str) -> Status {
    let known = |list: &&List| list.key != FAILING || failing.may_be_clear();
    overall(&lists.iter().filter(known).cloned().collect::<Vec<_>>(), now)
}

/// A title, or what it is if it has none, as one made plain may be left with nothing, so that
/// its link still says something.
fn titled(title: &str, otherwise: String) -> String {
    if title.trim().is_empty() { otherwise } else { title.to_string() }
}

/// Something said of one of them, linked to where it is, if that is known: of a commit which
/// was not green, a workflow which was not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    pub text: String,
    pub href: Option<String>,
    /// What is said after it, if anything is.
    pub aside: Option<String>,
    /// If it is something to do, rather than to look at, what following it does, as it is
    /// shown as a button.
    pub action: Option<&'static str>,
    /// What its link is to, as it is said over it, if that is not only what it says.
    pub title: Option<String>,
    /// Of a job, the tests which failed in it, of its run, of which only so many are named, and
    /// how many more there are.
    pub tests: Vec<FailedShown>,
    pub more: usize,
    /// Of a job which failed, how, as it is marked, and as it is said.
    pub failed: Option<(Status, &'static str)>,
}

/// A test which failed, as it is shown under the job it failed in: as the test results have it,
/// and what is said after it, if anything is, such as what other commits it failed on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FailedShown {
    pub failure: TestFailure,
    pub aside: Option<String>,
}

impl Note {
    fn linked(text: String, href: Option<String>) -> Note {
        Note { text, href, ..Note::default() }
    }

    /// How many of the tests under it failed, as it is said, if any did.
    pub fn failed(&self) -> Option<String> {
        match self.tests.len() + self.more {
            0 => None,
            n => Some(failed_count(n)),
        }
    }

    /// That more of the tests under it failed than are named, as it is said, if they did.
    pub fn more(&self) -> Option<String> {
        match (self.more, self.tests.is_empty()) {
            (0, _) => None,
            (more, false) => Some(format!("and {more} more")),
            (_, true) => Some("Not listed by name".into()),
        }
    }
}

/// How a review is going, as it is said, and how it is shaded: `approved`, `changes` or `needed`.
#[derive(Clone, Debug, PartialEq)]
pub struct ReviewSaid {
    pub text: String,
    pub class: &'static str,
}

impl ReviewSaid {
    fn of(pull: &Pull) -> Option<ReviewSaid> {
        let by = |logins: &[String]| if logins.is_empty() { String::new() } else { format!(" (by {})", logins.join(", ")) };
        let (text, class) = match pull.review? {
            Decision::Approved => (format!("Approved{}", by(&pull.approved_by)), "approved"),
            Decision::ChangesRequested => (format!("Changes requested{}", by(&pull.changes_by)), "changes"),
            Decision::ReviewRequired => ("Needs review".to_string(), "needed"),
        };
        Some(ReviewSaid { text, class })
    }
}

/// How the CI of a pull request is going, as it is said, and how it is shaded, which is its class:
/// red if it cannot be merged as it is, as it conflicts or is failing, amber while it is waiting,
/// or was not run, as it is to be run again, muted while it is running, and green once it passes.
#[derive(Clone, Debug, PartialEq)]
pub struct CiSaid {
    pub text: &'static str,
    pub class: &'static str,
    /// What it means, and what is to be done of it, if anything, as its tooltip says.
    pub why: &'static str,
}

impl CiSaid {
    fn of(pull: &Pull) -> Option<CiSaid> {
        let (text, class, why) = match pull.ci? {
            Ci::Conflicting => ("Conflicting", "conflicting", "Conflicts with its base branch, so needs a rebase or merge"),
            Ci::Failing => ("Failing", "failing", "A check on its latest commit failed"),
            Ci::Waiting => ("Waiting", "waiting", "CI is waiting on someone, e.g. to approve it, or on a status still to be given"),
            Ci::NotRun => (
                "Not run",
                "not-run",
                "A required check never ran: CI wasn't requested, or failed to start. Ask for its base branch to be merged in, to kick CI",
            ),
            Ci::Running => ("Running", "running", "Checks are still running"),
            Ci::Passing => ("Passing", "passing", "All checks passed"),
        };
        Some(CiSaid { text, class, why })
    }
}

/// How long something has waited, as its age is shaded, in the shades of the chips, so that the
/// two say the same: as a list which can wait, until it is overdue, and as one which cannot,
/// after, and more so, in steps of two days, so that each is told from the next. The step is
/// that of `td.step-<step>`.
#[derive(Clone, Debug, PartialEq)]
pub struct Waited {
    pub overdue: bool,
    pub step: usize,
    pub why: String,
}

impl Waited {
    /// How many hours after it is overdue each step after the first is up to, the last going on.
    const STEPS: [i64; 2] = [2 * 24, 4 * 24];

    /// As of `now`, of what may wait `overdue_hours`.
    pub fn of(since: &str, now: &str, overdue_hours: i64) -> Option<Waited> {
        let seconds = seconds_of(now)? - seconds_of(since)?;
        let ends: Vec<i64> = std::iter::once(overdue_hours).chain(Waited::STEPS.iter().map(|hours| overdue_hours + hours)).collect();
        let step = ends.iter().position(|hours| seconds < hours * 3_600).unwrap_or(ends.len());
        let days = |hours: i64| hours / 24;
        let why = match step {
            0 if overdue_hours == 24 => "Waiting less than a day".to_string(),
            0 => format!("Waiting less than {} days", days(overdue_hours)),
            step if step < ends.len() => format!("Waiting {}–{} days", days(ends[step - 1]), days(ends[step])),
            _ => format!("Waiting {} days or more", days(ends[ends.len() - 1])),
        };
        Some(Waited { overdue: seconds >= overdue_hours * 3_600, step, why })
    }
}

/// What is to be looked at before what is to be done of something.
#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    /// Its changes, as of a commit, as it is kept once they have been.
    At(String),
    /// Its changes, as of a commit which is not known.
    Unknown,
}

/// One of what there is to do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    /// Where it is on GitHub, if that is known.
    pub href: Option<String>,
    /// The commit it is, which is shown as commits are elsewhere, linked to it, before its
    /// title, which is then not linked.
    pub sha: Option<String>,
    /// Whether it is an issue, rather than a pull request, as its link is marked.
    pub issue: bool,
    /// The number of the pull request or issue it is, if it is one.
    pub number: Option<u64>,
    /// Of a commit which failed, how, as the worst of its jobs, and as it is said.
    pub failed: Option<(Status, &'static str)>,
    /// Where its changes are, if they are linked to apart from it, as a pull request's are, whose
    /// CI is to be approved.
    pub changes: Option<String>,
    /// If what is to be done of it waits on its code being looked at, as approving its CI does:
    /// what it is kept as having been looked at as, its changes being linked to as of the commit
    /// to approve, and following that link looking; or, if what that commit is, or what it is to
    /// be merged into, is not known, so its changes cannot be shown as of it, nothing, and what
    /// is to be done is not to be done from here.
    pub look_first: Option<Look>,
    pub title: String,
    pub author: String,
    pub assignees: Vec<String>,
    /// Of a pull request, how many comments there are, and how its review, and its CI, are going,
    /// if that is known.
    pub comments: Option<u32>,
    pub review: Option<ReviewSaid>,
    pub ci: Option<CiSaid>,
    pub notes: Vec<Note>,
    /// When it has been waiting since, or when it was.
    pub since: String,
    /// How long it may wait before it is overdue, in hours, if not `OVERDUE_HOURS`.
    pub overdue_hours: Option<i64>,
}

impl Item {
    /// What it is known by in its list, which stays the same as it changes: the commit it is,
    /// or else the number of the pull request or issue it is, or else its title.
    pub fn key(&self) -> String {
        match (&self.sha, self.number) {
            (Some(sha), _) => sha.clone(),
            (None, Some(number)) => format!("#{number}"),
            (None, None) => self.title.clone(),
        }
    }

    /// How long ago it was since, as of `now`.
    pub fn age(&self, now: &str) -> String {
        age_since(&self.since, now)
    }

    /// How long it has waited, as of `now`, as its age is shaded.
    /// What failed is not waiting, as what is to be done is, so how long ago it was is not.
    pub fn waited(&self, now: &str) -> Option<Waited> {
        self.failed.is_none().then(|| Waited::of(&self.since, now, self.overdue_hours.unwrap_or(OVERDUE_HOURS))).flatten()
    }

    /// How long ago it was, as it is said, whatever it is, and, if it is waiting, how long it
    /// has waited, as that is shaded; so its age is always said, shaded or not.
    pub fn aged(&self, now: &str) -> (String, Option<Waited>) {
        (self.age(now), self.waited(now))
    }

    /// Whether what is to be done of it waits, and on what, as it is said: on its code being
    /// looked at, as it has not been, or, if it cannot be, on it being done elsewhere.
    pub fn locked(&self, viewed: &Viewed) -> Option<&'static str> {
        match self.look_first.as_ref()? {
            Look::At(key) if viewed.has(key) => None,
            Look::At(_) => Some("Look at the code first: open its (changes)"),
            Look::Unknown => Some("The commit this run is for isn't known, so its code can't be shown here: approve it from the pull request on GitHub"),
        }
    }
}

/// A list of what there is to do.
#[derive(Clone, Debug, PartialEq)]
pub struct List {
    /// What it is called in the URL.
    pub key: &'static str,
    /// What it is called, in short, to choose it, and in full.
    pub short: String,
    pub name: String,
    /// What they are, and what to take care over, if anything, as it is said after.
    pub about: String,
    pub heed: Option<&'static str>,
    /// What each is, as its column is headed, and what is said of each, as its column is.
    pub each: &'static str,
    pub notes: &'static str,
    /// What how long ago each was is of, as it is said.
    pub since: &'static str,
    pub items: Vec<Item>,
    pub status: Status,
    /// Why it is as it is, as it is said.
    pub why: &'static str,
    /// That what is in it is not known, as what it is of could not be had: it is not counted,
    /// and why is said in place of it.
    pub unknown: bool,
    /// That it may be missing some of what is waiting: the task lists are out of date, or
    /// GitHub did not return all of this one. Its colour stands for more than how long its
    /// items waited, so it is not made amber at a weekend.
    pub unsure: bool,
}

/// Which of the columns of a list any of it has anything in, which are those that are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Columns {
    pub author: bool,
    pub assignees: bool,
    pub comments: bool,
    pub review: bool,
    pub ci: bool,
    pub notes: bool,
}

impl List {
    /// How many are in it, as its chip says, or that that is not known.
    pub fn count(&self) -> String {
        if self.unknown { "?".into() } else { self.items.len().to_string() }
    }

    /// What is said if there is nothing in it: that there is nothing to do only if that is so,
    /// and else why it may not be.
    pub fn empty(&self) -> &'static str {
        if self.status == Status::Clear { "Nothing to do." } else { self.why }
    }

    /// What is to be looked at before what is to be done of it, as it is kept.
    pub fn to_look_at(&self) -> Vec<String> {
        let key = |item: &Item| match &item.look_first {
            Some(Look::At(key)) => Some(key.clone()),
            _ => None,
        };
        self.items.iter().filter_map(key).collect()
    }

    pub fn columns(&self) -> Columns {
        let any = |has: fn(&Item) -> bool| self.items.iter().any(has);
        Columns {
            author: any(|i| !i.author.is_empty()),
            assignees: any(|i| !i.assignees.is_empty()),
            comments: any(|i| i.comments.is_some()),
            review: any(|i| i.review.is_some()),
            ci: any(|i| i.ci.is_some()),
            notes: any(|i| !i.notes.is_empty()),
        }
    }

    /// Notes, of each commit listed whose test results could not all be had, `shas`, as `untested`
    /// finds them, that the tests which failed of it may not be named.
    pub fn untested(&mut self, shas: &[String]) {
        for item in self.items.iter_mut().filter(|item| item.sha.as_ref().is_some_and(|sha| shas.contains(sha))) {
            item.notes.push(Note { aside: Some(UNTESTED.into()), ..Note::default() });
        }
    }

    /// The commits of a branch which were not green, as `failing_commits` finds them, of the
    /// last `hours`, and those of what is failing: each job which failed in them marked red if
    /// tests failed in it, or it failed in two runs of its workflow in a row, whenever that was,
    /// as `repeated` finds them, and orange if it failed once, otherwise than of its tests:
    /// `runs` are the test results there are, or `None` if there are none to be had, in
    /// which case a job which failed once is not said to have had no failed tests. The list is
    /// red if a job failed in the latest two runs of its workflow, whatever else is in it, or
    /// if more than `FAILED_COMMITS` of its commits had a failed workflow, and else
    /// orange if anything failed, or was cancelled and not run again on its commit to a pass, as
    /// it has not passed either, or, as of `now`, is still queued so long after it was queued that
    /// it did not start. What is
    /// `known` is as the reports, and test results, were had: if not all of them were, what
    /// failed may be more, or other, than they have, so the list is not red, nor clear, and why
    /// is said.
    ///
    /// `heard` is when whatever makes the reports was last heard from (`known::heard`). A run
    /// that is still queued in an old report was still queued then (`known::true_at`).
    #[allow(clippy::too_many_arguments)]
    pub fn failing(commits: &[(&Report, &Commit)], branch: &str, hours: u32, now: &str, heard: Option<&str>, runs: Option<&[&TestRun]>, known: Known, repeats: &[Repeat]) -> List {
        // The tests which failed of each commit, and how many of the commits each failed of.
        let failed: Vec<Vec<FailedTest>> = commits.iter().map(|(_, commit)| failed_tests(runs, branch, commit)).collect();
        let mut of_commits: BTreeMap<&str, usize> = BTreeMap::new();
        for tests in &failed {
            let targets: BTreeSet<&str> = tests.iter().map(|test| test.target.as_str()).collect();
            for target in targets {
                *of_commits.entry(target).or_default() += 1;
            }
        }
        let unsure = known.said().filter(|_| !known.may_be_clear());
        let failed_workflow = |(_, commit): &&(&Report, &Commit)| commit.not_green_workflows().iter().any(|(_, worst, _)| *worst == "failure");
        let failed_commits = commits.iter().filter(failed_workflow).count();
        let (status, why) = match unsure {
            Some(said) => (Status::Soon, said),
            None if known.may_be_clear() && repeats.iter().any(|repeat| repeat.latest) => (Status::Overdue, FAILING_LATEST),
            None if known.may_be_clear() && failed_commits > FAILED_COMMITS => (Status::Overdue, FAILED_OFTEN),
            None if failed_commits > 0 => (Status::Soon, FAILED_EARLIER),
            None if commits.iter().any(|(_, commit)| commit.not_green_workflows().iter().any(|(_, worst, passed)| *worst == "cancelled" && !passed)) => {
                (Status::Soon, CANCELLED_UNPASSED)
            }
            None if commits.iter().any(|(report, commit)| !stuck(report, commit, now, heard).is_empty()) => (Status::Soon, UNSTARTED),
            None => (Status::Clear, "Nothing failing"),
        };
        // How a job, or a workflow whose jobs are not known, `job`, failed in a run of it, `run`,
        // if that is known, on a commit.
        let once = if runs.is_some() { ONCE } else { ONCE_UNTESTED };
        let how = |workflow: &str, job: Option<&str>, run: Option<&str>, sha: &str| {
            let of_run = |(of, id): &(String, Option<String>)| of == sha && (run.is_none() || id.is_none() || id.as_deref() == run);
            let of_job = |repeat: &Repeat| job.is_none_or(|job| repeat.job.is_empty() || job_label(&repeat.job) == job);
            let repeated = |repeat: &Repeat| repeat.workflow == workflow && of_job(repeat) && repeat.runs.iter().any(of_run);
            if repeats.iter().any(repeated) { (Status::Overdue, REPEATED) } else { (Status::Soon, once) }
        };
        let item = |((report, commit), failed): (&(&Report, &Commit), &Vec<FailedTest>)| {
            let links = report.links();
            let failures = report.branches.get(branch).map(|b| b.failures.as_slice()).unwrap_or_default();
            // Each workflow which was not green, under a heading of each of its jobs which
            // failed, or of itself if they are not known, linked to the run it is of; and under
            // each, the tests which failed in that job, of that run, and no other, linked to their
            // pages, with whether each failed of other commits too, as it may be flaky. Then the
            // tests of any other run, or job, each under a heading of its own, linked to its run.
            let mut notes: Vec<Note> = Vec::new();
            let mut placed: Vec<&FailedTest> = Vec::new();
            // And each still queued so long that it did not start, as it is to be run again.
            let stuck = stuck(report, commit, now, heard).into_iter().map(|workflow| (workflow, "stuck", false));
            for (workflow, worst, passed) in commit.not_green_workflows().into_iter().chain(stuck) {
                let aside = match (worst, passed) {
                    ("cancelled", true) => Some("cancelled, then passed"),
                    ("cancelled", false) => Some("cancelled"),
                    ("stuck", _) => Some("still queued"),
                    (_, true) => Some("then passed"),
                    _ => None,
                };
                // The jobs which failed are of the run which failed, as the report has it, which
                // is the run they are linked to; else the run which was not green, as older
                // reports do not have the jobs.
                let failure = failure_of(failures, &commit.sha, workflow);
                let jobs = failure.map(job_labels).unwrap_or_default();
                let run_id = match failure {
                    Some(failure) if !jobs.is_empty() => Some(failure.run_id.clone()),
                    _ if worst == "stuck" => commit.latest(workflow).and_then(|latest| latest.run_id),
                    _ => commit.worst_run(workflow).or_else(|| failure.map(|f| f.run_id.clone())),
                };
                let href = run_id.as_deref().and_then(|id| links.run(id));
                let of_run = |test: &&FailedTest| test.workflow == workflow && run_id.as_deref() == Some(test.run.as_str());
                let labels: Vec<Option<&String>> = if jobs.is_empty() { vec![None] } else { jobs.iter().map(Some).collect() };
                for (n, label) in labels.into_iter().enumerate() {
                    let text = label.map_or_else(|| workflow.to_string(), |label| format!("{workflow}: {label}"));
                    let under: Vec<&FailedTest> = failed.iter().filter(of_run).filter(|test| label.is_none_or(|label| &test.job == label)).collect();
                    let (tests, more) = named(&under, &of_commits, label.is_some());
                    let failed = match worst {
                        "cancelled" => (Status::Soon, CANCELLED),
                        "stuck" => (Status::Soon, DID_NOT_START),
                        _ => how(workflow, label.map(String::as_str), run_id.as_deref(), &commit.sha),
                    };
                    let aside = aside.filter(|_| n == 0).map(String::from);
                    notes.push(Note { text, href: href.clone(), aside, tests, more, failed: Some(failed), ..Note::default() });
                    placed.extend(under);
                }
            }
            let mut others: Vec<&FailedTest> = failed.iter().filter(|test| !placed.contains(test)).collect();
            others.sort_by(|a, b| (&a.workflow, &a.job, run_order(&a.run), &a.target).cmp(&(&b.workflow, &b.job, run_order(&b.run), &b.target)));
            for group in others.chunk_by(|a, b| (&a.workflow, &a.job, &a.run) == (&b.workflow, &b.job, &b.run)) {
                let test = group[0];
                let text = if test.job.is_empty() { test.workflow.clone() } else { format!("{}: {}", test.workflow, test.job) };
                let (tests, more) = named(group, &of_commits, !test.job.is_empty());
                let failed = how(&test.workflow, Some(test.job.as_str()).filter(|job| !job.is_empty()), Some(&test.run), &commit.sha);
                notes.push(Note { tests, more, failed: Some(failed), ..Note::linked(text, links.run(&test.run)) });
            }
            // As many as failed of each run, as its summary has it, as only so many are listed:
            // those not, under its heading, if it has one, and else under one of their own.
            for run in runs_of_commit(runs.unwrap_or_default().iter().copied(), branch, &commit.sha) {
                // Of each job, as the summary counts them.
                let listed = run.failed.iter().map(|failure| (failure.job.as_str(), failure.target.as_str())).collect::<BTreeSet<_>>().len();
                let Some(unlisted) = run.tests.as_ref().map(|tests| (tests.failed as usize).saturating_sub(listed)).filter(|n| *n > 0) else { continue };
                let href = links.run(&run.run_id);
                let mut of_run = notes.iter_mut().filter(|note| note.href.is_some() && note.href == href);
                match (of_run.next(), of_run.next()) {
                    (Some(heading), None) => heading.more += unlisted,
                    _ => notes.push(Note { more: unlisted, ..Note::linked(format!("{}: other jobs", run.workflow), href) }),
                }
            }
            // Red, too, of any job tests failed in, as it is said under it, unless it is red
            // already, as what failed twice is said first.
            for note in notes.iter_mut().filter(|note| note.failed().is_some()) {
                if note.failed.is_none_or(|(status, _)| status != Status::Overdue) {
                    note.failed = Some((Status::Overdue, TESTS_FAILED));
                }
            }
            // As the worst of its jobs, or, if none are said to have failed, as a workflow which
            // failed otherwise than the report counts, of any of its runs, is.
            let worst = notes.iter().rev().filter_map(|note| note.failed).max_by_key(|(status, _)| *status);
            let otherwise = || {
                let of = |repeat: &&Repeat| repeat.runs.iter().any(|(sha, _)| *sha == commit.sha);
                repeats.iter().find(of).map_or((Status::Soon, once), |repeat| how(&repeat.workflow, None, None, &commit.sha))
            };
            Item {
                href: Some(links.commit(&commit.sha)),
                sha: Some(commit.sha.clone()),
                failed: Some(worst.unwrap_or_else(otherwise)),
                title: titled(&commit.title, commit.short()),
                notes,
                since: commit.date.clone(),
                ..Item::default()
            }
        };
        List {
            key: FAILING,
            short: format!("Failing on {branch}"),
            name: format!("Failing on {branch}"),
            about: format!("Commits from the last {hours} hours with a failed or cancelled workflow, or one that didn't start, and those of any job failing on the latest runs."),
            heed: None,
            each: "Commit",
            notes: "What failed",
            since: "Since committed",
            items: commits.iter().zip(&failed).map(item).collect(),
            status,
            why,
            unknown: false,
            unsure: false,
        }
    }
}

/// A job which failed in two runs of its workflow on a branch in a row, as far as they are known:
/// of the workflow, and of the job, by its whole name, or none, if which of its jobs failed is
/// not known of both; the commits, and runs, if they are known, of the two, the newer first, and
/// when the newer was made at the earliest, as its commit was or its report's period began; and
/// whether they are the latest two runs of the workflow, as then
/// it is failing still.
#[derive(Clone, Debug, PartialEq)]
pub struct Repeat {
    pub workflow: String,
    pub job: String,
    pub runs: [(String, Option<String>); 2],
    pub at: String,
    pub latest: bool,
}

/// How many days a workflow may not have run for, as of now, and what failed in its latest two
/// runs still be failing: one which has not may have been renamed, or removed, or only run on
/// some changes, so what failed in it is no longer what is failing.
pub const RAN_DAYS: i64 = 7;

/// The months whose test results say when the runs of the last `RAN_DAYS` before `now` were made,
/// as they are kept by the month they were made in, and a day more, so that those of a day are
/// all of them, whenever in it it is.
pub fn ran_months(now: &str) -> Vec<String> {
    crusti_sdk::model::months_back(now, ((RAN_DAYS + 1) * 24) as u32)
}

/// Which jobs failed twice in a row, `repeats`, as of `now` (`YYYY-MM-DDTHH:MM:SSZ`): those of
/// the latest runs of a workflow which has not run for `RAN_DAYS` are not failing still, though
/// they failed twice in a row. When it last ran is when the newer of them was made, as its test
/// results, `runs`, say, as a commit may be run long after it was made, as it is each night, or
/// as a stack is pushed again; or else, if they do not have it, the earliest it may have been.
pub fn as_of(repeats: Vec<Repeat>, now: &str, runs: &[&TestRun]) -> Vec<Repeat> {
    let recent = |at: &str| seconds_of(now).zip(seconds_of(at)).is_some_and(|(now, at)| now - at <= RAN_DAYS * 24 * 3_600);
    let made = |repeat: &Repeat| recent(made_at(runs, repeat.runs[0].1.as_deref(), &repeat.at));
    repeats.into_iter().map(|repeat| Repeat { latest: repeat.latest && made(&repeat), ..repeat }).collect()
}

/// When a run was made, as its test results, `runs`, say, by its `id`, if it is known; or else
/// when its commit was, `date`, as a commit may be run long after it was made, as it is each
/// night, or as a stack is pushed again.
fn made_at<'a>(runs: &[&'a TestRun], id: Option<&str>, date: &'a str) -> &'a str {
    let of = |run: &&&TestRun| id.is_some_and(|id| id == run.run_id) && seconds_of(&run.created_at).is_some();
    runs.iter().find(of).map_or(date, |run| run.created_at.as_str())
}

/// A run of a workflow which passed or failed: as one which was cancelled, or has not finished,
/// says nothing of whether it would have.
struct Ran<'a> {
    commit: &'a Commit,
    /// When the report it is of is of runs since.
    since: &'a str,
    /// Its id, if it is known.
    id: Option<String>,
    /// If it failed: which jobs did, by their whole names, if that is known.
    failed: Option<Option<Vec<String>>>,
}

/// The runs of a workflow on a branch, of its commits, `history`, which passed or failed, the
/// latest first: by their ids, if the report has them, as a commit may be run after a newer one,
/// as a stack is pushed again; and else by their commits, the newest first. A run tried more than
/// once has the same id each time, so which try was last is not known: it passed if any of them
/// did, so that a flake retried is not taken as failing. And, if any have ids, when those which
/// do not were, by their commits, as where they are among the rest is not known.
fn ran<'a>(history: &[(&'a Report, &'a Commit)], branch: &str, workflow: &str) -> (Vec<Ran<'a>>, Vec<&'a str>) {
    let mut ran = Vec::new();
    for (report, commit) in history {
        let Some(outcomes) = commit.checks.get(workflow) else { continue };
        let failures = report.branches.get(branch).map(|b| b.failures.as_slice()).unwrap_or_default();
        let jobs = |failure: Option<&crusti_sdk::model::Failure>| {
            let mut jobs = failure.map(|failure| failure.jobs.clone()).unwrap_or_default();
            jobs.sort();
            jobs.dedup();
            Some(jobs).filter(|jobs| !jobs.is_empty())
        };
        let ids = commit.runs.get(workflow).filter(|ids| ids.len() == outcomes.len() && ids.iter().all(|id| !id.is_empty()));
        match ids {
            Some(ids) => {
                let mut seen = BTreeSet::new();
                for id in ids.iter().filter(|id| seen.insert(id.as_str())) {
                    let tries: Vec<&str> = outcomes.iter().zip(ids).filter(|(_, of)| *of == id).map(|(outcome, _)| outcome.as_str()).collect();
                    let failed = if tries.contains(&"success") {
                        None
                    } else if tries.iter().any(|outcome| is_failed(outcome)) {
                        Some(jobs(failures.iter().find(|f| f.sha == commit.sha && f.workflow == workflow && f.run_id == *id)))
                    } else {
                        continue;
                    };
                    ran.push(Ran { commit, since: &report.since, id: Some(id.clone()), failed });
                }
            }
            None => {
                let Some(last) = outcomes.iter().rev().find(|outcome| *outcome == "success" || is_failed(outcome)) else { continue };
                let failed = (last != "success").then(|| jobs(failure_of(failures, &commit.sha, workflow)));
                ran.push(Ran { commit, since: &report.since, id: None, failed });
            }
        }
    }
    if !ran.iter().any(|run| run.id.is_some()) {
        return (ran, Vec::new());
    }
    let unplaced = ran.iter().filter(|run| run.id.is_none()).map(|run| run.commit.date.as_str()).collect();
    ran.retain(|run| run.id.is_some());
    ran.sort_by(|a, b| run_order(b.id.as_deref().unwrap_or_default()).cmp(&run_order(a.id.as_deref().unwrap_or_default())));
    (ran, unplaced)
}

/// The jobs of a branch which failed in two runs of their workflow in a row, of its commits,
/// `history`, the newest first, as `history_of` has them, with the runs ordered as `ran` orders
/// them: whether or not they are the latest two, and on whichever commits those were. What tests
/// failed in each does not matter: the same job failing twice in a row is enough. If which jobs
/// failed is not known of either run, as the report does not say, the workflow is as one job, so
/// that it failing twice is not hidden. Two runs are not in a row if a run whose place is not
/// known, as its id is not, may be between them, nor the latest if it may be after them.
pub fn repeated<'a>(history: &[(&'a Report, &'a Commit)], branch: &str, gaps: &[&str], runs: &[&'a TestRun]) -> Vec<Repeat> {
    let workflows: BTreeSet<&str> = history.iter().flat_map(|(_, commit)| commit.checks.keys().map(String::as_str)).collect();
    // When a run was made, as far as is known: if its test results do not say, not before the
    // period of its report, as it is of that, whenever its commit was.
    let late = |run: &Ran<'a>| {
        let commit: &'a Commit = run.commit;
        let since: &'a str = run.since;
        made_at(runs, run.id.as_deref(), commit.date.as_str().max(since))
    };
    let mut found = Vec::new();
    for workflow in workflows {
        let (ran, unplaced) = ran(history, branch, workflow);
        let between = |newer: &Ran<'a>, older: &Ran<'a>| {
            let (from, to) = (newer.commit.date.as_str().min(older.commit.date.as_str()), newer.commit.date.as_str().max(older.commit.date.as_str()));
            let (made_from, made_to) = (late(newer).min(late(older)), late(newer).max(late(older)));
            unplaced.iter().any(|date| from <= *date && *date <= to) || gaps.iter().any(|gap| made_from <= *gap && *gap < made_to)
        };
        for (n, pair) in ran.windows(2).enumerate() {
            let [newer, older] = pair else { continue };
            let (Some(these), Some(those)) = (&newer.failed, &older.failed) else { continue };
            if between(newer, older) {
                continue;
            }
            let jobs: Vec<String> = match (these, those) {
                (Some(these), Some(those)) => these.iter().filter(|job| those.contains(job)).cloned().collect(),
                _ => vec![String::new()],
            };
            // Not the latest if it may have been made before the end of a gap, as a run not seen,
            // made in the gap, may be after it.
            let latest = n == 0 && !unplaced.iter().any(|date| *date >= newer.commit.date.as_str()) && !gaps.iter().any(|gap| *gap >= late(newer));
            for job in jobs {
                let runs = [(newer.commit.sha.clone(), newer.id.clone()), (older.commit.sha.clone(), older.id.clone())];
                found.push(Repeat { workflow: workflow.to_string(), job, runs, at: newer.commit.date.as_str().max(newer.since).to_string(), latest });
            }
        }
    }
    found
}

/// When the `reports` which are of periods which are over, as a later one is of after them, were
/// last made, if they are not of all of their periods: what ran after, until
/// the later, is not had, so two runs either side of then are not known to be in a row.
pub fn gaps<'a>(reports: &[&'a Report]) -> Vec<&'a str> {
    let last = reports.iter().map(|report| report.since.as_str()).max().unwrap_or_default();
    let over = |report: &&&Report| !report.complete && !report.until.is_empty() && report.until.as_str() <= last && report.generated < report.until;
    reports.iter().filter(over).map(|report| report.generated.as_str()).collect()
}

/// The months whose test results may be of a commit, as of `now`: as results are kept by the
/// month their runs were made in, which may be after the commit's, its own, and the one after it,
/// if that has come.
fn months_of(commit: &Commit, now: &str) -> Vec<String> {
    crusti_sdk::model::day_of(&commit.date).map(|day| crusti_sdk::model::month_and_next(&day[..7], now)).unwrap_or_default()
}

/// The months whose test results are of the commits `listed`, as of `now`, as `months_of` has
/// them, but those of `lately`, which are had otherwise.
pub fn test_months(listed: &[(&Report, &Commit)], now: &str, lately: &[String]) -> Vec<String> {
    let mut months: Vec<String> = listed.iter().flat_map(|(_, commit)| months_of(commit, now)).filter(|month| !lately.contains(month)).collect();
    months.sort();
    months.dedup();
    months
}

/// Of the commits `listed`, as of `now`, those of which the test results of a month they may be
/// in, as `months_of` has them, could not be had, as each month's were `had`: once all of them
/// are had, or are known not to be; until then, nothing.
pub fn untested(listed: &[(&Report, &Commit)], now: &str, had: &[(String, Option<bool>)]) -> Option<Vec<String>> {
    if had.iter().any(|(_, had)| had.is_none()) {
        return None;
    }
    let unhad: Vec<&String> = had.iter().filter(|(_, had)| *had == Some(false)).map(|(month, _)| month).collect();
    let untested = |(_, commit): &&(&Report, &Commit)| months_of(commit, now).iter().any(|month| unhad.contains(&month));
    Some(listed.iter().filter(untested).map(|(_, commit)| commit.sha.clone()).collect())
}

/// The commits listed as failing on a branch, of its commits, `history`, the newest first, as
/// `history_of` has them: those which were not green, of the `hours` before `now`
/// (`YYYY-MM-DDTHH:MM:SSZ`), and those of the latest two runs of any job which failed in both,
/// `repeats`, whenever they were, so that what is failing is listed until it passes.
///
/// `heard` is when whatever makes the reports was last heard from (`known::heard`). A run
/// that is still queued in an old report was still queued then (`known::true_at`).
pub fn failing_commits<'a>(history: &[(&'a Report, &'a Commit)], now: &str, heard: Option<&str>, hours: u32, repeats: &[Repeat]) -> Vec<(&'a Report, &'a Commit)> {
    let since = seconds_of(now).map(|now| now - i64::from(hours) * 3_600);
    let unpassed = |report: &Report, commit: &Commit| commit.not_green(None) || !stuck(report, commit, now, heard).is_empty();
    let lately = |report, commit: &Commit| since.is_some_and(|since| seconds_of(&commit.date).is_some_and(|date| date >= since)) && unpassed(report, commit);
    let failing = |commit: &Commit| repeats.iter().filter(|repeat| repeat.latest).any(|repeat| repeat.runs.iter().any(|(sha, _)| *sha == commit.sha));
    history.iter().filter(|(report, commit)| lately(report, commit) || failing(commit)).copied().collect()
}

/// The workflows of a commit that did not start (`Commit::stuck_workflows`). A workflow is
/// only known to be queued as of when its report was last known to be as it is
/// (`known::true_at`), so that is the time used, if it is before `now`.
fn stuck<'a>(report: &Report, commit: &'a Commit, now: &str, heard: Option<&str>) -> Vec<&'a str> {
    // A report that does not say when it was made is judged as of `now`. One that says so in
    // a way that cannot be read says nothing of what is queued.
    if report.generated.is_empty() {
        return commit.stuck_workflows(now);
    }
    crate::known::true_at(report, heard, now).map_or_else(Vec::new, |at| commit.stuck_workflows(now.min(at)))
}

/// A test which failed, of the workflow and job, as it is labelled, it failed in, and the run,
/// and as the test results have it.
#[derive(Clone, Debug, PartialEq)]
struct FailedTest {
    workflow: String,
    job: String,
    target: String,
    run: String,
    failure: TestFailure,
}

/// The tests which failed of a commit of a branch, from the test results there are, if they are
/// fetched.
fn failed_tests(runs: Option<&[&TestRun]>, branch: &str, commit: &Commit) -> Vec<FailedTest> {
    let mut tests: Vec<FailedTest> = runs_of_commit(runs.unwrap_or_default().iter().copied(), branch, &commit.sha)
        .into_iter()
        .flat_map(|run| {
            let (workflow, id) = (run.workflow, run.run_id);
            run.failed.into_iter().map(move |failure| FailedTest {
                workflow: workflow.clone(),
                job: job_label(&failure.job),
                target: failure.target.clone(),
                run: id.clone(),
                failure,
            })
        })
        .collect();
    // Of each, once of each run it failed of, as each run's are shown under its own heading,
    // and counted as its summary counts them.
    tests.sort_by(|a, b| (&a.workflow, &a.failure.job, &a.target).cmp(&(&b.workflow, &b.failure.job, &b.target)).then_with(|| run_order(&b.run).cmp(&run_order(&a.run))));
    tests.dedup_by(|a, b| (&a.workflow, &a.failure.job, &a.target, &a.run) == (&b.workflow, &b.failure.job, &b.target, &b.run));
    tests
}

/// The order of runs, by their ids, as numbers where they are.
fn run_order(id: &str) -> (u64, &str) {
    (id.parse().unwrap_or(0), id)
}

/// The tests which failed of a job, once each of each job it failed in, as one of the runs it
/// failed in has it, one with a log if any has, of which only so many are named, with how many
/// other commits each failed on, if any; and how many more there are. The job of each is said
/// only if it is not said over them, `by_job`, as it is not if they are of more than one job.
fn named(tests: &[&FailedTest], of_commits: &BTreeMap<&str, usize>, by_job: bool) -> (Vec<FailedShown>, usize) {
    let mut targets: BTreeMap<(&str, &str), &TestFailure> = BTreeMap::new();
    for test in tests {
        let kept = targets.entry((test.target.as_str(), test.failure.job.as_str())).or_insert(&test.failure);
        if kept.log.is_none() && test.failure.log.is_some() {
            *kept = &test.failure;
        }
    }
    let said_over = by_job && tests.iter().all(|test| test.failure.job == tests[0].failure.job);
    let named = targets.iter().take(NAMED_TESTS).map(|(&(target, _), &failure)| {
        let failure = if said_over { TestFailure { job: String::new(), ..failure.clone() } } else { failure.clone() };
        let aside = match of_commits.get(target).map_or(0, |n| n.saturating_sub(1)) {
            0 => None,
            1 => Some("also failed on 1 other commit".to_string()),
            n => Some(format!("also failed on {n} other commits")),
        };
        FailedShown { failure, aside }
    });
    (named.collect(), targets.len().saturating_sub(NAMED_TESTS))
}

/// The lists, as what they are of is `known`: if it is not all known, or is as it was, none
/// which is empty is shown as clear, and why is said of it.
pub fn as_known(lists: Vec<List>, known: Known) -> Vec<List> {
    let Some(said) = known.said().filter(|_| !known.may_be_clear()) else { return lists };
    let unclear = |list: List| if list.status == Status::Clear { List { status: Status::Overdue, why: said, unsure: true, ..list } } else { List { unsure: true, ..list } };
    lists.into_iter().map(unclear).collect()
}

/// What is said of a list of which GitHub did not give all there is.
pub const PARTIAL: &str = "GitHub didn't return all of this list, so some of what's waiting may be missing.";

/// Which list is shown: the one asked for, if there is one, or else the first which has
/// anything in it, or else the first.
pub fn chosen(lists: &[List], asked: Option<&str>) -> usize {
    asked
        .and_then(|asked| lists.iter().position(|list| list.key == asked))
        .or_else(|| lists.iter().position(|list| !list.items.is_empty()))
        .unwrap_or(0)
}

/// How a list of what is waiting is going, as of `now`: overdue if any of it is overdue, as it
/// is said, `(overdue, not yet)`.
fn waiting(items: &[Item], now: &str, (overdue, soon): (&'static str, &'static str)) -> (Status, &'static str) {
    let is_overdue = |item: &Item| item.waited(now).is_none_or(|waited| waited.overdue);
    if items.is_empty() {
        (Status::Clear, "Nothing to do")
    } else if items.iter().any(is_overdue) {
        (Status::Overdue, overdue)
    } else {
        (Status::Soon, soon)
    }
}

/// What a list says of itself, if it is overdue, and if it is not yet.
const WAITED_A_DAY: (&str, &str) = ("Something has waited a day or more", "Nothing has waited a day yet");
const STALLED_DAYS: (&str, &str) = ("Something has been stalled 4 days or more", "Nothing has been stalled 4 days yet");
const WAITED_DAYS: (&str, &str) = ("Something has waited 4 days or more", "Nothing has waited 4 days yet");

impl List {
    /// Whether the list is red only because something in it has waited too long, and not
    /// because what is in it is not known.
    fn waited_too_long(&self) -> bool {
        self.status == Status::Overdue && !self.unknown && !self.unsure && [WAITED_A_DAY.0, STALLED_DAYS.0, WAITED_DAYS.0].contains(&self.why)
    }
}
// What the texts say is in days, so the hours they are about have to be that many.
const _: () = assert!(OVERDUE_HOURS == 24 && STALLED_OVERDUE_HOURS == 4 * 24 && APPROVAL_OVERDUE_HOURS == 4 * 24);

/// How long the things in a list may wait before the list is overdue, in hours, and what the
/// list says when they have and when they have not. The two go together, so that a list never
/// says a time other than the one it goes by.
type Overdue = (i64, (&'static str, &'static str));
const A_DAY: Overdue = (OVERDUE_HOURS, WAITED_A_DAY);
const STALLED: Overdue = (STALLED_OVERDUE_HOURS, STALLED_DAYS);
const APPROVAL: Overdue = (APPROVAL_OVERDUE_HOURS, WAITED_DAYS);

impl Tasks {
    /// The lists there would be, if what is in them were known, as it is not, for why, `said`:
    /// none is clear, nor counted, and each says why.
    pub fn unknown(now: &str, said: &'static str) -> Vec<List> {
        let lists = Tasks::default().lists(now).into_iter();
        lists.map(|list| List { status: Status::Overdue, why: said, unknown: true, ..list }).collect()
    }

    /// What there is to do, in lists of each, as of `now`.
    pub fn lists(&self, now: &str) -> Vec<List> {
        let pull = |pull: &Pull| Item {
            href: self.href(&format!("pull/{}", pull.number)),
            number: Some(pull.number),
            title: titled(&pull.title, format!("#{}", pull.number)),
            author: pull.author.clone(),
            assignees: pull.assignees.clone(),
            comments: pull.comments,
            review: ReviewSaid::of(pull),
            ci: CiSaid::of(pull),
            since: pull.updated.clone(),
            ..Item::default()
        };
        let issue = |issue: &Issue| Item {
            href: self.href(&format!("issues/{}", issue.number)),
            number: Some(issue.number),
            title: titled(&issue.title, format!("#{}", issue.number)),
            author: issue.author.clone(),
            since: issue.created.clone(),
            issue: true,
            ..Item::default()
        };
        // The pull request, and its changes, as of the commit the run is of, to look at before its
        // CI is approved, so what is looked at is what is approved, as it may have moved on
        // since; and the run, to approve. If that commit, or what it is to be merged into, is not
        // known, its changes as they are now, and the run is not to be approved from here.
        let pinned = |deploy: &Deploy| (!deploy.sha.is_empty() && is_branch(&deploy.base)).then(|| format!("compare/{}...{}", deploy.base, deploy.sha));
        let deploy = |deploy: &Deploy| Item {
            href: self.href(&format!("pull/{}", deploy.number)),
            changes: self.href(&pinned(deploy).unwrap_or_else(|| format!("pull/{}/files", deploy.number))),
            number: Some(deploy.number),
            look_first: Some(pinned(deploy).map_or(Look::Unknown, |_| Look::At(viewed_key(deploy.number, &deploy.sha)))),
            title: titled(&deploy.title, format!("#{}", deploy.number)),
            author: deploy.author.clone(),
            notes: vec![Note {
                action: Some("Opens the run on GitHub, to approve it after checking the code"),
                ..Note::linked("Approve run".into(), self.href(&format!("actions/runs/{}", deploy.run)))
            }],
            since: deploy.created.clone(),
            ..Item::default()
        };
        // Of what GitHub did not give all of, none is clear, as it may not be, which is said.
        let list = |key, (short, name, about, heed): (&str, &str, &str, Option<&'static str>), (each, notes), since, (hours, said): Overdue, mut items: Vec<Item>| {
            // Each thing in the list may wait as long as the list says.
            if hours != OVERDUE_HOURS {
                for item in &mut items {
                    item.overdue_hours = Some(hours);
                }
            }
            let partial = self.partial.iter().any(|partial| partial == key);
            let (status, why) = match waiting(&items, now, said) {
                (Status::Clear, _) if partial => (Status::Overdue, PARTIAL),
                waited => waited,
            };
            List { key, short: short.into(), name: name.into(), about: about.into(), heed, each, notes, since, items, status, why, unknown: false, unsure: partial }
        };
        vec![
            list(
                "unassigned",
                ("Unassigned", "Unassigned pull requests", "No maintainer assigned.", None),
                ("Pull request", ""),
                "Since last update",
                A_DAY,
                self.unassigned.iter().map(pull).collect(),
            ),
            list(
                "stalled",
                ("Stalled", "Stalled pull requests", "Review overdue.", None),
                ("Pull request", ""),
                "Since last update",
                STALLED,
                self.stalled.iter().map(pull).collect(),
            ),
            list(
                "triage",
                ("Triage", "Issues to triage", "Need labels and the right people pinged.", None),
                ("Issue", ""),
                "Since opened",
                A_DAY,
                self.triage.iter().map(issue).collect(),
            ),
            list(
                "deploys",
                ("CI approval needed", "Pull requests needing CI approval", "Pull requests from new contributors whose CI is waiting for approval.", Some("Check the code before approving.")),
                ("Pull request", "CI"),
                "Since waiting",
                APPROVAL,
                self.deploys.iter().map(deploy).collect(),
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crusti_sdk::model::not_green_since;

    fn report(json: &str) -> Report {
        serde_json::from_str(json).unwrap()
    }

    const NOW: &str = "2026-12-07T12:00:00Z";

    fn tasks() -> Tasks {
        serde_json::from_str(
            r#"{"generated": "2026-12-07T12:00:00Z", "repo": "envoyproxy/envoy",
                "unassigned": [{"number": 3, "title": "PR", "author": "eve", "assignees": ["bob"], "updated": "2026-12-01T00:00:00Z"}],
                "stalled": [],
                "triage": [{"number": 4, "title": "Crash", "author": "", "created": "2026-12-06T00:00:00Z"}],
                "deploys": [{"number": 8, "title": "Fix", "author": "dan", "run": 11, "sha": "abc", "base": "main", "created": "2026-12-06T09:00:00Z"},
                            {"number": 9, "title": "Old", "author": "eve", "run": 12, "created": "2026-12-06T09:00:00Z"}]}"#,
        )
        .unwrap()
    }

    #[test]
    fn items_are_known_by_commit_then_number_then_title() {
        let titled = Item { title: "Flaky".into(), ..Item::default() };
        assert_eq!(titled.key(), "Flaky");
        let numbered = Item { number: Some(3), ..titled.clone() };
        assert_eq!(numbered.key(), "#3");
        assert_eq!(Item { sha: Some("abc".into()), ..numbered }.key(), "abc");
        // A run waiting to be approved is known by its pull request, whichever commit it is of.
        let deploys = |sha: &str| {
            let tasks: Tasks = serde_json::from_str(&format!(
                r#"{{"repo": "o/r", "unassigned": [], "stalled": [], "triage": [], "deploys": [{{"number": 8, "title": "Fix", "run": 11, "sha": "{sha}", "base": "main"}}]}}"#
            ))
            .unwrap();
            tasks.lists(NOW).into_iter().find(|list| list.key == "deploys").unwrap().items.remove(0)
        };
        let (was, now) = (deploys("abc"), deploys("def"));
        assert_eq!((was.key(), now.key()), ("#8".to_string(), "#8".to_string()));
        assert_ne!(crusti_sdk::model::fingerprint(&was), crusti_sdk::model::fingerprint(&now));
    }

    #[test]
    fn tasks_are_listed() {
        let lists = tasks().lists(NOW);
        assert_eq!(lists.iter().map(|l| (l.key, l.items.len())).collect::<Vec<_>>(), vec![("unassigned", 1), ("stalled", 0), ("triage", 1), ("deploys", 2)]);
        assert_eq!(lists[3].heed, Some("Check the code before approving."));
        let pull = &lists[0].items[0];
        assert_eq!(pull.href.as_deref(), Some("https://github.com/envoyproxy/envoy/pull/3"));
        assert_eq!(pull.age(NOW), "6d 12h");
        assert_eq!(lists[2].items[0].href.as_deref(), Some("https://github.com/envoyproxy/envoy/issues/4"));
        // Issues are marked as issues, and the rest as the pull requests they are.
        assert_eq!(lists.iter().map(|l| l.items.iter().all(|i| i.issue == (l.key == "triage"))).collect::<Vec<_>>(), vec![true; 4]);
        let run = &lists[3].items[0];
        // Linked to the pull request, to its changes as of the commit of the run, to look at, and
        // to the run, to approve, which waits on that, until they have been looked at, as they
        // are.
        assert_eq!(run.href.as_deref(), Some("https://github.com/envoyproxy/envoy/pull/8"));
        assert_eq!(run.changes.as_deref(), Some("https://github.com/envoyproxy/envoy/compare/main...abc"));
        assert_eq!(pull.changes, None);
        assert_eq!(lists[3].to_look_at(), vec!["8@abc"]);
        let mut viewed = Viewed::default();
        let look = Some("Look at the code first: open its (changes)");
        assert_eq!(run.locked(&viewed), look);
        viewed.view("8@older", NOW);
        assert_eq!(run.locked(&viewed), look);
        viewed.view("8@abc", NOW);
        assert_eq!(run.locked(&viewed), None);
        assert_eq!(pull.locked(&Viewed::default()), None);
        // If the commit is not known, as it is not of an older list, its changes as they are now,
        // and it is not to be approved from here, whatever has been looked at.
        let unknown = &lists[3].items[1];
        assert_eq!(unknown.href.as_deref(), Some("https://github.com/envoyproxy/envoy/pull/9"));
        assert_eq!(unknown.changes.as_deref(), Some("https://github.com/envoyproxy/envoy/pull/9/files"));
        viewed.view("9@", NOW);
        assert!(unknown.locked(&viewed).is_some_and(|why| why.starts_with("The commit this run is for isn't known")));
        assert_eq!(
            (run.notes[0].text.as_str(), run.notes[0].href.as_deref(), run.notes[0].action.is_some()),
            ("Approve run", Some("https://github.com/envoyproxy/envoy/actions/runs/11"), true)
        );
        assert_eq!(run.age(NOW), "1d 3h");
        // It is said and shaded because it is waiting. It is not overdue until 4 days.
        let (aged, waited) = run.aged(NOW);
        assert_eq!((aged.as_str(), waited.map(|w| w.step)), ("1d 3h", Some(0)));
        assert_eq!(run.aged("2026-12-10T09:00:00Z").1.map(|w| (w.overdue, w.step)), Some((true, 1)));
        assert_eq!(run.age("now"), "");
        // Only the columns which have anything in them.
        assert_eq!(lists[0].columns(), Columns { author: true, assignees: true, ..Columns::default() });
        assert_eq!(lists[2].columns(), Columns::default());
        assert_eq!(lists[3].columns(), Columns { author: true, notes: true, ..Columns::default() });
        // Not linked, if the repository is not one.
        // Something is said of those with no title.
        let mut untitled = tasks();
        untitled.unassigned[0].title = String::new();
        untitled.deploys[0].title = String::new();
        assert_eq!((untitled.lists(NOW)[0].items[0].title.as_str(), untitled.lists(NOW)[3].items[0].title.as_str()), ("#3", "#8"));
        let elsewhere = Tasks { repo: "nowhere".into(), ..tasks() };
        assert_eq!(elsewhere.lists(NOW)[0].items[0].href, None);
    }

    #[test]
    fn lists_not_had_are_shown_as_not_known() {
        // Each list is there, red, uncounted, and says why, rather than that there is nothing.
        let said = "The task lists aren't there, so what's waiting isn't known.";
        let lists = Tasks::unknown(NOW, said);
        let keys: Vec<&str> = lists.iter().map(|l| l.key).collect();
        assert_eq!(keys, tasks().lists(NOW).iter().map(|l| l.key).collect::<Vec<_>>());
        for list in &lists {
            assert!(list.unknown && list.items.is_empty());
            assert_eq!((list.status, list.why, list.count(), list.empty()), (Status::Overdue, said, "?".to_string(), said));
        }
        // As they were, if they could not be had again, of which none empty is clear.
        let stale = crate::known(crate::Source::Tasks, crate::Had::Partial, true);
        let was = as_known(tasks().lists(NOW), stale);
        let fresh = tasks().lists(NOW);
        assert_eq!((fresh[1].status, was[1].status, was[1].why, was[1].empty()), (Status::Clear, Status::Overdue, stale.said().unwrap(), stale.said().unwrap()));
        // A list that was not empty is as it was, but marked as possibly missing some.
        assert_eq!((&List { unsure: false, ..was[0].clone() }, was[0].unsure, was[1].items.len()), (&fresh[0], true, 0));
        assert_eq!(as_known(tasks().lists(NOW), Known::Complete), fresh);
        // As they are if they are old, though they were had.
        let later = "2026-12-07T18:00:01Z";
        assert_eq!((tasks().stale("2026-12-07T18:00:00Z"), tasks().stale(later)), (false, true));
        assert_eq!(tasks().known_at("2026-12-07T18:00:00Z", Known::Complete), Known::Complete);
        let old = tasks().known_at(later, Known::Complete);
        assert_eq!(old, Known::Partial("The task lists are out of date, so some of what's waiting may not be shown."));
        let was = as_known(tasks().lists(later), old);
        assert_eq!((was[1].status, was[1].empty()), (Status::Overdue, old.said().unwrap()));
        // And what is less known of them than that is as it is.
        assert_eq!(tasks().known_at(later, stale), stale);
        // Any asked for is shown, as it is there.
        assert_eq!(lists[chosen(&lists, Some("deploys"))].key, "deploys");
        // What is had is counted, and nothing in it is nothing to do only if it is clear.
        let lists = tasks().lists(NOW);
        assert_eq!((lists[0].count(), lists[1].count()), ("1".to_string(), "0".to_string()));
        assert_eq!(lists[1].empty(), "Nothing to do.");
        // Read, as it was written, only if when it was worked out is a time.
        assert_eq!(tasks().had(), crate::Had::Loaded);
        let lists = r#""unassigned": [], "stalled": [], "triage": [], "deploys": []"#;
        let empty: Tasks = serde_json::from_str(&format!("{{{lists}}}")).unwrap();
        assert_eq!(empty.had(), crate::Had::Unreadable);
        // Nor if any of the lists is not there, as it may be named otherwise, rather than empty.
        let at = r#""generated": "2026-12-07T12:00:00Z""#;
        let all: Tasks = serde_json::from_str(&format!("{{{at}, {lists}}}")).unwrap();
        assert_eq!(all.had(), crate::Had::Loaded);
        for key in ["unassigned", "stalled", "triage", "deploys"] {
            let without = format!("{{{at}, {}}}", lists.replace(&format!(r#""{key}": [], "#), "").replace(&format!(r#", "{key}": []"#), ""));
            assert!(!without.contains(key), "{without}");
            assert!(serde_json::from_str::<Tasks>(&without).is_err(), "{without}");
        }
        assert!(serde_json::from_str::<Tasks>("{}").is_err());
        assert_eq!(Tasks { generated: "yesterday".into(), ..tasks() }.had(), crate::Had::Unreadable);
    }

    #[test]
    fn lists_are_overdue_once_something_has_waited_as_long_as_it_may() {
        let lists = tasks().lists(NOW);
        let statuses: Vec<Status> = lists.iter().map(|l| l.status).collect();
        // Waiting 6 days, none, 1.5 days, and 1 day and 3 hours. The last is an approval, and an
        // approval may wait 4 days.
        assert_eq!(statuses, vec![Status::Overdue, Status::Clear, Status::Overdue, Status::Soon]);
        assert_eq!(lists[3].why, "Nothing has waited 4 days yet");
        let approvals = tasks().lists("2026-12-10T09:00:00Z");
        assert_eq!((approvals[3].status, approvals[3].why), (Status::Overdue, "Something has waited 4 days or more"));
        assert_eq!(lists[0].why, "Something has waited a day or more");
        assert_eq!(lists[1].why, "Nothing to do");
        let soon = tasks().lists("2026-12-06T20:00:00Z");
        assert_eq!((soon[2].status, soon[2].why), (Status::Soon, "Nothing has waited a day yet"));
        assert_eq!((soon[3].status, soon[3].why), (Status::Soon, "Nothing has waited 4 days yet"));
        // A run to approve is not overdue, and its age is not red, until it has waited 4 days.
        let approval = |now: &str| (tasks().lists(now)[3].status, tasks().lists(now)[3].items[0].waited(now).map(|w| w.step));
        assert_eq!(approval("2026-12-10T08:59:59Z"), (Status::Soon, Some(0)));
        assert_eq!(approval("2026-12-10T09:00:00Z"), (Status::Overdue, Some(1)));
        assert_eq!([Status::Clear, Status::Soon, Status::Overdue].map(Status::class), ["rate-100", "rate-80", "rate-0"]);
        // A stalled pull request is to be seen to, but is not overdue until it has been stalled 4
        // days, so neither it nor its age is red until then.
        let stalled = |updated: &str| {
            let pull = Pull { number: 5, title: "PR".into(), updated: updated.into(), ..Pull::default() };
            let lists = Tasks { stalled: vec![pull], ..tasks() }.lists(NOW);
            let waited = lists[1].items[0].waited(NOW).unwrap();
            (lists[1].status, lists[1].why, waited.overdue, waited.step)
        };
        assert_eq!(stalled("2026-12-04T00:00:00Z"), (Status::Soon, "Nothing has been stalled 4 days yet", false, 0));
        assert_eq!(stalled("2026-12-03T12:00:00Z"), (Status::Overdue, "Something has been stalled 4 days or more", true, 1));
    }

    #[test]
    fn reviews_are_said_and_ages_shaded() {
        let pull = |review, approved: &[&str]| Pull {
            review,
            approved_by: approved.iter().map(|s| s.to_string()).collect(),
            changes_by: vec!["bob".into()],
            ..Pull::default()
        };
        let said = |pull: &Pull| ReviewSaid::of(pull).map(|said| (said.text, said.class));
        assert_eq!(said(&pull(Some(Decision::Approved), &["ann", "cat"])), Some(("Approved (by ann, cat)".into(), "approved")));
        assert_eq!(said(&pull(Some(Decision::Approved), &[])), Some(("Approved".into(), "approved")));
        assert_eq!(said(&pull(Some(Decision::ChangesRequested), &[])), Some(("Changes requested (by bob)".into(), "changes")));
        assert_eq!(said(&pull(Some(Decision::ReviewRequired), &[])), Some(("Needs review".into(), "needed")));
        assert_eq!(said(&pull(None, &[])), None);
        // How its CI is going: red if it cannot be merged as it is, amber if waiting, else green.
        let ci = |ci| CiSaid::of(&Pull { ci, ..Pull::default() }).map(|said| (said.text, said.class));
        assert_eq!(ci(Some(Ci::Conflicting)), Some(("Conflicting", "conflicting")));
        assert_eq!(ci(Some(Ci::Failing)), Some(("Failing", "failing")));
        assert_eq!(ci(Some(Ci::Waiting)), Some(("Waiting", "waiting")));
        assert_eq!(ci(Some(Ci::NotRun)), Some(("Not run", "not-run")));
        assert_eq!(ci(Some(Ci::Running)), Some(("Running", "running")));
        assert_eq!(ci(Some(Ci::Passing)), Some(("Passing", "passing")));
        // Each says what it means, and not run what to do about it.
        let why = CiSaid::of(&Pull { ci: Some(Ci::NotRun), ..Pull::default() }).unwrap().why;
        assert!(why.contains("base branch to be merged in"), "{why}");
        assert_eq!(ci(None), None);
        let waited = |since: &str| Waited::of(since, NOW, OVERDUE_HOURS).map(|w| (w.overdue, w.step, w.why));
        let is = |overdue, step, why: &str| Some((overdue, step, why.to_string()));
        assert_eq!(waited("2026-12-07T00:00:00Z"), is(false, 0, "Waiting less than a day"));
        assert_eq!(waited("2026-12-06T12:00:01Z"), is(false, 0, "Waiting less than a day"));
        assert_eq!(waited("2026-12-06T12:00:00Z"), is(true, 1, "Waiting 1–3 days"));
        assert_eq!(waited("2026-12-04T12:00:01Z"), is(true, 1, "Waiting 1–3 days"));
        assert_eq!(waited("2026-12-04T12:00:00Z"), is(true, 2, "Waiting 3–5 days"));
        assert_eq!(waited("2026-12-02T12:00:01Z"), is(true, 2, "Waiting 3–5 days"));
        assert_eq!(waited("2026-12-02T12:00:00Z"), is(true, 3, "Waiting 5 days or more"));
        assert_eq!(waited("2026-11-01T12:00:00Z"), is(true, 3, "Waiting 5 days or more"));
        assert_eq!(waited("soon"), None);
        // What may wait longer is shaded as it may, in the same steps after.
        let stalled = |since: &str| Waited::of(since, NOW, STALLED_OVERDUE_HOURS).map(|w| (w.overdue, w.step, w.why));
        assert_eq!(stalled("2026-12-03T12:00:01Z"), is(false, 0, "Waiting less than 4 days"));
        assert_eq!(stalled("2026-12-03T12:00:00Z"), is(true, 1, "Waiting 4–6 days"));
        assert_eq!(stalled("2026-12-01T12:00:00Z"), is(true, 2, "Waiting 6–8 days"));
        assert_eq!(stalled("2026-11-29T12:00:00Z"), is(true, 3, "Waiting 8 days or more"));
    }

    #[test]
    fn the_list_asked_for_or_the_first_with_anything() {
        let lists = tasks().lists(NOW);
        assert_eq!(chosen(&lists, Some("triage")), 2);
        assert_eq!(chosen(&lists, Some("nothing")), 0);
        assert_eq!(chosen(&lists, None), 0);
        assert_eq!(chosen(&lists[1..], None), 1);
        let empty = Tasks::default().lists(NOW);
        assert_eq!(chosen(&empty, None), 0);
        assert_eq!(chosen(&[], None), 0);
    }

    #[test]
    fn what_was_not_green_is_listed() {
        let main = report(
            r#"{"repo": "envoyproxy/envoy", "branches": {"main": {"history": [
                {"sha": "abcdef0123", "date": "2026-12-07T10:00:00Z", "title": "Broke it",
                 "checks": {"Build": ["failure"], "Docs": ["cancelled", "success"], "Lint": ["success"]},
                 "runs": {"Build": ["7"], "Docs": ["8", "9"], "Lint": ["10"]}},
                {"sha": "0123456789", "date": "2026-12-07T09:00:00Z", "title": "", "checks": {"Build": ["failure"]}}],
              "failures": [{"sha": "0123456789", "workflow": "Build", "run_id": 5, "jobs": ["compile"]}]}}}"#,
        );
        let commits = not_green_since(&[&main], "main", NOW, 24);
        let list = List::failing(&commits, "main", 24, NOW, None, Some(&[]), Known::Complete, &[]);
        assert_eq!((list.key, list.short.as_str()), ("failing", "Failing on main"));
        let item = &list.items[0];
        assert_eq!(item.href.as_deref(), Some("https://github.com/envoyproxy/envoy/commit/abcdef0123"));
        assert_eq!((item.sha.as_deref(), item.title.as_str(), item.age(NOW).as_str()), (Some("abcdef0123"), "Broke it", "2h 0m"));
        assert_eq!(
            item.notes,
            vec![
                Note { failed: Some((Status::Soon, ONCE)), ..Note::linked("Build".into(), Some("https://github.com/envoyproxy/envoy/actions/runs/7".into())) },
                Note {
                    text: "Docs".into(),
                    href: Some("https://github.com/envoyproxy/envoy/actions/runs/8".into()),
                    aside: Some("cancelled, then passed".into()),
                    failed: Some((Status::Soon, CANCELLED)),
                    ..Note::default()
                },
            ]
        );
        assert_eq!(list.columns(), Columns { notes: true, ..Columns::default() });
        // Of an older report, without the runs of commits, the run which failed, and its sha if
        // it has no title.
        let older = &list.items[1];
        assert_eq!(older.title, "0123456");
        assert_eq!(older.notes[0].href.as_deref(), Some("https://github.com/envoyproxy/envoy/actions/runs/5"));
        assert_eq!(older.notes[0].text, "Build: compile");
        // Orange, of each and of all, as each failed once, and no tests did, as far as is known;
        // and how long ago it was is not shaded, as it is not waiting.
        let (once, earlier) = ((Status::Soon, ONCE), (Status::Soon, FAILED_EARLIER));
        assert_eq!(((list.status, list.why), list.items[0].failed, list.items[1].failed), (earlier, Some(once), Some(once)));
        assert_eq!(list.items[0].aged(NOW), ("2h 0m".to_string(), None));
        // Without test results, nothing is claimed about tests.
        let untested = List::failing(&commits, "main", 24, NOW, None, None, Known::Complete, &[]);
        assert_eq!(untested.items[0].failed, Some((Status::Soon, ONCE_UNTESTED)));
        // Red, of each job which failed twice in a row, of its run, if that is known, and of the
        // commit; and the list too, if it is the latest two runs, whatever is in it.
        let build = |job: &str, runs: [(&str, Option<&str>); 2], latest: bool| Repeat {
            workflow: "Build".into(),
            job: job.into(),
            runs: runs.map(|(sha, run)| (sha.to_string(), run.map(String::from))),
            at: String::new(),
            latest,
        };
        let red = (Status::Overdue, REPEATED);
        let twice = List::failing(&commits, "main", 24, NOW, None, Some(&[]), Known::Complete, &[build("compile", [("0123456789", Some("5")), ("older", None)], false)]);
        assert_eq!(((twice.status, twice.why), twice.items[0].failed, twice.items[1].failed), (earlier, Some(once), Some(red)));
        assert_eq!(twice.items[1].notes[0].failed, Some(red));
        let latest = List::failing(&commits, "main", 24, NOW, None, Some(&[]), Known::Complete, &[build("compile", [("0123456789", None), ("older", None)], true)]);
        assert_eq!((latest.status, latest.why), (Status::Overdue, FAILING_LATEST));
        assert_eq!(List::failing(&[], "main", 24, NOW, None, Some(&[]), Known::Complete, &[build("", [("a", None), ("b", None)], true)]).status, Status::Overdue);
        // Not of another run, nor job.
        let other = List::failing(&commits, "main", 24, NOW, None, Some(&[]), Known::Complete, &[build("compile", [("0123456789", Some("4")), ("older", None)], false)]);
        let lint = List::failing(&commits, "main", 24, NOW, None, Some(&[]), Known::Complete, &[build("lint", [("0123456789", None), ("older", None)], false)]);
        assert_eq!((other.items[1].failed, lint.items[1].failed), (Some(once), Some(once)));
        // Of the workflow, as one job, if which jobs failed is not known, of either.
        let both = List::failing(&commits, "main", 24, NOW, None, Some(&[]), Known::Complete, &[build("", [("abcdef0123", Some("7")), ("0123456789", None)], true)]);
        assert_eq!((both.items[0].failed, both.items[1].failed), (Some(red), Some(red)));
        // The tests which failed are named under the workflows, and jobs, they failed in, linked
        // to their pages, with how many other commits each failed on, up to so many.
        let run = |id: u32, sha: &str, job: &str, targets: &[&str]| -> TestRun {
            let failed: Vec<String> = targets.iter().map(|t| format!(r#"{{"target": "{t}", "job": "{job}"}}"#)).collect();
            let failed: Vec<String> = failed.into_iter().map(|f| if f.contains("//test:t2") { f.replace('}', r#", "log": "https://logs.example/2"}"#) } else { f }).collect();
            let json = format!(r#"{{"run_id": {id}, "sha": "{sha}", "workflow": "Build", "branch": "main", "failed": [{}]}}"#, failed.join(","));
            serde_json::from_str(&json).unwrap()
        };
        // Of the runs the report has: 7 of the first commit, of which no jobs are known, and 5
        // of the second, of which `compile` failed.
        let compile = "Envoy CI / compile / compile";
        let many: Vec<String> = (1..=7).map(|n| format!("//test:t{n}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let (first, second) = (run(7, "abcdef0", compile, &many), run(5, "0123456", compile, &["//test:t1"]));
        let named = List::failing(&commits, "main", 24, NOW, None, Some(&[&first, &second]), Known::Complete, &[]);
        let said = |notes: &[Note]| -> Vec<String> {
            let said = |n: &Note| format!("{}{}", n.text, n.aside.as_ref().map(|a| format!(" ({a})")).unwrap_or_default());
            let heading = |n: &Note| -> Vec<String> {
                let tests = n.tests.iter().map(|t| format!("  {}{}", t.failure.target, t.aside.as_ref().map(|a| format!(" ({a})")).unwrap_or_default()));
                std::iter::once(said(n)).chain(tests).chain(n.more().map(|more| format!("  {more}"))).collect()
            };
            notes.iter().flat_map(heading).collect()
        };
        assert_eq!(
            said(&named.items[0].notes),
            vec![
                "Build",
                "  //test:t1 (also failed on 1 other commit)",
                "  //test:t2",
                "  //test:t3",
                "  //test:t4",
                "  //test:t5",
                "  and 2 more",
                "Docs (cancelled, then passed)",
            ]
        );
        // Red, of a job tests failed in, though only once, and of its commit.
        let tests = (Status::Overdue, TESTS_FAILED);
        assert_eq!((named.items[0].notes[0].failed, named.items[0].notes[1].failed, named.items[0].failed), (Some(tests), Some((Status::Soon, CANCELLED)), Some(tests)));
        assert_eq!((named.status, named.why), (Status::Soon, FAILED_EARLIER));
        // As many as failed under each, as it is said, all of them, named or not; and none of
        // a job which had no tests fail.
        let heading = &named.items[0].notes[0];
        assert_eq!((heading.failed().as_deref(), named.items[0].notes[1].failed()), (Some("7 failed"), None));
        // Each as the test results have it, with its log, if any run of it has one.
        let logged = |test: &FailedShown| test.failure.log.clone();
        assert_eq!((logged(&heading.tests[0]), logged(&heading.tests[1])), (None, Some("https://logs.example/2".into())));
        // Under the job it failed in, if the job is known.
        assert_eq!(said(&named.items[1].notes), vec!["Build: compile", "  //test:t1 (also failed on 1 other commit)"]);
        // Its job not said again, as it is over it; unless more than one job is under the
        // label, when each is said, as each is listed.
        let jobs = |named: &List| -> Vec<String> { named.items[1].notes[0].tests.iter().map(|t| t.failure.job.clone()).collect() };
        assert_eq!(jobs(&named), vec![String::new()]);
        let mut two = second.clone();
        two.failed.push(TestFailure { target: "//test:t1".into(), job: "compile".into(), ..TestFailure::default() });
        let named = List::failing(&commits, "main", 24, NOW, None, Some(&[&first, &two]), Known::Complete, &[]);
        assert_eq!(jobs(&named), vec![compile.to_string(), "compile".to_string()]);
        let runs = |notes: &[Note]| -> Vec<String> { notes.iter().map(|n| n.href.clone().unwrap_or_default()).collect() };
        let at = |ids: &[u32]| -> Vec<String> { ids.iter().map(|id| format!("https://github.com/envoyproxy/envoy/actions/runs/{id}")).collect() };
        // Only those of the run of the heading are under it: those of another run, of a job
        // which is not the one which failed last, or of the same job, or of a workflow whose
        // jobs are not known, are under a heading of their own, linked to their own run.
        let earlier = run(1, "0123456", "lint", &["//test:t8"]);
        let named = List::failing(&commits, "main", 24, NOW, None, Some(&[&second, &earlier]), Known::Complete, &[]);
        let notes = &named.items[1].notes;
        assert_eq!(said(notes), vec!["Build: compile", "  //test:t1", "Build: lint", "  //test:t8"]);
        assert_eq!(runs(notes), at(&[5, 1]));
        let (now, before) = (run(5, "0123456", compile, &["//test:a"]), run(4, "0123456", compile, &["//test:b"]));
        let notes = &List::failing(&commits, "main", 24, NOW, None, Some(&[&now, &before]), Known::Complete, &[]).items[1].notes;
        assert_eq!(said(notes), vec!["Build: compile", "  //test:a", "Build: compile", "  //test:b"]);
        assert_eq!(runs(notes), at(&[5, 4]));
        let (now, before) = (run(7, "abcdef0", compile, &["//test:a"]), run(6, "abcdef0", compile, &["//test:b"]));
        let notes = &List::failing(&commits, "main", 24, NOW, None, Some(&[&now, &before]), Known::Complete, &[]).items[0].notes;
        assert_eq!(said(notes), vec!["Build", "  //test:a", "Docs (cancelled, then passed)", "Build: compile", "  //test:b"]);
        assert_eq!(runs(notes), at(&[7, 8, 6]));
        // Each of those of a run, as runs of the same job may have failed of different tests.
        let (lint, relint) = (run(3, "0123456", "lint", &["//test:a"]), run(4, "0123456", "lint", &["//test:b"]));
        let notes = &List::failing(&commits, "main", 24, NOW, None, Some(&[&second, &lint, &relint]), Known::Complete, &[]).items[1].notes;
        assert_eq!(said(notes), vec!["Build: compile", "  //test:t1", "Build: lint", "  //test:a", "Build: lint", "  //test:b"]);
        assert_eq!(runs(notes), at(&[5, 3, 4]));
        // A test which failed in more than one job is under each it failed in, of its run.
        let (again, rerun) = (run(5, "0123456", "lint", &["//test:t1"]), run(3, "0123456", "format", &["//test:t1"]));
        let notes = &List::failing(&commits, "main", 24, NOW, None, Some(&[&first, &second, &again, &rerun]), Known::Complete, &[]).items[1].notes;
        let t1 = "  //test:t1 (also failed on 1 other commit)";
        assert_eq!(said(notes), vec!["Build: compile", t1, "Build: format", t1, "Build: lint", t1]);
        assert_eq!(runs(notes), at(&[5, 3, 5]));
        assert_eq!(notes.iter().map(|n| n.failed()).collect::<Vec<_>>(), vec![Some("1 failed".to_string()); 3]);
        // As many as failed, as the run's summary has it, though only so many are listed.
        let capped = |id: u32, job: &str, failed: u32, listed: u32| -> TestRun {
            let targets: Vec<String> = (0..listed).map(|n| format!(r#"{{"target": "//test:c{n:03}", "job": "{job}"}}"#)).collect();
            let json = format!(
                r#"{{"run_id": {id}, "sha": "0123456", "workflow": "Build", "branch": "main", "tests": {{"targets": 900, "failed": {failed}}}, "failed": [{}]}}"#,
                targets.join(",")
            );
            serde_json::from_str(&json).unwrap()
        };
        let notes = &List::failing(&commits, "main", 24, NOW, None, Some(&[&capped(5, compile, 250, 200)]), Known::Complete, &[]).items[1].notes;
        assert_eq!(notes.len(), 1);
        assert_eq!((notes[0].failed().as_deref(), notes[0].more().as_deref()), (Some("250 failed"), Some("and 245 more")));
        // Not under a job, if the run has more than one, as which they failed in is not known.
        let two = capped(5, "lint", 250, 200);
        let two = TestRun { failed: [capped(5, compile, 0, 100).failed, two.failed[100..].to_vec()].concat(), ..two };
        let notes = &List::failing(&commits, "main", 24, NOW, None, Some(&[&two]), Known::Complete, &[]).items[1].notes;
        let said: Vec<(String, Option<String>)> = notes.iter().map(|n| (n.text.clone(), n.failed())).collect();
        assert_eq!(
            said,
            vec![
                ("Build: compile".to_string(), Some("100 failed".to_string())),
                ("Build: lint".to_string(), Some("100 failed".to_string())),
                ("Build: other jobs".to_string(), Some("50 failed".to_string()))
            ]
        );
        assert_eq!(notes[2].more().as_deref(), Some("Not listed by name"));
        // Nor more than are, if a test failed in more than one job, as each is counted.
        let both = capped(5, "lint", 2, 1);
        let both = TestRun { failed: [capped(5, compile, 0, 1).failed, both.failed].concat(), ..both };
        let notes = &List::failing(&commits, "main", 24, NOW, None, Some(&[&both]), Known::Complete, &[]).items[1].notes;
        let said: Vec<(String, Option<String>)> = notes.iter().map(|n| (n.text.clone(), n.failed())).collect();
        let one = Some("1 failed".to_string());
        assert_eq!(said, vec![("Build: compile".to_string(), one.clone()), ("Build: lint".to_string(), one)]);
        // Nor of one which failed in three, with nothing left out, as a target may in each job.
        let three = r#"{"run_id": 5, "sha": "0123456", "workflow": "Build", "branch": "main", "tests": {"targets": 900, "failed": 3}, "failed": [
            {"target": "//test:abi", "job": "Envoy CI / compile / compile"}, {"target": "//test:abi", "job": "lint"}, {"target": "//test:abi", "job": "format"}]}"#;
        let three: TestRun = serde_json::from_str(three).unwrap();
        let notes = &List::failing(&commits, "main", 24, NOW, None, Some(&[&three]), Known::Complete, &[]).items[1].notes;
        let texts: Vec<&str> = notes.iter().map(|n| n.text.as_str()).collect();
        assert_eq!(texts, vec!["Build: compile", "Build: format", "Build: lint"]);
        assert!(notes.iter().all(|n| n.failed().as_deref() == Some("1 failed") && n.more == 0));
        // Nor fewer than an older run's summary has, as a newer run failed of the same test.
        let older = capped(4, compile, 2, 2);
        let newer = capped(5, compile, 1, 1);
        let notes = &List::failing(&commits, "main", 24, NOW, None, Some(&[&newer, &older]), Known::Complete, &[]).items[1].notes;
        let said: Vec<(String, Option<String>, usize)> = notes.iter().map(|n| (n.text.clone(), n.failed(), n.more)).collect();
        assert_eq!(
            said,
            vec![
                ("Build: compile".to_string(), Some("1 failed".to_string()), 0),
                ("Build: compile".to_string(), Some("2 failed".to_string()), 0)
            ]
        );
        assert_eq!(runs(notes), at(&[5, 4]));
        // Nor more than are listed, if all are.
        let notes = &List::failing(&commits, "main", 24, NOW, None, Some(&[&capped(5, compile, 3, 3)]), Known::Complete, &[]).items[1].notes;
        assert_eq!((notes.len(), notes[0].failed().as_deref(), notes[0].more()), (1, Some("3 failed"), None));
        let none = List::failing(&[], "main", 24, NOW, None, Some(&[]), Known::Complete, &[]);
        assert_eq!((none.status, none.why), (Status::Clear, "Nothing failing"));
        // Unless some of the reports could not be had, when it is not known: orange, not red, as
        // red is only of what is known to be failing.
        let missing = crate::known(crate::Source::Report, crate::Had::Missing, true);
        let unknown = List::failing(&[], "main", 24, NOW, None, Some(&[]), missing, &[]);
        let not_known = (Status::Soon, "Some reports couldn't be fetched, so tests may have failed that aren't shown.");
        assert_eq!((unknown.status, unknown.why), not_known);
        // And what is said in place of it is that, not that there is nothing to do.
        assert_eq!((none.empty(), unknown.empty()), ("Nothing to do.", not_known.1));
        // As it is though a job failed in its latest runs, as what else failed, or passed, may
        // not be known; though what is known to have failed twice is still marked so.
        let latest = [Repeat { workflow: "Build".into(), job: String::new(), runs: [("abcdef0123".into(), None), ("older".into(), None)], at: String::new(), latest: true }];
        let unknown = List::failing(&commits[..1], "main", 24, NOW, None, None, missing, &latest);
        assert_eq!(((unknown.status, unknown.why), unknown.items[0].failed), (not_known, Some((Status::Overdue, REPEATED))));
    }

    /// A run of a workflow on a commit: its id, how each try of it went, the jobs which failed in
    /// it, and the tests which failed, each in its job, if those are known.
    #[derive(Clone, Copy)]
    struct Run {
        workflow: &'static str,
        id: u32,
        tries: &'static [&'static str],
        jobs: &'static [&'static str],
        tests: Option<&'static [(&'static str, &'static str)]>,
    }

    /// A run of `Build` which passed.
    fn passed(id: u32) -> Run {
        Run { workflow: "Build", id, tries: &["success"], jobs: &[], tests: None }
    }

    /// A run of `Build` which failed, of these jobs, whose tests are not known.
    fn failed(id: u32, jobs: &'static [&'static str]) -> Run {
        Run { workflow: "Build", id, tries: &["failure"], jobs, tests: None }
    }

    /// A run of `Build` in which these tests failed, each in its job, and so those jobs.
    fn tested(id: u32, jobs: &'static [&'static str], tests: &'static [(&'static str, &'static str)]) -> Run {
        Run { tests: Some(tests), ..failed(id, jobs) }
    }

    /// The report, made at `generated`, of a branch whose commits, the newest first, each an
    /// hour before the one after, from the hour `newest` of `day`, had these runs; and the test
    /// results of them.
    fn reported(generated: &str, day: &str, newest: u32, commits: &[(&str, &[Run])]) -> (Report, Vec<TestRun>) {
        use serde_json::{Value, json};
        let (mut history, mut failures, mut tests) = (Vec::new(), Vec::new(), Vec::new());
        for (n, (sha, runs)) in commits.iter().enumerate() {
            let (mut checks, mut ids) = (serde_json::Map::new(), serde_json::Map::new());
            for run in *runs {
                for outcome in run.tries {
                    let push = |map: &mut serde_json::Map<String, Value>, value: Value| map.entry(run.workflow).or_insert_with(|| json!([])).as_array_mut().unwrap().push(value);
                    push(&mut checks, json!(outcome));
                    // An id of 0 is one which is not known.
                    push(&mut ids, json!(if run.id == 0 { String::new() } else { run.id.to_string() }));
                }
                if !run.jobs.is_empty() {
                    failures.push(json!({"sha": sha, "workflow": run.workflow, "run_id": run.id, "jobs": run.jobs}));
                }
                if let Some(failed) = run.tests {
                    let failed: Vec<Value> = failed.iter().map(|(job, target)| json!({"target": target, "job": job})).collect();
                    let run = json!({"run_id": run.id, "workflow": run.workflow, "sha": sha, "branch": "main", "tests": {"targets": 9, "failed": failed.len()}, "failed": failed});
                    tests.push(serde_json::from_value(run).unwrap());
                }
            }
            let date = format!("{day}T{:02}:00:00Z", newest - n as u32);
            history.push(json!({"sha": sha, "date": date, "title": sha, "checks": checks, "runs": ids}));
        }
        let report = json!({"repo": "o/r", "generated": generated, "branches": {"main": {"history": history, "failures": failures}}});
        (serde_json::from_value(report).unwrap(), tests)
    }

    /// The commits, named by their order, `c0` the newest, of a branch whose commits had these
    /// runs, and the test results of them.
    fn branch(commits: &[&[Run]]) -> (Report, Vec<TestRun>) {
        let named: Vec<(String, &[Run])> = commits.iter().enumerate().map(|(n, runs)| (format!("c{n}"), *runs)).collect();
        let named: Vec<(&str, &[Run])> = named.iter().map(|(sha, runs)| (sha.as_str(), *runs)).collect();
        reported("2026-12-07T12:00:00Z", "2026-12-07", 11, &named)
    }

    /// A job which failed in two runs in a row, as `workflow: job`, with the commits and runs of
    /// those, and whether they are the latest two.
    type Found = (String, [(String, Option<String>); 2], bool);

    fn repeats_of(reports: &[&Report]) -> Vec<Found> {
        let history = crusti_sdk::model::history_of(reports, "main");
        repeated(&history, "main", &gaps(reports), &[]).into_iter().map(|r| (format!("{}: {}", r.workflow, r.job), r.runs, r.latest)).collect()
    }

    fn repeats(commits: &[&[Run]]) -> Vec<Found> {
        repeats_of(&[&branch(commits).0])
    }

    /// Of the runs, as `(commit, run)`, the newer first.
    fn of(newer: (usize, u32), older: (usize, u32)) -> [(String, Option<String>); 2] {
        [(format!("c{}", newer.0), Some(newer.1.to_string())), (format!("c{}", older.0), Some(older.1.to_string()))]
    }

    #[test]
    fn jobs_which_failed_twice_in_a_row_are_found() {
        let compile = |runs, latest| ("Build: compile".to_string(), runs, latest);
        // In the latest two runs, whatever tests failed in either.
        assert_eq!(repeats(&[&[failed(2, &["compile"])], &[failed(1, &["compile"])]]), vec![compile(of((0, 2), (1, 1)), true)]);
        assert_eq!(repeats(&[&[tested(2, &["compile"], &[("compile", "//a")])], &[failed(1, &["compile"])]]), vec![compile(of((0, 2), (1, 1)), true)]);
        assert_eq!(repeats(&[&[tested(2, &["compile"], &[("compile", "//a")])], &[tested(1, &["compile"], &[("compile", "//b")])]]), vec![compile(of((0, 2), (1, 1)), true)]);
        // Not if it passed the time before; and not in the latest two, if it passed latest.
        assert!(repeats(&[&[failed(2, &["compile"])], &[passed(1)]]).is_empty());
        assert_eq!(repeats(&[&[passed(3)], &[failed(2, &["compile"])], &[failed(1, &["compile"])]]), vec![compile(of((1, 2), (2, 1)), false)]);
        // Nor of another job, of the same workflow, by its whole name, though they are labelled
        // the same.
        assert!(repeats(&[&[failed(2, &["compile"])], &[failed(1, &["lint"])]]).is_empty());
        assert!(repeats(&[&[failed(2, &["Check / a"])], &[failed(1, &["Check / b"])]]).is_empty());
        let named = ("Build: Check / GCC (test) / ./ci/do_ci.sh gcc.test".to_string(), of((0, 2), (1, 1)), true);
        assert_eq!(repeats(&[&[failed(2, &["Check / GCC (test) / ./ci/do_ci.sh gcc.test"])], &[failed(1, &["Check / GCC (test) / ./ci/do_ci.sh gcc.test"])]]), vec![named]);
        // Each job which failed in both, whatever tests failed in each.
        let swapped = repeats(&[
            &[tested(2, &["compile", "lint"], &[("compile", "//a"), ("lint", "//b")])],
            &[tested(1, &["compile", "lint"], &[("compile", "//b"), ("lint", "//a")])],
        ]);
        assert_eq!(swapped, vec![compile(of((0, 2), (1, 1)), true), ("Build: lint".to_string(), of((0, 2), (1, 1)), true)]);
        // Of each job which did.
        let both = repeats(&[&[failed(2, &["compile", "lint"])], &[failed(1, &["lint", "compile"])]]);
        assert_eq!(both, vec![compile(of((0, 2), (1, 1)), true), ("Build: lint".to_string(), of((0, 2), (1, 1)), true)]);
        // Of the workflow, as one job, if which jobs failed is not known of either run, as the
        // report does not say, so that it failing twice is not hidden.
        let workflow = vec![("Build: ".to_string(), of((0, 2), (1, 1)), true)];
        assert_eq!(repeats(&[&[failed(2, &[])], &[failed(1, &[])]]), workflow);
        assert_eq!(repeats(&[&[failed(2, &["compile"])], &[failed(1, &[])]]), workflow);
        assert_eq!(repeats(&[&[failed(2, &[])], &[failed(1, &["compile"])]]), workflow);
        // Nothing, if nothing failed, or only once.
        assert!(repeats(&[&[passed(2)], &[passed(1)]]).is_empty());
        assert!(repeats(&[&[failed(1, &["compile"])]]).is_empty());
        assert!(repeats(&[]).is_empty());
    }

    #[test]
    fn runs_are_in_the_order_of_their_ids() {
        let compile = |runs, latest| ("Build: compile".to_string(), runs, latest);
        // As a commit may be run after a newer one: here the latest run passed, so it is not
        // failing, though it failed on the newest commit, and the one before last.
        let later = repeats(&[&[failed(5, &["compile"])], &[passed(9)], &[failed(4, &["compile"])]]);
        assert_eq!(later, vec![compile(of((0, 5), (2, 4)), false)]);
        // And here the latest two failed, though another commit is between them.
        let failing = repeats(&[&[failed(9, &["compile"])], &[passed(5)], &[failed(8, &["compile"])]]);
        assert_eq!(failing, vec![compile(of((0, 9), (2, 8)), true)]);
        // A run which was cancelled, or has not finished, says nothing, nor does a commit the
        // workflow did not run on, so the latest two runs need not be of the newest commits.
        let pending = Run { tries: &["pending"], ..passed(9) };
        let cancelled = Run { tries: &["cancelled"], ..passed(8) };
        let other = Run { workflow: "Other", ..passed(7) };
        let skipped = repeats(&[&[pending], &[other], &[cancelled], &[failed(6, &["compile"])], &[failed(5, &["compile"])]]);
        assert_eq!(skipped, vec![compile(of((3, 6), (4, 5)), true)]);
        // Of runs of the same commit: one which failed, and one which has not finished.
        let both = repeats(&[&[failed(6, &["compile"]), Run { tries: &["pending"], ..passed(7) }], &[failed(5, &["compile"])]]);
        assert_eq!(both, vec![compile(of((0, 6), (1, 5)), true)]);
        // Tried again, as a run is with the same id: failed if no try passed, though the last
        // was cancelled, or has not finished; and passed if any did, so a flake is not failing.
        let tried = |tries| repeats(&[&[Run { tries, ..failed(6, &["compile"]) }], &[failed(5, &["compile"])]]);
        assert_eq!(tried(&["failure", "cancelled"]), vec![compile(of((0, 6), (1, 5)), true)]);
        assert_eq!(tried(&["failure", "pending"]), vec![compile(of((0, 6), (1, 5)), true)]);
        assert_eq!(tried(&["failure", "failure"]), vec![compile(of((0, 6), (1, 5)), true)]);
        assert!(tried(&["failure", "success"]).is_empty());
        assert!(tried(&["success", "failure"]).is_empty());
        // Timed out is failed; but one which could not start did not fail, as that is GitHub's
        // doing, so is not in a row with one which did.
        let timed_out = |id| Run { tries: &["timed_out"], ..failed(id, &[]) };
        let unstarted = |id| Run { tries: &["startup_failure"], ..failed(id, &[]) };
        assert_eq!(repeats(&[&[timed_out(6)], &[timed_out(5)]]), vec![("Build: ".to_string(), of((0, 6), (1, 5)), true)]);
        assert!(repeats(&[&[timed_out(6)], &[unstarted(5)]]).is_empty());
        // A run whose id is not known is not left out: where it is among the rest is not known,
        // so those on either side of it are not in a row, nor are those before it the latest.
        let unknown = |tries| Run { tries, ..failed(0, &[]) };
        let apart = repeats(&[&[failed(9, &["compile"])], &[unknown(&["failure"])], &[failed(8, &["compile"])]]);
        assert!(apart.is_empty());
        assert!(repeats(&[&[failed(9, &["compile"])], &[unknown(&["success"])], &[failed(8, &["compile"])]]).is_empty());
        let before = repeats(&[&[unknown(&["success"])], &[failed(9, &["compile"])], &[failed(8, &["compile"])]]);
        assert_eq!(before, vec![compile(of((1, 9), (2, 8)), false)]);
        let after = repeats(&[&[failed(9, &["compile"])], &[failed(8, &["compile"])], &[unknown(&["success"])]]);
        assert_eq!(after, vec![compile(of((0, 9), (1, 8)), true)]);
        // Nor is one which was only cancelled, which is not a run that passed or failed.
        assert_eq!(repeats(&[&[failed(9, &["compile"])], &[unknown(&["cancelled"])], &[failed(8, &["compile"])]]), vec![compile(of((0, 9), (2, 8)), true)]);
        // If none of them has an id, they are in the order of their commits.
        let unknown = repeats(&[&[unknown(&["failure"])], &[unknown(&["failure"])]]);
        assert_eq!(unknown, vec![("Build: ".to_string(), [("c0".to_string(), None), ("c1".to_string(), None)], true)]);
    }

    #[test]
    fn repeats_are_of_each_workflow_and_run() {
        let docs = |id, tries| Run { workflow: "Docs", id, tries, jobs: &[], tests: None };
        // Of each workflow on its own.
        let found = repeats(&[
            &[failed(4, &["compile"]), docs(14, &["failure"])],
            &[failed(3, &["compile"]), docs(13, &["success"])],
            &[failed(2, &["compile"]), docs(12, &["failure"])],
            &[passed(1), docs(11, &["failure"])],
        ]);
        let compile = |newer: (usize, u32), older: (usize, u32), latest| ("Build: compile".to_string(), of(newer, older), latest);
        let expected = vec![compile((0, 4), (1, 3), true), compile((1, 3), (2, 2), false), ("Docs: ".to_string(), of((2, 12), (3, 11)), false)];
        assert_eq!(found, expected);
        // Not of the same job of another workflow.
        let other = |id| Run { workflow: "Other", ..failed(id, &["compile"]) };
        assert!(repeats(&[&[failed(20, &["compile"]), passed(21)], &[other(10)]]).is_empty());
        // Of the jobs of the run, not of another of the same workflow on the same commit.
        assert!(repeats(&[&[passed(21), failed(20, &["compile"])], &[failed(10, &["lint"])]]).is_empty());
        // Of a commit in two reports, as the one made last has it.
        let older = reported("2026-12-07T10:00:00Z", "2026-12-07", 11, &[("c0", &[failed(2, &["compile"])]), ("c1", &[failed(1, &["compile"])])]);
        let newer = reported("2026-12-07T12:00:00Z", "2026-12-07", 11, &[("c0", &[Run { tries: &["failure", "success"], ..failed(2, &["compile"]) }])]);
        assert!(repeats_of(&[&older.0, &newer.0]).is_empty());
        assert!(repeats_of(&[&newer.0, &older.0]).is_empty());
        assert_eq!(repeats_of(&[&older.0]).len(), 1);
        // Of runs in two months' reports, in a row across them.
        let month = |report: Report, complete: bool, since: &str, until: &str| Report { complete, since: since.into(), until: until.into(), ..report };
        let november = reported("2026-12-01T00:10:00Z", "2026-11-30", 23, &[("c1", &[failed(1, &["compile"])])]).0;
        let november = month(november, true, "2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z");
        let december = reported("2026-12-07T12:00:00Z", "2026-12-01", 1, &[("c0", &[failed(2, &["compile"])])]).0;
        let december = month(december, false, "2026-12-01T00:00:00Z", "2027-01-01T00:00:00Z");
        assert_eq!(repeats_of(&[&november, &december]), vec![("Build: compile".to_string(), of((0, 2), (1, 1)), true)]);
        // Unless the last report of the month before is not of all of it, as what ran after it
        // was made, and before the month was over, is not had: those either side of then are not
        // known to be in a row, nor those before it the latest.
        let cut = Report { complete: false, generated: "2026-11-30T23:30:00Z".into(), ..november.clone() };
        assert!(repeats_of(&[&cut, &december]).is_empty());
        let before = reported("2026-11-30T23:30:00Z", "2026-11-30", 23, &[("c1", &[failed(2, &["compile"])]), ("c2", &[failed(1, &["compile"])])]).0;
        let before = month(before, false, "2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z");
        let after = reported("2026-12-07T12:00:00Z", "2026-12-01", 1, &[("c0", &[passed(0)])]).0;
        let after = Report { branches: Default::default(), ..month(after, false, "2026-12-01T00:00:00Z", "2027-01-01T00:00:00Z") };
        let had = |report: &Report| repeats_of(&[report]).iter().map(|(_, _, latest)| *latest).collect::<Vec<_>>();
        assert_eq!(had(&before), vec![true]);
        // A later report says the month before is over, though it has no commits of the branch.
        assert_eq!(repeats_of(&[&before, &after]).iter().map(|(_, _, latest)| *latest).collect::<Vec<_>>(), vec![false]);
        let ran = month(reported("2026-12-07T12:00:00Z", "2026-12-01", 1, &[("c0", &[Run { workflow: "Other", ..passed(5) }])]).0, false, "2026-12-01T00:00:00Z", "2027-01-01T00:00:00Z");
        assert_eq!(repeats_of(&[&before, &ran]).iter().map(|(_, _, latest)| *latest).collect::<Vec<_>>(), vec![false]);
        // As of when the runs were made, as their test results say, rather than their commits:
        // one made after the gap, on a commit before it, is after it, so not in a row with one
        // before it; one made before it is as its commit is.
        let reports = [&before, &after];
        let history = crusti_sdk::model::history_of(&reports, "main");
        let made = |run_id: &str, created_at: &str| TestRun { run_id: run_id.into(), created_at: created_at.into(), ..TestRun::default() };
        let latest = |runs: &[&TestRun]| repeated(&history, "main", &gaps(&reports), runs).iter().map(|r| r.latest).collect::<Vec<_>>();
        assert_eq!(latest(&[&made("1", "2026-11-30T22:30:00Z")]), vec![false]);
        assert!(latest(&[&made("2", "2026-12-01T02:00:00Z")]).is_empty());
        // As an old commit run again after it is.
        let both = reported("2026-11-30T23:30:00Z", "2026-11-30", 23, &[("c0", &[failed(2, &["compile"])]), ("c1", &[failed(1, &["compile"])])]).0;
        let both = month(both, false, "2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z");
        let history = crusti_sdk::model::history_of(&[&both], "main");
        let gap = gaps(&[&both, &december]);
        assert_eq!(gap, vec!["2026-11-30T23:30:00Z"]);
        assert_eq!(repeated(&history, "main", &gap, &[]).len(), 1);
        assert!(repeated(&history, "main", &gap, &[&made("2", "2026-12-02T00:00:00Z")]).is_empty());
        // And a run whose test results are not had, in a report of after the gap, on a commit of
        // before it, is taken to be after it, as it may be, unless they say it was not.
        let nov = month(reported("2026-11-30T23:30:00Z", "2026-11-30", 21, &[("c1", &[failed(1, &["compile"])])]).0, false, "2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z");
        let dec = month(reported("2026-12-07T12:00:00Z", "2026-11-30", 22, &[("c0", &[failed(2, &["compile"])])]).0, false, "2026-12-01T00:00:00Z", "2027-01-01T00:00:00Z");
        let reports = [&nov, &dec];
        let history = crusti_sdk::model::history_of(&reports, "main");
        let gap = gaps(&reports);
        assert_eq!(gap, vec!["2026-11-30T23:30:00Z"]);
        assert!(repeated(&history, "main", &gap, &[]).is_empty());
        assert_eq!(repeated(&history, "main", &gap, &[&made("2", "2026-11-30T22:30:00Z")]).len(), 1);
        // Though both in the report of after it, on commits of before it, are in a row.
        let dec = month(reported("2026-12-07T12:00:00Z", "2026-11-30", 22, &[("c0", &[failed(2, &["compile"])]), ("c1", &[failed(1, &["compile"])])]).0, false, "2026-12-01T00:00:00Z", "2027-01-01T00:00:00Z");
        let reports = [&nov, &dec];
        let history = crusti_sdk::model::history_of(&reports, "main");
        assert_eq!(gaps(&reports), vec!["2026-11-30T23:30:00Z"]);
        assert_eq!(repeated(&history, "main", &gaps(&reports), &[]).iter().map(|r| r.latest).collect::<Vec<_>>(), vec![true]);
        // And it has run as late as its report began, at the earliest, though its commit is older.
        let after = |now: &str| as_of(repeated(&history, "main", &gaps(&reports), &[]), now, &[])[0].latest;
        assert!(after("2026-12-07T23:00:00Z"));
        assert!(after("2026-12-08T00:00:00Z"));
        assert!(!after("2026-12-08T00:00:01Z"));
        // Unless the newer is of the report of before it, as what ran after it is not had.
        let history = crusti_sdk::model::history_of(&[&both], "main");
        assert_eq!(repeated(&history, "main", &gaps(&[&both, &december]), &[]).iter().map(|r| r.latest).collect::<Vec<_>>(), vec![false]);
        // Nor is there a gap after the report of now, nor after one of all of its month.
        assert!(gaps(&[&both]).is_empty());
        assert!(gaps(&[&Report { complete: true, ..both.clone() }, &december]).is_empty());
    }

    #[test]
    fn failing_is_red_only_if_failing_on_the_latest_runs_or_often() {
        // How the list goes, and each commit, and each job of each, of a branch whose commits
        // had these runs, as of `now`.
        // Of a report made at `generated`, and whose first commit's Build is still queued.
        let listed_queued = |commits: &[&[Run]], known: Known, now: &str, generated: &str| {
            let (mut main, runs) = branch(commits);
            main.generated = generated.to_string();
            main.branches.get_mut("main").unwrap().history.iter_mut().filter(|c| c.sha == "c0").for_each(|c| c.queued = vec!["Build".into()]);
            let runs: Vec<&TestRun> = runs.iter().collect();
            let history = crusti_sdk::model::history_of(&[&main], "main");
            let list = List::failing(&crate::failing_commits(&history, now, None, 24, &[]), "main", 24, now, None, Some(&runs), known, &[]);
            let items = list.items.iter().map(|item| (item.title.clone(), item.failed, item.notes.iter().map(|note| note.failed).collect::<Vec<_>>())).collect::<Vec<_>>();
            (list.status, list.why, items)
        };
        let listed = |commits: &[&[Run]], known: Known, now: &str| {
            let (main, runs) = branch(commits);
            let runs: Vec<&TestRun> = runs.iter().collect();
            let history = crusti_sdk::model::history_of(&[&main], "main");
            let repeats = as_of(repeated(&history, "main", &[], &runs), now, &runs);
            let list = List::failing(&crate::failing_commits(&history, now, None, 24, &repeats), "main", 24, now, None, Some(&runs), known, &repeats);
            let items = list.items.iter().map(|item| (item.title.clone(), item.failed, item.notes.iter().map(|note| note.failed).collect::<Vec<_>>())).collect::<Vec<_>>();
            (list.status, list.why, items)
        };
        let (red, tests, once) = ((Status::Overdue, REPEATED), (Status::Overdue, TESTS_FAILED), (Status::Soon, ONCE));
        let item = |sha: &str, failed: (Status, &'static str)| (sha.to_string(), Some(failed), vec![Some(failed)]);
        // Failing on the latest runs: red, of each run, and of all.
        let failing = listed(&[&[failed(3, &["compile"])], &[failed(2, &["compile"])], &[failed(1, &["lint"])]], Known::Complete, NOW);
        assert_eq!(failing, (Status::Overdue, FAILING_LATEST, vec![item("c0", red), item("c1", red), item("c2", once)]));
        // Failed twice in a row, then fixed: red, of each run, but not of all.
        let fixed = listed(&[&[passed(4)], &[tested(3, &["compile"], &[("compile", "//a")])], &[tested(2, &["compile"], &[("compile", "//a")])]], Known::Complete, NOW);
        assert_eq!(fixed, (Status::Soon, FAILED_EARLIER, vec![item("c1", red), item("c2", red)]));
        // More than 3 commits failed, though nothing failed twice in a row. That much flakiness
        // makes the list red, unless some of the reports are missing.
        let often = [&[failed(7, &["a"])][..], &[passed(6)], &[failed(5, &["b"])], &[failed(4, &["c"])], &[passed(3)], &[failed(2, &["d"])], &[passed(1)]];
        let many = listed(&often, Known::Complete, NOW);
        assert_eq!((many.0, many.1), (Status::Overdue, FAILED_OFTEN));
        assert!(FAILED_OFTEN.ends_with(&format!("more than {FAILED_COMMITS} commits")));
        assert_eq!(listed(&often[1..], Known::Complete, NOW).1, FAILED_EARLIER);
        let waiting = listed(&often, Known::Waiting, NOW);
        assert_eq!((waiting.0, waiting.1), (Status::Soon, FAILED_EARLIER));
        // What timed out, or failed and then passed, counts, as it failed; what was cancelled not.
        let timed_out = Run { tries: &["timed_out"], ..failed(7, &["a"]) };
        let rerun = Run { tries: &["failure", "success"], ..failed(7, &["a"]) };
        let cancelled = Run { tries: &["cancelled"], ..passed(7) };
        for (first, why) in [(timed_out, FAILED_OFTEN), (rerun, FAILED_OFTEN), (cancelled, FAILED_EARLIER)] {
            let first = [first];
            let commits = [&first[..], often[1], often[2], often[3], often[4], often[5], often[6]];
            assert_eq!(listed(&commits, Known::Complete, NOW).1, why);
        }
        // Failed once: orange, unless tests failed in it, as a test which failed is to be looked
        // at, though it may be flaky; and not of all, either way.
        assert_eq!(listed(&[&[passed(2)], &[failed(1, &["build"])]], Known::Complete, NOW), (Status::Soon, FAILED_EARLIER, vec![item("c1", once)]));
        let flaky = listed(&[&[passed(3)], &[tested(2, &["compile"], &[("compile", "//a")])], &[passed(1)]], Known::Complete, NOW);
        assert_eq!(flaky, (Status::Soon, FAILED_EARLIER, vec![item("c1", tests)]));
        // Failing on the latest runs, whatever tests failed in each.
        let other = listed(&[&[tested(2, &["compile"], &[("compile", "//a")])], &[tested(1, &["compile"], &[("compile", "//b")])]], Known::Complete, NOW);
        assert_eq!(other, (Status::Overdue, FAILING_LATEST, vec![item("c0", red), item("c1", red)]));
        // A run which timed out is listed, and said, as one which failed.
        let timed_out = listed(&[&[Run { tries: &["timed_out"], ..failed(2, &["build"]) }], &[passed(1)]], Known::Complete, NOW);
        assert_eq!(timed_out, (Status::Soon, FAILED_EARLIER, vec![item("c0", once)]));
        // What was only cancelled has not passed either, so the list is orange of it, until it is
        // run again on its commit and passes.
        let cancelled = listed(&[&[Run { tries: &["cancelled"], ..passed(2) }], &[passed(1)]], Known::Complete, NOW);
        assert_eq!(cancelled, (Status::Soon, CANCELLED_UNPASSED, vec![item("c0", (Status::Soon, CANCELLED))]));
        let passed_since = listed(&[&[Run { tries: &["cancelled", "success"], ..passed(2) }], &[passed(1)]], Known::Complete, NOW);
        assert_eq!((passed_since.0, passed_since.1), (Status::Clear, "Nothing failing"));
        // What is still queued, six hours after its commit, as of when the report was made, did
        // not start, so is orange until it is run again; but not before then, nor if it is going,
        // nor if something was cancelled, which is said first.
        let (at, later) = ("2026-12-07T17:00:00Z", "2026-12-08T00:00:00Z");
        let pending = [Run { tries: &["pending"], ..passed(2) }];
        let stuck = listed_queued(&[&pending, &[passed(1)]], Known::Complete, later, at);
        assert_eq!(stuck, (Status::Soon, UNSTARTED, vec![item("c0", (Status::Soon, DID_NOT_START))]));
        let made_before = listed_queued(&[&pending, &[passed(1)]], Known::Complete, later, "2026-12-07T16:59:59Z");
        assert_eq!((made_before.0, made_before.1), (Status::Clear, "Nothing failing"));
        // The report was made before then and not again, because nothing changed. The task lists
        // were made later, so the run was still queued then, and did not start.
        let heard_since = |heard: Option<&str>| {
            let (mut main, _) = branch(&[&pending, &[passed(1)]]);
            main.generated = "2026-12-07T16:59:59Z".to_string();
            main.until = "2027-01-01T00:00:00Z".to_string();
            main.branches.get_mut("main").unwrap().history.iter_mut().filter(|c| c.sha == "c0").for_each(|c| c.queued = vec!["Build".into()]);
            let history = crusti_sdk::model::history_of(&[&main], "main");
            let list = List::failing(&failing_commits(&history, later, heard, 24, &[]), "main", 24, later, heard, None, Known::Complete, &[]);
            (list.status, list.why)
        };
        assert_eq!(heard_since(Some(at)), (Status::Soon, UNSTARTED));
        assert_eq!(heard_since(Some("2026-12-07T16:59:59Z")), (Status::Clear, "Nothing failing"));
        assert_eq!(heard_since(None), (Status::Clear, "Nothing failing"));
        // A report that says when it was made in a way that cannot be read says nothing of what
        // is queued. One that does not say at all is judged as of now.
        let unreadable = listed_queued(&[&pending, &[passed(1)]], Known::Complete, later, "2026-12-07 17:00");
        assert_eq!((unreadable.0, unreadable.1), (Status::Clear, "Nothing failing"));
        let unsaid = listed_queued(&[&pending, &[passed(1)]], Known::Complete, later, "");
        assert_eq!((unsaid.0, unsaid.1), (Status::Soon, UNSTARTED));
        let not_yet = listed_queued(&[&pending, &[passed(1)]], Known::Complete, "2026-12-07T16:59:59Z", later);
        assert_eq!((not_yet.0, not_yet.1), (Status::Clear, "Nothing failing"));
        let going = listed(&[&pending, &[passed(1)]], Known::Complete, later);
        assert_eq!((going.0, going.1), (Status::Clear, "Nothing failing"));
        let both = listed_queued(&[&pending, &[Run { tries: &["cancelled"], ..passed(1) }]], Known::Complete, later, at);
        assert_eq!((both.0, both.1), (Status::Soon, CANCELLED_UNPASSED));
        // What failed is said before what was cancelled.
        let both = listed(&[&[Run { tries: &["cancelled"], ..passed(3) }], &[failed(2, &["build"])], &[passed(1)]], Known::Complete, NOW);
        assert_eq!((both.0, both.1), (Status::Soon, FAILED_EARLIER));
        // Of each job on its own.
        let jobs = listed(&[&[failed(3, &["compile", "lint"])], &[failed(2, &["compile"])]], Known::Complete, NOW);
        assert_eq!(jobs.2[0], ("c0".to_string(), Some(red), vec![Some(red), Some(once)]));
        // Clear, if nothing failed.
        assert_eq!(listed(&[&[passed(1)]], Known::Complete, NOW), (Status::Clear, "Nothing failing", vec![]));
        // What is failing is listed, and red, whenever it was, and what is not, only of the last
        // hours.
        let later = "2026-12-09T12:00:00Z";
        let old = listed(&[&[failed(3, &["compile"])], &[failed(2, &["compile"])], &[failed(1, &["lint"])]], Known::Complete, later);
        assert_eq!(old, (Status::Overdue, FAILING_LATEST, vec![item("c0", red), item("c1", red)]));
        assert_eq!(listed(&[&[passed(3)], &[failed(2, &["compile"])], &[failed(1, &["compile"])]], Known::Complete, later), (Status::Clear, "Nothing failing", vec![]));
        // Nor red, if the workflow has not run for a while, as it may have been renamed, or
        // removed, though each run is still marked as it failed twice.
        let gone = "2026-12-14T11:00:01Z";
        let failing = listed(&[&[failed(3, &["compile"])], &[failed(2, &["compile"])]], Known::Complete, "2026-12-14T11:00:00Z");
        assert_eq!(failing.0, Status::Overdue);
        let stopped = listed(&[&[failed(3, &["compile"])], &[failed(2, &["compile"])]], Known::Complete, gone);
        assert_eq!(stopped, (Status::Clear, "Nothing failing", vec![]));
        let (main, _) = branch(&[&[failed(3, &["compile"])], &[failed(2, &["compile"])]]);
        let history = crusti_sdk::model::history_of(&[&main], "main");
        let repeats = as_of(repeated(&history, "main", &[], &[]), gone, &[]);
        assert_eq!((repeats.len(), repeats[0].latest, repeats[0].at.as_str()), (1, false, "2026-12-07T11:00:00Z"));
        // As of when the run was made, if its test results say, as an old commit may be run
        // again, each night; and as of its commit if not.
        let made = |run_id: &str, created_at: &str| TestRun { run_id: run_id.into(), created_at: created_at.into(), ..TestRun::default() };
        let (tonight, other, unsaid) = (made("3", "2026-12-13T23:00:00Z"), made("2", "2026-12-13T23:00:00Z"), made("3", ""));
        assert!(as_of(repeated(&history, "main", &[], &[]), gone, &[&tonight])[0].latest);
        assert!(!as_of(repeated(&history, "main", &[], &[]), gone, &[&other])[0].latest);
        assert!(!as_of(repeated(&history, "main", &[], &[]), gone, &[&unsaid])[0].latest);
        assert!(!as_of(repeated(&history, "main", &[], &[]), "2026-12-21T00:00:00Z", &[&tonight])[0].latest);
        // Of which the test results are those of the months of the days before.
        assert_eq!(ran_months("2026-12-03T12:00:00Z"), vec!["2026-11", "2026-12"]);
        assert_eq!(ran_months("2026-12-20T12:00:00Z"), vec!["2026-12"]);
        let rows = List::failing(&history, "main", 24, NOW, None, Some(&[]), Known::Complete, &repeats);
        assert_eq!((rows.status, rows.items[0].failed), (Status::Soon, Some(red)));
        // Each commit listed whose test results could not all be had says so.
        let mut some = rows.clone();
        some.untested(&["c1".to_string()]);
        let said = |list: &List| list.items.iter().map(|item| item.notes.last().and_then(|note| note.aside.as_deref()) == Some(UNTESTED)).collect::<Vec<_>>();
        assert_eq!(said(&some), vec![false, true]);
        let mut none = rows.clone();
        none.untested(&[]);
        assert_eq!(none, rows);
        // Nor red, if not all of what it is of is known, as some test results were not had,
        // though each run is still marked as it is known to have failed.
        let partly = crate::known(crate::Source::TestResults, crate::Had::Failed, true);
        let unsure = listed(&[&[failed(2, &["compile"])], &[failed(1, &["compile"])]], partly, NOW);
        assert_eq!(unsure, (Status::Soon, partly.said().unwrap(), vec![item("c0", red), item("c1", red)]));
    }

    #[test]
    fn test_results_are_of_the_months_of_the_commits_listed() {
        let (november, _) = reported("2026-12-01T00:10:00Z", "2026-11-30", 23, &[("old", &[failed(1, &["compile"])])]);
        let (december, _) = reported("2026-12-07T12:00:00Z", "2026-12-07", 11, &[("new", &[failed(2, &["compile"])])]);
        let history = crusti_sdk::model::history_of(&[&november, &december], "main");
        let now = "2026-12-07T12:00:00Z";
        // Of each commit's month, and the next, if it has come, as runs are kept by when they
        // were made, but those of the last hours, which are had otherwise.
        assert_eq!(test_months(&history, now, &[]), vec!["2026-11", "2026-12"]);
        assert_eq!(test_months(&history, now, &["2026-12".to_string()]), vec!["2026-11"]);
        assert_eq!(test_months(&history[..1], now, &[]), vec!["2026-12"]);
        // Not until all are had, or known not to be; then those of which any month was not.
        let had = |months: &[(&str, Option<bool>)]| months.iter().map(|(month, had)| (month.to_string(), *had)).collect::<Vec<_>>();
        assert_eq!(untested(&history, now, &had(&[("2026-11", None), ("2026-12", Some(true))])), None);
        assert_eq!(untested(&history, now, &had(&[("2026-11", Some(true)), ("2026-12", Some(true))])), Some(vec![]));
        assert_eq!(untested(&history, now, &had(&[("2026-11", Some(false))])), Some(vec!["old".to_string()]));
        assert_eq!(untested(&history, now, &had(&[("2026-12", Some(false))])), Some(vec!["new".to_string(), "old".to_string()]));
    }

    #[test]
    fn oncall_is_as_the_worst_of_what_is_waiting_and_of_what_is_failing_only_if_red() {
        let list = |key: &'static str, status: Status| List { key, status, ..Tasks::default().lists(NOW).remove(0) };
        let all = |waiting: Status, failing: Status| overall(&[list("unassigned", Status::Clear), list("triage", waiting), list(FAILING, failing)], NOW);
        assert_eq!(all(Status::Clear, Status::Clear), Status::Clear);
        assert_eq!(all(Status::Soon, Status::Clear), Status::Soon);
        assert_eq!(all(Status::Overdue, Status::Clear), Status::Overdue);
        // What failed only once is no part of it.
        assert_eq!(all(Status::Clear, Status::Soon), Status::Clear);
        assert_eq!(all(Status::Soon, Status::Soon), Status::Soon);
        // What is failing makes it red.
        assert_eq!(all(Status::Clear, Status::Overdue), Status::Overdue);
        assert_eq!(all(Status::Soon, Status::Overdue), Status::Overdue);
        assert_eq!(overall(&[], NOW), Status::Clear);
        // Of what is failing, in the header, only if all it is of is known: else it is as the
        // rest are.
        let lists = |waiting: Status, failing: Status| [list("triage", waiting), list(FAILING, failing)];
        let missing = crate::known(crate::Source::Report, crate::Had::Failed, true);
        assert_eq!(oncall_status(&lists(Status::Soon, Status::Clear), Known::Complete, NOW), Status::Soon);
        assert_eq!(oncall_status(&lists(Status::Clear, Status::Overdue), Known::Complete, NOW), Status::Overdue);
        assert_eq!(oncall_status(&lists(Status::Clear, Status::Overdue), missing, NOW), Status::Clear);
        assert_eq!(oncall_status(&lists(Status::Soon, Status::Soon), missing, NOW), Status::Soon);
        assert_eq!(oncall_status(&lists(Status::Overdue, Status::Soon), missing, NOW), Status::Overdue);
        assert_eq!(oncall_status(&[list("triage", Status::Clear)], Known::Waiting, NOW), Status::Clear);
        // As what is waiting is shown on the page, whether it was had or not.
        let mut all = Tasks::unknown(NOW, "The task lists aren't there, so what's waiting isn't known.");
        all.push(list(FAILING, Status::Clear));
        assert_eq!(oncall_status(&all, Known::Complete, NOW), Status::Overdue);
        assert_eq!(Status::Overdue.oncall_said(), "something is overdue");
        assert_eq!([Status::Clear, Status::Soon, Status::Overdue].map(Status::text_class), ["clear", "soon", "overdue"]);
        // At a weekend (UTC) what has waited too long makes it amber at most. Only what is
        // failing, or a list that is not known, makes it red then.
        let waited = |status: Status| List { why: if status == Status::Overdue { WAITED_A_DAY.0 } else { "Nothing has waited a day yet" }, ..list("triage", status) };
        let on = |now: &str, waiting: Status, failing: Status| overall(&[waited(waiting), list(FAILING, failing)], now);
        for saturday_or_sunday in ["2026-12-12T00:00:00Z", "2026-12-12T12:00:00Z", "2026-12-13T23:59:59Z"] {
            assert!(weekend(saturday_or_sunday), "{saturday_or_sunday}");
            assert_eq!(on(saturday_or_sunday, Status::Overdue, Status::Clear), Status::Soon);
            assert_eq!(on(saturday_or_sunday, Status::Overdue, Status::Soon), Status::Soon);
            assert_eq!(on(saturday_or_sunday, Status::Clear, Status::Clear), Status::Clear);
            assert_eq!(on(saturday_or_sunday, Status::Clear, Status::Overdue), Status::Overdue);
            assert_eq!(on(saturday_or_sunday, Status::Overdue, Status::Overdue), Status::Overdue);
        }
        for weekday in ["2026-12-11T23:59:59Z", "2026-12-14T00:00:00Z", NOW] {
            assert!(!weekend(weekday), "{weekday}");
            assert_eq!(on(weekday, Status::Overdue, Status::Clear), Status::Overdue);
        }
        assert!(!weekend("soon"));
        // The lists keep their own colours.
        let lists = [waited(Status::Overdue)];
        assert_eq!(overall(&lists, "2026-12-12T12:00:00Z"), Status::Soon);
        assert_eq!(lists[0].status, Status::Overdue);
        // A list that is red because it is not known stays red at a weekend: the lists could
        // not be had, are out of date, or GitHub did not return all of one.
        let saturday = "2026-12-12T12:00:00Z";
        let unknown = Tasks::unknown(saturday, "The task lists aren't there, so what's waiting isn't known.");
        assert_eq!(overall(&unknown, saturday), Status::Overdue);
        let stale = crate::known(crate::Source::Tasks, crate::Had::Partial, true);
        assert_eq!(overall(&as_known(Tasks::default().lists(saturday), stale), saturday), Status::Overdue);
        let partial = Tasks { partial: vec!["triage".into()], ..Tasks::default() };
        let lists = partial.lists(saturday);
        assert!(lists.iter().any(|list| list.why == PARTIAL));
        assert_eq!(overall(&lists, saturday), Status::Overdue);
        // So does one that is out of date or partial, though it has items that waited too long.
        let waited_long = tasks().lists(saturday);
        assert!(waited_long.iter().any(|list| list.waited_too_long()));
        assert_eq!(overall(&waited_long, saturday), Status::Soon);
        assert_eq!(overall(&as_known(tasks().lists(saturday), stale), saturday), Status::Overdue);
        let keys: Vec<String> = waited_long.iter().filter(|list| list.waited_too_long()).map(|list| list.key.to_string()).collect();
        let partly = Tasks { partial: keys, ..tasks() };
        assert_eq!(overall(&partly.lists(saturday), saturday), Status::Overdue);
    }
}
