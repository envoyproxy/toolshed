//! What whoever is on-call has to do, as the page shows it: a list of each, one at a time, of
//! what is in `oncall/tasks.json`, and of the commits of the default branch which were not
//! green lately, from the reports.

use super::{Decision, Deploy, Issue, Known, Pull, Tasks, Viewed, is_branch, viewed_key};
use crate::model::{Commit, Report, TestRun, age_since, failed_without_tests, failure_of, job_label, job_labels, runs_of_commit, seconds_of};
use crate::route::Route;
use std::collections::{BTreeMap, BTreeSet};

/// How many of the tests which failed of a commit are named.
pub const NAMED_TESTS: usize = 5;

/// How long something may wait before it is overdue, in hours.
pub const OVERDUE_HOURS: i64 = 24;

/// How a list is going, which its chip is shaded by.
#[derive(Clone, Copy, Debug, PartialEq)]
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
    pub tests: Vec<Note>,
    pub more: usize,
}

impl Note {
    fn linked(text: String, href: Option<String>) -> Note {
        Note { text, href, ..Note::default() }
    }

    /// How many of the tests under it failed, as it is said, if any did.
    pub fn failed(&self) -> Option<String> {
        match self.tests.len() + self.more {
            0 => None,
            1 => Some("1 test failed".into()),
            n => Some(format!("{n} tests failed")),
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

/// How long something has waited, as its age is shaded, in the shades of the chips, so that the
/// two say the same: as a list which can wait, if it is less than a day, and as one which cannot,
/// if it is more, and more so, in steps, so that each is told from the next, to three days, to
/// five, and after that. The step is that of `td.waited-<step>`.
#[derive(Clone, Debug, PartialEq)]
pub struct Waited {
    pub overdue: bool,
    pub step: usize,
    pub why: &'static str,
}

impl Waited {
    /// Up to how many hours old each step is, and what it is said to be, and of the last.
    const STEPS: [(i64, &'static str); 3] = [(OVERDUE_HOURS, "Waiting less than a day"), (3 * 24, "Waiting 1–3 days"), (5 * 24, "Waiting 3–5 days")];
    const LONGEST: &'static str = "Waiting 5 days or more";

    pub fn of(since: &str, now: &str) -> Option<Waited> {
        let seconds = seconds_of(now)? - seconds_of(since)?;
        let step = Waited::STEPS.iter().position(|(hours, _)| seconds < hours * 3_600).unwrap_or(Waited::STEPS.len());
        let why = Waited::STEPS.get(step).map_or(Waited::LONGEST, |(_, why)| why);
        Some(Waited { overdue: seconds >= OVERDUE_HOURS * 3_600, step, why })
    }

    /// The class of its shade.
    pub fn class(&self) -> String {
        format!("waited-{}", self.step)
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
    /// Of a commit which failed, how, as the chip of its list says, and as it is said.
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
    /// Of a pull request, how many comments there are, and how its review is going, if that is
    /// known.
    pub comments: Option<u32>,
    pub review: Option<ReviewSaid>,
    pub notes: Vec<Note>,
    /// When it has been waiting since, or when it was.
    pub since: String,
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
        self.failed.is_none().then(|| Waited::of(&self.since, now)).flatten()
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
}

/// Which of the columns of a list any of it has anything in, which are those that are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Columns {
    pub author: bool,
    pub assignees: bool,
    pub comments: bool,
    pub review: bool,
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
            notes: any(|i| !i.notes.is_empty()),
        }
    }

    /// The commits of a branch which were not green, as `not_green_since` finds them, of the
    /// last `hours`. They are overdue unless each of them failed only in runs all of whose tests
    /// passed, as `failed_without_tests` says, as otherwise tests failed, or it is not known
    /// that they did not: `runs` are the test results there are, if they are fetched.
    /// What is `known` is as the reports, and test results, were had: if not all of them were,
    /// what failed may be more than they have, so it is never shown as clear, or orange.
    pub fn failing(commits: &[(&Report, &Commit)], branch: &str, hours: u32, runs: Option<&[&TestRun]>, known: Known) -> List {
        // That tests of the commit may have failed: unless all the runs of its workflows which
        // were not green passed all their tests, and none of its runs, of whichever workflow,
        // even one the report does not have, has results which are not all there, or does not
        // say how many tests ran, as it may have failed of tests not known of.
        let tests_failed = |commit: &Commit| {
            let Some(runs) = runs else { return true };
            let mine = runs_of_commit(runs.iter().copied(), branch, &commit.sha);
            let without = failed_without_tests(commit, &mine);
            mine.iter().any(|run| run.incomplete || run.tests.is_none()) || commit.not_green_workflows().iter().any(|(workflow, _, _)| !without.iter().any(|w| w == workflow))
        };
        // The tests which failed of each commit, and how many of the commits each failed of.
        let failed: Vec<Vec<FailedTest>> = commits.iter().map(|(_, commit)| failed_tests(runs, branch, commit)).collect();
        let mut of_commits: BTreeMap<&str, usize> = BTreeMap::new();
        for tests in &failed {
            let targets: BTreeSet<&str> = tests.iter().map(|test| test.target.as_str()).collect();
            for target in targets {
                *of_commits.entry(target).or_default() += 1;
            }
        }
        // Of each: red if any of its tests are known to have failed, of whichever run, or may
        // have, as their results are not in, or as what is known is not all there is; and
        // orange only if all that is known is that else failed. All are as the worst of them,
        // as their chip is, so the two say the same.
        // That tests failed of any run of it, as its summary says, though none are named.
        let counted = |commit: &Commit| {
            let runs = runs_of_commit(runs.unwrap_or_default().iter().copied(), branch, &commit.sha);
            runs.iter().any(|run| run.tests.as_ref().is_some_and(|tests| tests.failed > 0))
        };
        let how = |commit: &Commit, failed: &[FailedTest]| {
            if !failed.is_empty() || counted(commit) {
                (Status::Overdue, "Tests failed")
            } else if tests_failed(commit) {
                (Status::Overdue, "Tests failed, or their results aren't in yet")
            } else if let Some(said) = known.said().filter(|_| !known.may_be_clear()) {
                (Status::Overdue, said)
            } else {
                (Status::Soon, "Failed (no test failures)")
            }
        };
        let hows: Vec<(Status, &'static str)> = commits.iter().zip(&failed).map(|((_, commit), failed)| how(commit, failed)).collect();
        let worst = hows.iter().find(|how| how.1 == "Tests failed").or_else(|| hows.iter().find(|(status, _)| *status == Status::Overdue));
        let (status, why) = match worst {
            Some(worst) => *worst,
            None if !hows.is_empty() => (Status::Soon, "Something failed, but no tests did"),
            None => match known.said().filter(|_| !known.may_be_clear()) {
                Some(said) => (Status::Overdue, said),
                None => (Status::Clear, "Nothing failing"),
            },
        };
        let item = |((report, commit), failed): (&(&Report, &Commit), &Vec<FailedTest>)| {
            let github = report.github();
            let failures = report.branches.get(branch).map(|b| b.failures.as_slice()).unwrap_or_default();
            // Each workflow which was not green, under a heading of each of its jobs which
            // failed, or of itself if they are not known, linked to the run it is of; and under
            // each, the tests which failed in that job, of that run, and no other, linked to their
            // pages, with whether each failed of other commits too, as it may be flaky. Then the
            // tests of any other run, or job, each under a heading of its own, linked to its run.
            let mut notes: Vec<Note> = Vec::new();
            let mut placed: Vec<&FailedTest> = Vec::new();
            for (workflow, worst, passed) in commit.not_green_workflows() {
                let aside = match (worst, passed) {
                    ("cancelled", true) => Some("cancelled, then passed"),
                    ("cancelled", false) => Some("cancelled"),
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
                    _ => commit.worst_run(workflow).or_else(|| failure.map(|f| f.run_id.clone())),
                };
                let href = run_id.as_deref().and_then(|id| github.run(id));
                let of_run = |test: &&FailedTest| test.workflow == workflow && run_id.as_deref() == Some(test.run.as_str());
                let labels: Vec<Option<&String>> = if jobs.is_empty() { vec![None] } else { jobs.iter().map(Some).collect() };
                for (n, label) in labels.into_iter().enumerate() {
                    let text = label.map_or_else(|| workflow.to_string(), |label| format!("{workflow}: {label}"));
                    let under: Vec<&FailedTest> = failed.iter().filter(of_run).filter(|test| label.is_none_or(|label| &test.job == label)).collect();
                    let (tests, more) = named(&under, &of_commits);
                    notes.push(Note { text, href: href.clone(), aside: aside.filter(|_| n == 0).map(String::from), tests, more, ..Note::default() });
                    placed.extend(under);
                }
            }
            let mut others: Vec<&FailedTest> = failed.iter().filter(|test| !placed.contains(test)).collect();
            others.sort_by(|a, b| (&a.workflow, &a.job, run_order(&a.run), &a.target).cmp(&(&b.workflow, &b.job, run_order(&b.run), &b.target)));
            for group in others.chunk_by(|a, b| (&a.workflow, &a.job, &a.run) == (&b.workflow, &b.job, &b.run)) {
                let test = group[0];
                let text = if test.job.is_empty() { test.workflow.clone() } else { format!("{}: {}", test.workflow, test.job) };
                let (tests, more) = named(group, &of_commits);
                notes.push(Note { tests, more, ..Note::linked(text, github.run(&test.run)) });
            }
            // As many as failed of each run, as its summary has it, as only so many are listed:
            // those not, under its heading, if it has one, and else under one of their own.
            for run in runs_of_commit(runs.unwrap_or_default().iter().copied(), branch, &commit.sha) {
                // Of each job, as the summary counts them.
                let listed = run.failed.iter().map(|failure| (failure.job.as_str(), failure.target.as_str())).collect::<BTreeSet<_>>().len();
                let Some(unlisted) = run.tests.as_ref().map(|tests| (tests.failed as usize).saturating_sub(listed)).filter(|n| *n > 0) else { continue };
                let href = github.run(&run.run_id);
                let mut of_run = notes.iter_mut().filter(|note| note.href.is_some() && note.href == href);
                match (of_run.next(), of_run.next()) {
                    (Some(heading), None) => heading.more += unlisted,
                    _ => notes.push(Note { more: unlisted, ..Note::linked(format!("{}: other jobs", run.workflow), href) }),
                }
            }
            Item {
                href: Some(github.commit(&commit.sha)),
                sha: Some(commit.sha.clone()),
                failed: Some(how(commit, failed)),
                title: titled(&commit.title, commit.short()),
                notes,
                since: commit.date.clone(),
                ..Item::default()
            }
        };
        List {
            key: "failing",
            short: format!("Failing on {branch}"),
            name: format!("Failing on {branch}"),
            about: format!("Commits from the last {hours} hours with a failed or cancelled workflow."),
            heed: None,
            each: "Commit",
            notes: "What failed",
            since: "Since committed",
            items: commits.iter().zip(&failed).map(item).collect(),
            status,
            why,
            unknown: false,
        }
    }
}

/// A test which failed, of the workflow and job, as it is labelled, it failed in, and the run.
#[derive(Clone, Debug, PartialEq, PartialOrd, Eq, Ord)]
struct FailedTest {
    workflow: String,
    job: String,
    target: String,
    run: String,
    log: Option<String>,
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
                target: failure.target,
                run: id.clone(),
                log: failure.log,
            })
        })
        .collect();
    // Of each, once of each run it failed of, as each run's are shown under its own heading,
    // and counted as its summary counts them.
    tests.sort_by(|a, b| (&a.workflow, &a.job, &a.target).cmp(&(&b.workflow, &b.job, &b.target)).then_with(|| run_order(&b.run).cmp(&run_order(&a.run))));
    tests.dedup_by(|a, b| (&a.workflow, &a.job, &a.target, &a.run) == (&b.workflow, &b.job, &b.target, &b.run));
    tests
}

/// The order of runs, by their ids, as numbers where they are.
fn run_order(id: &str) -> (u64, &str) {
    (id.parse().unwrap_or(0), id)
}

/// The tests which failed of a job, once each, of which only so many are named, linked to their
/// logs, if they are known, else to their pages, with how many other commits each failed on, if
/// any; and how many more there are.
fn named(tests: &[&FailedTest], of_commits: &BTreeMap<&str, usize>) -> (Vec<Note>, usize) {
    let mut targets: BTreeMap<&str, Option<&str>> = BTreeMap::new();
    for test in tests {
        let log = targets.entry(test.target.as_str()).or_default();
        *log = log.or(test.log.as_deref());
    }
    let named = targets.iter().take(NAMED_TESTS).map(|(&target, &log)| {
        let aside = match of_commits.get(target).map_or(0, |n| n.saturating_sub(1)) {
            0 => None,
            1 => Some("also failed on 1 other commit".to_string()),
            n => Some(format!("also failed on {n} other commits")),
        };
        let (href, title) = match log {
            Some(log) => (log.to_string(), format!("Test log: {target}")),
            None => (Route::Test { target: target.to_string() }.href(), format!("Test page: {target}")),
        };
        Note { aside, title: Some(title), ..Note::linked(target.to_string(), Some(href)) }
    });
    (named.collect(), targets.len().saturating_sub(NAMED_TESTS))
}

/// The lists, as what they are of is `known`: if it is not all known, or is as it was, none
/// which is empty is shown as clear, and why is said of it.
pub fn as_known(lists: Vec<List>, known: Known) -> Vec<List> {
    let Some(said) = known.said().filter(|_| !known.may_be_clear()) else { return lists };
    let unclear = |list: List| if list.status == Status::Clear { List { status: Status::Overdue, why: said, ..list } } else { list };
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

/// How a list of what is waiting is going, as of `now`: overdue if any of it has waited more than
/// `OVERDUE_HOURS`.
fn waiting(items: &[Item], now: &str) -> (Status, &'static str) {
    let overdue = |item: &Item| item.waited(now).is_none_or(|waited| waited.overdue);
    if items.is_empty() {
        (Status::Clear, "Nothing to do")
    } else if items.iter().any(overdue) {
        (Status::Overdue, "Something has waited more than a day")
    } else {
        (Status::Soon, "Nothing has waited a day yet")
    }
}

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
        let list = |key, (short, name, about, heed): (&str, &str, &str, Option<&'static str>), (each, notes), since, items: Vec<Item>| {
            let (status, why) = match waiting(&items, now) {
                (Status::Clear, _) if self.partial.iter().any(|partial| partial == key) => (Status::Overdue, PARTIAL),
                waited => waited,
            };
            List { key, short: short.into(), name: name.into(), about: about.into(), heed, each, notes, since, items, status, why, unknown: false }
        };
        vec![
            list(
                "unassigned",
                ("Unassigned", "Unassigned pull requests", "No maintainer assigned.", None),
                ("Pull request", ""),
                "Since last update",
                self.unassigned.iter().map(pull).collect(),
            ),
            list(
                "stalled",
                ("Stalled", "Stalled pull requests", "Review overdue.", None),
                ("Pull request", ""),
                "Since last update",
                self.stalled.iter().map(pull).collect(),
            ),
            list(
                "triage",
                ("Triage", "Issues to triage", "Need labels and the right people pinged.", None),
                ("Issue", ""),
                "Since opened",
                self.triage.iter().map(issue).collect(),
            ),
            list(
                "deploys",
                ("CI approval needed", "Pull requests needing CI approval", "Pull requests from new contributors whose CI is waiting for approval.", Some("Check the code before approving.")),
                ("Pull request", "CI"),
                "Since waiting",
                self.deploys.iter().map(deploy).collect(),
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{not_green_since, tests::report};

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
        assert_ne!(crate::model::fingerprint(&was), crate::model::fingerprint(&now));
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
        // Said and shaded, as it is waiting.
        let (aged, waited) = run.aged(NOW);
        assert_eq!((aged.as_str(), waited.map(|w| w.class())), ("1d 3h", Some("waited-1".to_string())));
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
        let stale = crate::model::known(crate::model::Source::Tasks, crate::model::Had::Partial, true);
        let was = as_known(tasks().lists(NOW), stale);
        let fresh = tasks().lists(NOW);
        assert_eq!((fresh[1].status, was[1].status, was[1].why, was[1].empty()), (Status::Clear, Status::Overdue, stale.said().unwrap(), stale.said().unwrap()));
        assert_eq!((&was[0], was[1].items.len()), (&fresh[0], 0));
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
        assert_eq!(tasks().had(), crate::model::Had::Loaded);
        let lists = r#""unassigned": [], "stalled": [], "triage": [], "deploys": []"#;
        let empty: Tasks = serde_json::from_str(&format!("{{{lists}}}")).unwrap();
        assert_eq!(empty.had(), crate::model::Had::Unreadable);
        // Nor if any of the lists is not there, as it may be named otherwise, rather than empty.
        let at = r#""generated": "2026-12-07T12:00:00Z""#;
        let all: Tasks = serde_json::from_str(&format!("{{{at}, {lists}}}")).unwrap();
        assert_eq!(all.had(), crate::model::Had::Loaded);
        for key in ["unassigned", "stalled", "triage", "deploys"] {
            let without = format!("{{{at}, {}}}", lists.replace(&format!(r#""{key}": [], "#), "").replace(&format!(r#", "{key}": []"#), ""));
            assert!(!without.contains(key), "{without}");
            assert!(serde_json::from_str::<Tasks>(&without).is_err(), "{without}");
        }
        assert!(serde_json::from_str::<Tasks>("{}").is_err());
        assert_eq!(Tasks { generated: "yesterday".into(), ..tasks() }.had(), crate::model::Had::Unreadable);
    }

    #[test]
    fn lists_are_overdue_once_something_has_waited_a_day() {
        let lists = tasks().lists(NOW);
        let statuses: Vec<Status> = lists.iter().map(|l| l.status).collect();
        // Waiting 6 days, none, 1.5 days, and 1 day and 3 hours.
        assert_eq!(statuses, vec![Status::Overdue, Status::Clear, Status::Overdue, Status::Overdue]);
        assert_eq!(lists[0].why, "Something has waited more than a day");
        assert_eq!(lists[1].why, "Nothing to do");
        let soon = tasks().lists("2026-12-06T20:00:00Z");
        assert_eq!((soon[3].status, soon[3].why), (Status::Soon, "Nothing has waited a day yet"));
        assert_eq!(soon[2].status, Status::Soon);
        assert_eq!([Status::Clear, Status::Soon, Status::Overdue].map(Status::class), ["rate-100", "rate-80", "rate-0"]);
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
        let waited = |since: &str| Waited::of(since, NOW).map(|w| (w.overdue, w.class(), w.why));
        let is = |overdue, step: usize, why| Some((overdue, format!("waited-{step}"), why));
        assert_eq!(waited("2026-12-07T00:00:00Z"), is(false, 0, "Waiting less than a day"));
        assert_eq!(waited("2026-12-06T12:00:01Z"), is(false, 0, "Waiting less than a day"));
        assert_eq!(waited("2026-12-06T12:00:00Z"), is(true, 1, "Waiting 1–3 days"));
        assert_eq!(waited("2026-12-04T12:00:01Z"), is(true, 1, "Waiting 1–3 days"));
        assert_eq!(waited("2026-12-04T12:00:00Z"), is(true, 2, "Waiting 3–5 days"));
        assert_eq!(waited("2026-12-02T12:00:01Z"), is(true, 2, "Waiting 3–5 days"));
        assert_eq!(waited("2026-12-02T12:00:00Z"), is(true, 3, "Waiting 5 days or more"));
        assert_eq!(waited("2026-11-01T12:00:00Z"), is(true, 3, "Waiting 5 days or more"));
        assert_eq!(waited("soon"), None);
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
        let list = List::failing(&commits, "main", 24, None, Known::Complete);
        assert_eq!((list.key, list.short.as_str()), ("failing", "Failing on main"));
        let item = &list.items[0];
        assert_eq!(item.href.as_deref(), Some("https://github.com/envoyproxy/envoy/commit/abcdef0123"));
        assert_eq!((item.sha.as_deref(), item.title.as_str(), item.age(NOW).as_str()), (Some("abcdef0123"), "Broke it", "2h 0m"));
        assert_eq!(
            item.notes,
            vec![
                Note::linked("Build".into(), Some("https://github.com/envoyproxy/envoy/actions/runs/7".into())),
                Note {
                    text: "Docs".into(),
                    href: Some("https://github.com/envoyproxy/envoy/actions/runs/8".into()),
                    aside: Some("cancelled, then passed".into()),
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
        // Without the test results, it may be that tests failed.
        assert_eq!(list.status, Status::Overdue);
        // Only if all the runs which were not green are known to have passed all their tests,
        // is it that something other than tests failed.
        let run = |id: u32, failed: u32, incomplete: bool| -> TestRun {
            serde_json::from_str(&format!(
                r#"{{"run_id": {id}, "sha": "abcdef0123", "branch": "main", "incomplete": {incomplete}, "tests": {{"targets": 3, "failed": {failed}}}}}"#
            ))
            .unwrap()
        };
        let first = &commits[..1];
        let (build, docs, retried) = (run(7, 0, false), run(8, 0, false), run(9, 0, false));
        let only_build = List::failing(first, "main", 24, Some(&[&build, &docs]), Known::Complete);
        assert_eq!((only_build.status, only_build.why), (Status::Soon, "Something failed, but no tests did"));
        // Each as all are, as it is marked; and how long ago it was is not shaded, as it is not
        // waiting.
        assert_eq!(only_build.items[0].failed, Some((Status::Soon, "Failed (no test failures)")));
        assert_eq!(list.items[0].failed, Some((Status::Overdue, "Tests failed, or their results aren't in yet")));
        assert_eq!(list.items[0].aged(NOW), ("2h 0m".to_string(), None));
        let failed = run(7, 2, false);
        assert_eq!(List::failing(first, "main", 24, Some(&[&failed, &docs]), Known::Complete).status, Status::Overdue);
        // Nor if the results of a run which was not green are not there, though those of one
        // which passed after it are, or are not all there.
        assert_eq!(List::failing(first, "main", 24, Some(&[&build, &retried]), Known::Complete).status, Status::Overdue);
        assert_eq!(List::failing(first, "main", 24, Some(&[&build, &run(8, 0, true)]), Known::Complete).status, Status::Overdue);
        // Nor of a commit whose runs are not known.
        assert_eq!(List::failing(&commits, "main", 24, Some(&[&build, &docs]), Known::Complete).status, Status::Overdue);
        // Nor if any run of a workflow which was not green has results which are not all there,
        // though it is not the run which failed, and that passed all its tests.
        let newer = r#"{"run_id": 11, "workflow": "Build", "sha": "abcdef0123", "branch": "main", "incomplete": true}"#;
        let newer: TestRun = serde_json::from_str(newer).unwrap();
        let unsure = List::failing(first, "main", 24, Some(&[&build, &docs, &newer]), Known::Complete);
        let maybe = (Status::Overdue, "Tests failed, or their results aren't in yet");
        assert_eq!(((unsure.status, unsure.why), unsure.items[0].failed), (maybe, Some(maybe)));
        // Or one which does not say how many tests ran, though it is not said to be incomplete.
        let unsaid = r#"{"run_id": 11, "workflow": "Build", "sha": "abcdef0123", "branch": "main"}"#;
        let unsaid: TestRun = serde_json::from_str(unsaid).unwrap();
        let unsure = List::failing(first, "main", 24, Some(&[&build, &docs, &unsaid]), Known::Complete);
        assert_eq!(((unsure.status, unsure.why), unsure.items[0].failed), (maybe, Some(maybe)));
        // And that tests failed, if a run's summary says so, though none of them are named.
        let counted = r#"{"run_id": 11, "workflow": "Build", "sha": "abcdef0123", "branch": "main", "tests": {"targets": 3, "failed": 2}}"#;
        let counted: TestRun = serde_json::from_str(counted).unwrap();
        let failed = List::failing(first, "main", 24, Some(&[&build, &docs, &counted]), Known::Complete);
        let tests = (Status::Overdue, "Tests failed");
        assert_eq!(((failed.status, failed.why), failed.items[0].failed), (tests, Some(tests)));
        // Or of another workflow, which the report does not have.
        let other = r#"{"run_id": 12, "workflow": "Other", "sha": "abcdef0123", "branch": "main", "incomplete": true}"#;
        let other: TestRun = serde_json::from_str(other).unwrap();
        let unsure = List::failing(first, "main", 24, Some(&[&build, &docs, &other]), Known::Complete);
        assert_eq!(((unsure.status, unsure.why), unsure.items[0].failed), (maybe, Some(maybe)));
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
        let named = List::failing(&commits, "main", 24, Some(&[&first, &second]), Known::Complete);
        let said = |notes: &[Note]| -> Vec<String> {
            let said = |n: &Note| format!("{}{}", n.text, n.aside.as_ref().map(|a| format!(" ({a})")).unwrap_or_default());
            let heading = |n: &Note| -> Vec<String> {
                let tests = n.tests.iter().map(|t| format!("  {}", said(t)));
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
        assert_eq!(named.items[0].failed, Some((Status::Overdue, "Tests failed")));
        // As many as failed under each, as it is said, all of them, named or not; and none of
        // a job which had no tests fail.
        let heading = &named.items[0].notes[0];
        assert_eq!((heading.failed().as_deref(), named.items[0].notes[1].failed()), (Some("7 tests failed"), None));
        // Each linked to its log, if it is known, and else to its page, as is said over it.
        let linked = |test: &Note| (test.href.clone().unwrap_or_default(), test.title.clone().unwrap_or_default());
        assert_eq!(linked(&heading.tests[0]), ("#/test/test:t1".into(), "Test page: //test:t1".into()));
        assert_eq!(linked(&heading.tests[1]), ("https://logs.example/2".into(), "Test log: //test:t2".into()));
        // Under the job it failed in, if the job is known.
        assert_eq!(said(&named.items[1].notes), vec!["Build: compile", "  //test:t1 (also failed on 1 other commit)"]);
        let runs = |notes: &[Note]| -> Vec<String> { notes.iter().map(|n| n.href.clone().unwrap_or_default()).collect() };
        let at = |ids: &[u32]| -> Vec<String> { ids.iter().map(|id| format!("https://github.com/envoyproxy/envoy/actions/runs/{id}")).collect() };
        // Only those of the run of the heading are under it: those of another run, of a job
        // which is not the one which failed last, or of the same job, or of a workflow whose
        // jobs are not known, are under a heading of their own, linked to their own run.
        let earlier = run(1, "0123456", "lint", &["//test:t8"]);
        let named = List::failing(&commits, "main", 24, Some(&[&second, &earlier]), Known::Complete);
        let notes = &named.items[1].notes;
        assert_eq!(said(notes), vec!["Build: compile", "  //test:t1", "Build: lint", "  //test:t8"]);
        assert_eq!(runs(notes), at(&[5, 1]));
        let (now, before) = (run(5, "0123456", compile, &["//test:a"]), run(4, "0123456", compile, &["//test:b"]));
        let notes = &List::failing(&commits, "main", 24, Some(&[&now, &before]), Known::Complete).items[1].notes;
        assert_eq!(said(notes), vec!["Build: compile", "  //test:a", "Build: compile", "  //test:b"]);
        assert_eq!(runs(notes), at(&[5, 4]));
        let (now, before) = (run(7, "abcdef0", compile, &["//test:a"]), run(6, "abcdef0", compile, &["//test:b"]));
        let notes = &List::failing(&commits, "main", 24, Some(&[&now, &before]), Known::Complete).items[0].notes;
        assert_eq!(said(notes), vec!["Build", "  //test:a", "Docs (cancelled, then passed)", "Build: compile", "  //test:b"]);
        assert_eq!(runs(notes), at(&[7, 8, 6]));
        // Each of those of a run, as runs of the same job may have failed of different tests.
        let (lint, relint) = (run(3, "0123456", "lint", &["//test:a"]), run(4, "0123456", "lint", &["//test:b"]));
        let notes = &List::failing(&commits, "main", 24, Some(&[&second, &lint, &relint]), Known::Complete).items[1].notes;
        assert_eq!(said(notes), vec!["Build: compile", "  //test:t1", "Build: lint", "  //test:a", "Build: lint", "  //test:b"]);
        assert_eq!(runs(notes), at(&[5, 3, 4]));
        // A test which failed in more than one job is under each it failed in, of its run.
        let (again, rerun) = (run(5, "0123456", "lint", &["//test:t1"]), run(3, "0123456", "format", &["//test:t1"]));
        let notes = &List::failing(&commits, "main", 24, Some(&[&first, &second, &again, &rerun]), Known::Complete).items[1].notes;
        let t1 = "  //test:t1 (also failed on 1 other commit)";
        assert_eq!(said(notes), vec!["Build: compile", t1, "Build: format", t1, "Build: lint", t1]);
        assert_eq!(runs(notes), at(&[5, 3, 5]));
        assert_eq!(notes.iter().map(|n| n.failed()).collect::<Vec<_>>(), vec![Some("1 test failed".to_string()); 3]);
        // As many as failed, as the run's summary has it, though only so many are listed.
        let capped = |id: u32, job: &str, failed: u32, listed: u32| -> TestRun {
            let targets: Vec<String> = (0..listed).map(|n| format!(r#"{{"target": "//test:c{n:03}", "job": "{job}"}}"#)).collect();
            let json = format!(
                r#"{{"run_id": {id}, "sha": "0123456", "workflow": "Build", "branch": "main", "tests": {{"targets": 900, "failed": {failed}}}, "failed": [{}]}}"#,
                targets.join(",")
            );
            serde_json::from_str(&json).unwrap()
        };
        let notes = &List::failing(&commits, "main", 24, Some(&[&capped(5, compile, 250, 200)]), Known::Complete).items[1].notes;
        assert_eq!(notes.len(), 1);
        assert_eq!((notes[0].failed().as_deref(), notes[0].more().as_deref()), (Some("250 tests failed"), Some("and 245 more")));
        // Not under a job, if the run has more than one, as which they failed in is not known.
        let two = capped(5, "lint", 250, 200);
        let two = TestRun { failed: [capped(5, compile, 0, 100).failed, two.failed[100..].to_vec()].concat(), ..two };
        let notes = &List::failing(&commits, "main", 24, Some(&[&two]), Known::Complete).items[1].notes;
        let said: Vec<(String, Option<String>)> = notes.iter().map(|n| (n.text.clone(), n.failed())).collect();
        assert_eq!(
            said,
            vec![
                ("Build: compile".to_string(), Some("100 tests failed".to_string())),
                ("Build: lint".to_string(), Some("100 tests failed".to_string())),
                ("Build: other jobs".to_string(), Some("50 tests failed".to_string()))
            ]
        );
        assert_eq!(notes[2].more().as_deref(), Some("Not listed by name"));
        // Nor more than are, if a test failed in more than one job, as each is counted.
        let both = capped(5, "lint", 2, 1);
        let both = TestRun { failed: [capped(5, compile, 0, 1).failed, both.failed].concat(), ..both };
        let notes = &List::failing(&commits, "main", 24, Some(&[&both]), Known::Complete).items[1].notes;
        let said: Vec<(String, Option<String>)> = notes.iter().map(|n| (n.text.clone(), n.failed())).collect();
        let one = Some("1 test failed".to_string());
        assert_eq!(said, vec![("Build: compile".to_string(), one.clone()), ("Build: lint".to_string(), one)]);
        // Nor of one which failed in three, with nothing left out, as a target may in each job.
        let three = r#"{"run_id": 5, "sha": "0123456", "workflow": "Build", "branch": "main", "tests": {"targets": 900, "failed": 3}, "failed": [
            {"target": "//test:abi", "job": "Envoy CI / compile / compile"}, {"target": "//test:abi", "job": "lint"}, {"target": "//test:abi", "job": "format"}]}"#;
        let three: TestRun = serde_json::from_str(three).unwrap();
        let notes = &List::failing(&commits, "main", 24, Some(&[&three]), Known::Complete).items[1].notes;
        let texts: Vec<&str> = notes.iter().map(|n| n.text.as_str()).collect();
        assert_eq!(texts, vec!["Build: compile", "Build: format", "Build: lint"]);
        assert!(notes.iter().all(|n| n.failed().as_deref() == Some("1 test failed") && n.more == 0));
        // Nor fewer than an older run's summary has, as a newer run failed of the same test.
        let older = capped(4, compile, 2, 2);
        let newer = capped(5, compile, 1, 1);
        let notes = &List::failing(&commits, "main", 24, Some(&[&newer, &older]), Known::Complete).items[1].notes;
        let said: Vec<(String, Option<String>, usize)> = notes.iter().map(|n| (n.text.clone(), n.failed(), n.more)).collect();
        assert_eq!(
            said,
            vec![
                ("Build: compile".to_string(), Some("1 test failed".to_string()), 0),
                ("Build: compile".to_string(), Some("2 tests failed".to_string()), 0)
            ]
        );
        assert_eq!(runs(notes), at(&[5, 4]));
        // Nor more than are listed, if all are.
        let notes = &List::failing(&commits, "main", 24, Some(&[&capped(5, compile, 3, 3)]), Known::Complete).items[1].notes;
        assert_eq!((notes.len(), notes[0].failed().as_deref(), notes[0].more()), (1, Some("3 tests failed"), None));
        let none = List::failing(&[], "main", 24, Some(&[]), Known::Complete);
        assert_eq!((none.status, none.why), (Status::Clear, "Nothing failing"));
        // Unless some of the reports could not be had, when it is not known.
        let missing = crate::model::known(crate::model::Source::Report, crate::model::Had::Missing, true);
        let unknown = List::failing(&[], "main", 24, Some(&[]), missing);
        let not_known = (Status::Overdue, "Some reports couldn't be fetched, so tests may have failed that aren't shown.");
        assert_eq!((unknown.status, unknown.why), not_known);
        // And what is said in place of it is that, not that there is nothing to do.
        assert_eq!((none.empty(), unknown.empty()), ("Nothing to do.", not_known.1));
        // As it is if what is known is only that something other than tests failed, of all of it
        // and of each.
        let unknown = List::failing(&commits[..1], "main", 24, Some(&[&build, &docs]), missing);
        assert_eq!(((unknown.status, unknown.why), unknown.items[0].failed), (not_known, Some(not_known)));
        // A test known to have failed, of whichever run, even one newer than the report has, is
        // that tests failed, of it and of all, whatever else passed.
        let newer = run(11, "abcdef0", "compile", &["//test:new"]);
        let failed = List::failing(&commits[..1], "main", 24, Some(&[&build, &docs, &newer]), Known::Complete);
        let tests = (Status::Overdue, "Tests failed");
        assert_eq!(((failed.status, failed.why), failed.items[0].failed), (tests, Some(tests)));
    }
}
