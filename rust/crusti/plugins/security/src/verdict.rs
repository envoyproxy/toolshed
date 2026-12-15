//! Whether a release is done: one verdict for it, worked out here and nowhere else. The release
//! page's headings, squares, numbers and notes, the list of releases, the advisory's page, the
//! advisories list and the Patches tab all show what this says.
//!
//! Each thing a release needs is in one state (`Is`), with why (`Mark`):
//!
//! - done, or not needed;
//! - done, but someone has to look at it, which keeps nothing from being ready;
//! - not done, or in progress;
//! - not known: what would say is not there, cannot be read, or does not have it;
//! - stale: what says is too old, or is of an older commit;
//! - inconsistent: two things that should agree do not, as an advisory that is public before
//!   its release, or branches read for other releases than those shown.
//!
//! What is made of several things is as bad as the worst of them (`Mark::worst`), so only what
//! is wholly done is green. What is done is only as sure as the file that says so
//! (`Mark::given`): if the file is old, or was made for other releases, what it says is done is
//! not. What it says is not done stays so.
//!
//! The files are tied together in three ways. The branches and the patches say which releases
//! they were made from (`Releases::digest`). The patches of a line must be its branch's commits,
//! to the tip. A CI run counts for a branch only if it ran on its tip. Whether a file can be
//! relied on, as it is not too old, is for `inputs` to say.
//!
//! A label can pass what an accepted advisory lacks (`signoff::overridden`), and that it is public
//! before its release. None passes a report that is not accepted yet, one that is closed or
//! withdrawn, or a review that found issues.
//!
//! A release that is out is finished once its advisories are public. Its branches are not
//! tracked any more, so nothing is asked of them.

use crate::branches::{self, Branch, Branches, Checked};
use crate::inputs::{File, Input, Inputs, OLD, REBUILD};
use crate::patchset::{self, Patches};
use crate::releases::{Entry, MAIN, Release, Releases};
use crate::signoff;
use crate::{Advisories, Advisory, Check, State};
use crusti_sdk::labels::Labels;
use crusti_sdk::model::{day_numbered, seconds_of};
use crusti_sdk::view::{State as Going, Went};
use std::rc::Rc;

/// How many days a branch may be behind before that is bad.
const BEHIND_DAYS: i64 = 5;

/// The state of something a release needs, from the best to the worst.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Is {
    NotNeeded,
    Done,
    Look,
    InProgress,
    Unknown,
    Stale,
    Inconsistent,
    NotDone,
}

impl Is {
    /// Whether nothing is left of it that keeps a release from being ready.
    pub fn done(self) -> bool {
        self <= Is::Look
    }

    /// Its colour in words and headings. None for what is not needed.
    pub fn going(self) -> Option<Going> {
        match self {
            Is::NotNeeded => None,
            Is::Done => Some(Going::Good),
            Is::Look | Is::InProgress | Is::Unknown | Is::Stale => Some(Going::Warn),
            Is::Inconsistent | Is::NotDone => Some(Going::Bad),
        }
    }

    /// It in a word or two.
    pub fn word(self) -> &'static str {
        match self {
            Is::NotNeeded => "not needed",
            // What there is to look at is said on hover.
            Is::Done | Is::Look => "done",
            Is::InProgress => "in progress",
            Is::Unknown => "not known",
            Is::Stale => "out of date",
            Is::Inconsistent => "does not agree",
            Is::NotDone => "not done",
        }
    }

    /// Its square: an outline for what is not needed, and grey for what is not known.
    pub fn went(self) -> Went {
        match self {
            Is::NotNeeded => Went::None,
            Is::Done => Went::Passed,
            Is::Look | Is::InProgress | Is::Stale => Went::Cancelled,
            Is::Unknown => Went::Other,
            Is::Inconsistent | Is::NotDone => Went::Failed,
        }
    }
}

/// A state, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub is: Is,
    pub why: String,
}

impl Mark {
    pub fn new(is: Is, why: impl Into<String>) -> Mark {
        let mut why = why.into();
        why.truncate(why.trim_end_matches('.').len());
        Mark { is, why }
    }

    /// The worst of them, the first if there are more. Not needed if there are none.
    pub fn worst<'a>(marks: impl IntoIterator<Item = &'a Mark>) -> Mark {
        let mut worst: Option<&Mark> = None;
        for mark in marks {
            if worst.is_none_or(|worst| mark.is > worst.is) {
                worst = Some(mark);
            }
        }
        worst.cloned().unwrap_or(Mark::new(Is::NotNeeded, ""))
    }

    /// This, as known from something in the state `by`: done only if that is.
    pub fn given(self, by: &Mark) -> Mark {
        if matches!(self.is, Is::Done | Is::Look) && by.is > self.is { by.clone() } else { self }
    }

    /// What there is to look at, of something that is done but for that: `done, but` this.
    pub fn but(&self) -> &str {
        self.why.split_once(", but ").map_or(&self.why, |(_, but)| but)
    }

    /// This as said in a sentence of its own.
    pub fn sentence(&self) -> String {
        format!("{}.", self.why)
    }

    fn about(self, what: &str) -> Mark {
        Mark { why: format!("{what}: {}", self.why), ..self }
    }
}

/// A file the verdict is made from, if it is loaded, and whether it can be relied on.
#[derive(Clone, Debug, PartialEq)]
pub struct Relied<T> {
    pub file: Option<Rc<T>>,
    pub mark: Mark,
}

impl<T> Relied<T> {
    fn of(inputs: &Inputs, of: &Input<T>, file: File) -> Relied<T> {
        Relied { file: of.as_ref().ok().cloned(), mark: inputs.relied(file) }
    }
}

/// Everything a verdict is made from but the releases themselves, of which it has the state.
#[derive(Clone, Debug, PartialEq)]
pub struct Evidence {
    /// Today, as `YYYY-MM-DD`. Empty if it is not known, and then no file is relied on.
    pub today: String,
    pub releases: Mark,
    pub advisories: Relied<Advisories>,
    /// Whether all the advisories are known, and not only those that are published.
    pub every: Mark,
    /// Each fix is where the releases have its advisory now (`Branches::settled`), each commit is
    /// the fix of what it names (`Branches::by_ids`), and has what its message says (`branches::with_messages`).
    pub branches: Relied<Branches>,
    pub patches: Relied<Patches>,
    pub labels: Relied<Labels>,
    /// Whether any of the files is still on its way. A page waits for it, and says nothing until
    /// then.
    pub loading: bool,
}

impl Evidence {
    /// The repository of the advisories. Empty if it is not known.
    pub fn repo(&self) -> &str {
        self.advisories.file.as_ref().map_or("", |advisories| &advisories.repo)
    }

    pub fn of(inputs: &Inputs) -> Evidence {
        let advisories = Relied::of(inputs, &inputs.advisories, File::Advisories);
        let mut branches = Relied::of(inputs, &inputs.branches, File::Branches);
        if let (Ok(releases), Some(file)) = (&inputs.releases, &mut branches.file) {
            let settled = (**file).clone().settled(releases).by_ids(releases, advisories.file.as_deref(), inputs.patches.as_deref().ok());
            *file = Rc::new(match &inputs.patches {
                Ok(patches) => branches::with_messages(settled, releases, patches, advisories.file.as_deref()),
                Err(_) => settled,
            });
        }
        let every = match &advisories.file {
            Some(file) if !file.unpublished && advisories.mark.is <= Is::Done => Mark::new(Is::Unknown, format!("The advisories that are not published are missing from this page: {} has only those that are. The job that builds the site has to collect all of them", File::Advisories.path())),
            _ => advisories.mark.clone(),
        };
        Evidence {
            today: inputs.now.map(|now| day_numbered(now.div_euclid(86_400))).unwrap_or_default(),
            releases: inputs.relied(File::Releases),
            advisories,
            every,
            branches,
            patches: Relied::of(inputs, &inputs.patches, File::Patches),
            labels: Relied::of(inputs, &inputs.labels, File::Labels),
            loading: [File::Advisories, File::Branches, File::Patches, File::Labels].into_iter().any(|file| inputs.loading(file)),
        }
    }

    /// Whether what is on the branches can be told: they and the releases can be relied on.
    pub fn on_branches(&self) -> Mark {
        Mark::worst([&self.releases, &self.branches.mark])
    }

    /// Whether what the labels say of an advisory is known: it is if the releases ask nothing
    /// of them.
    fn labels_for(&self, asked: bool) -> Mark {
        if asked { self.labels.mark.clone() } else { Mark::new(Is::Done, "") }
    }

    /// The advisory with this id, or why it is not known.
    pub fn advisory(&self, ghsa: &str) -> Result<&Advisory, Mark> {
        let Some(file) = &self.advisories.file else { return Err(self.advisories.mark.clone()) };
        if let Some(advisory) = file.advisories.iter().find(|advisory| advisory.id == ghsa) {
            return Ok(advisory);
        }
        Err(match self.every.is {
            _ if file.unreadable.iter().any(|id| id == ghsa) => Mark::new(Is::Unknown, "The advisory could not be read when the advisories were collected"),
            Is::Done => Mark::new(Is::Unknown, "It is not in the collected advisories"),
            _ => self.every.clone(),
        })
    }

    /// The files that a release's verdict rests on.
    fn needed(&self, releases: &Releases, release: &Release) -> Vec<&Mark> {
        let mut of = vec![&self.releases, &self.every];
        if release.tracked() {
            of.extend([&self.branches.mark, &self.patches.mark]);
        }
        if release.released.is_none() && uses_labels(releases) {
            of.push(&self.labels.mark);
        }
        of
    }
}

/// Whether the releases ask anything of the labels.
fn uses_labels(releases: &Releases) -> bool {
    !releases.overrides.is_empty() || !releases.review_issues.is_empty() || releases.columns().iter().any(|column| !column.signed.is_empty())
}

/// Whether an advisory is as it must be for a release that is still to come: accepted, and not
/// public, closed or withdrawn. The embargo email goes by this too.
pub fn standing(advisory: &Advisory) -> Mark {
    match advisory.state {
        State::Draft => Mark::new(Is::Done, "is accepted"),
        State::Triage => Mark::new(Is::NotDone, "is a report that is not accepted yet"),
        State::Published => Mark::new(Is::Inconsistent, "is already public"),
        State::Closed => Mark::new(Is::Inconsistent, "was closed without being published"),
        State::Withdrawn => Mark::new(Is::Inconsistent, "was withdrawn"),
    }
}

/// What is known of an advisory itself: each of its checks, and whether it is complete.
#[derive(Clone, Debug, PartialEq)]
pub struct Complete {
    pub checks: Vec<(Check, Mark)>,
    /// Its state on the forge is as it should be.
    pub standing: Mark,
    /// It is, and every check passes.
    pub whole: Mark,
}

impl Complete {
    pub fn check(&self, check: Check) -> Mark {
        self.checks.iter().find(|(of, _)| *of == check).map_or(Mark::new(Is::Unknown, "not known"), |(_, mark)| mark.clone())
    }
}

/// Checks an advisory. `of` is its place in a release, if it is in one.
pub fn complete(releases: Option<&Releases>, inputs: &Evidence, ghsa: &str, of: Option<(&Release, &Entry)>) -> Complete {
    let advisory = match inputs.advisory(ghsa) {
        Ok(advisory) => advisory,
        Err(unknown) => return Complete { checks: Check::ALL.into_iter().map(|check| (check, unknown.clone())).collect(), standing: unknown.clone(), whole: unknown },
    };
    let labels = inputs.labels.file.as_deref();
    // A release needs all of its advisories, so it is not enough to know those published.
    let by = if of.is_some() { &inputs.every } else { &inputs.advisories.mark };
    let (out, coming) = (of.is_some_and(|(release, _)| release.released.is_some()), of.is_some_and(|(release, _)| release.released.is_none()));
    let gone = matches!(advisory.state, State::Closed | State::Withdrawn);
    // An override passes what the advisory lacks, and that it is public early. It does not
    // accept a report, or bring back one that is closed or withdrawn.
    let overridden = releases
        .and_then(|releases| signoff::overridden(releases, labels, ghsa))
        .filter(|_| !gone)
        .map(|given| Mark::new(Is::Done, signoff::said(given)).given(&inputs.labels.mark).given(by));
    let requested = of.and_then(|(_, entry)| entry.cve_requested.as_ref());
    let checks: Vec<(Check, Mark)> = Check::ALL
        .into_iter()
        .map(|check| {
            let wanted = releases.map(|releases| signoff::labels_of(releases, check)).unwrap_or_default();
            let mark = match &overridden {
                Some(passed) => passed.clone(),
                None if check == Check::Cve && !advisory.done(check) && requested.is_some() => Mark::new(Is::InProgress, format!("requested {}, not yet issued", requested.map_or("", String::as_str))),
                None if advisory.partly(check) => Mark::new(Is::InProgress, format!("in progress: {}", check.missing())),
                None if !advisory.done(check) => Mark::new(Is::NotDone, check.missing()),
                None if wanted.is_empty() => Mark::new(Is::Done, "done"),
                None => match signoff::signed(labels, ghsa, &wanted) {
                    Some(given) => Mark::new(Is::Done, signoff::said(given)).given(&inputs.labels.mark),
                    None if inputs.labels.mark.is > Is::Done => inputs.labels.mark.clone(),
                    None => Mark::new(Is::InProgress, format!("well formed, not signed off ({})", wanted.join(" or "))),
                },
            };
            // What a public advisory lacks does not hold up a release that is out.
            let mark = if out && matches!(advisory.state, State::Published | State::Withdrawn) && mark.is > Is::Done { Mark::new(Is::NotNeeded, format!("published without it: {}", mark.why)) } else { mark };
            (check, mark.given(by))
        })
        .collect();
    let standing = match (advisory.state, &overridden) {
        (State::Published, _) if out => Mark::new(Is::Done, "is published"),
        (State::Draft | State::Triage, _) if out => Mark::new(Is::NotDone, "is not published, though the release is out"),
        (State::Closed, _) if out => standing(advisory),
        (State::Triage, _) => standing(advisory),
        (_, Some(passed)) => passed.clone(),
        _ if coming => standing(advisory),
        (State::Draft, _) => Mark::new(Is::Done, "is accepted"),
        (State::Published, _) => Mark::new(Is::Done, "is published"),
        (State::Closed | State::Withdrawn, _) => Mark::new(Is::NotNeeded, standing(advisory).why),
    }
    .given(by);
    let worst = Mark::worst(checks.iter().map(|(_, mark)| mark));
    let failing: Vec<&str> = checks.iter().filter(|(_, mark)| mark.is == worst.is).map(|(check, _)| check.name()).collect();
    let whole = match standing.is {
        Is::Done if overridden.is_some() || worst.is <= Is::Done => standing.clone(),
        Is::Done => Mark::new(worst.is, format!("{}: {}", failing.join(", "), worst.why)),
        _ => standing.clone(),
    };
    Complete { checks, standing, whole }
}

/// How an advisory's fix stands on one of its release's lines.
#[derive(Clone, Debug, PartialEq)]
pub struct OnLine {
    pub line: String,
    pub mark: Mark,
    /// The patches on the branch that are the fix, if it is there: each one's place, from 0, and
    /// its commit.
    pub at: Vec<(usize, String)>,
}

/// How an advisory of a release stands: everything the release needs of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Whether it is in its place in the release (`Release::misordered`).
    pub order: Mark,
    pub advisory: Complete,
    /// Whether there is a pull request that fixes it.
    pub fix: Mark,
    pub review: Mark,
    /// Whether the fix is on every branch that needs it but main.
    pub backports: Mark,
    pub lines: Vec<OnLine>,
    /// Whether the fix is on every line that needs it.
    pub landed: Mark,
    /// All of the above that the release asks for.
    pub ready: Mark,
    /// Each thing that it asks for and that is not done, once. `ready` says the worst of them. What
    /// is wrong with the patches that are its fix is left out, as that is said of each patch.
    pub lacks: Vec<Mark>,
}

/// The health of a branch, whatever release it is for: its last CI run, whether it has all of
/// its upstream, and whether that has all of what it follows, if it follows anything.
#[derive(Clone, Debug, PartialEq)]
pub struct Health {
    pub ci: Mark,
    pub upstream: Mark,
    pub source: Option<Mark>,
}

impl Health {
    /// Its three parts, the worst first.
    pub fn said(&self) -> Vec<&Mark> {
        let mut said: Vec<&Mark> = [&self.ci, &self.upstream].into_iter().chain(&self.source).collect();
        said.sort_by_key(|mark| std::cmp::Reverse(mark.is));
        said
    }

    pub fn mark(&self) -> Mark {
        Mark::worst(self.said())
    }

    /// How it stands against its upstream, and that against what it follows.
    pub fn standing(&self) -> Mark {
        Mark::worst([&self.upstream].into_iter().chain(&self.source))
    }
}

/// Works out a branch's health. Ages count to today, or to when the branches were collected if
/// that is later. What a branch is on can be behind what that follows for `fresh_days`, as a busy
/// branch always is by a few commits.
pub fn health(releases: &Releases, branch: &Branch, inputs: &Evidence) -> Health {
    let file = inputs.branches.file.as_ref();
    let now = format!("{}T00:00:00Z", inputs.today).max(file.map(|file| file.generated.clone()).unwrap_or_default());
    if let Some(missing) = &branch.missing {
        let gone = Mark::new(Is::NotDone, format!("{missing} is not on the forge"));
        return Health { ci: gone.clone(), upstream: gone, source: None };
    }
    let ran = branch.checked_at.as_deref().map(|at| format!(" at {at}")).unwrap_or_default();
    let ci = match (branch.checks.as_deref(), &branch.checked, &branch.tip) {
        (Some("success"), Some(on), Some(tip)) if branches::same_sha(on, tip) => Mark::new(Is::Done, format!("CI passed{ran}")),
        (Some("success"), Some(on), Some(_)) => Mark::new(Is::Stale, format!("CI passed{ran}, but on {}, which is not the branch's last commit", on.get(..7).unwrap_or(on))),
        (Some("success"), _, _) => Mark::new(Is::Unknown, format!("CI passed{ran}, but not known to be on the branch's last commit")),
        (Some("failure"), _, _) => Mark::new(Is::NotDone, format!("CI failing{ran}")),
        _ => Mark::new(Is::Unknown, "CI not known"),
    };
    let age = |since: &Option<String>| since.as_deref().and_then(seconds_of).zip(seconds_of(&now)).map(|(since, now)| now - since);
    let behind = |count: u64, of: &str, since: &Option<String>| {
        match age(since).map(|age| age / 86_400) {
            Some(days) if days > BEHIND_DAYS => Mark::new(Is::NotDone, format!("{count} behind {of}, for {days} days")),
            Some(days) => Mark::new(Is::InProgress, format!("{count} behind {of}, for {days} days")),
            None => Mark::new(Is::InProgress, format!("{count} behind {of}, and for how long is not known")),
        }
    };
    let upstream = match branch.behind {
        0 => Mark::new(Is::Done, format!("rebased on {}", branch.upstream)),
        count => behind(count, &branch.upstream, &branch.since),
    };
    let source = branch.source.as_ref().map(|source| match branch.source_behind {
        Some(0) => Mark::new(Is::Done, format!("{} up to date with {source}", branch.upstream)),
        Some(count) => {
            let mark = behind(count, source, &branch.source_since);
            let fresh = i64::from(releases.fresh_days.unwrap_or(OLD)) * 86_400;
            let normal = age(&branch.source_since).is_some_and(|age| age <= fresh);
            Mark::new(if normal { Is::Done } else { mark.is }, format!("{} is {}", branch.upstream, mark.why))
        }
        None => Mark::new(Is::Unknown, format!("{} against {source} not known", branch.upstream)),
    });
    let by = &inputs.branches.mark;
    Health { ci: ci.given(by), upstream: upstream.given(by), source: source.map(|source| source.given(by)) }
}

/// That the branches file does not have a line that it should.
pub fn unread(line: &str) -> Mark {
    without(File::Branches, line)
}

/// That the branches or the patches do not have a line that they should.
pub fn without(file: File, line: &str) -> Mark {
    Mark::new(Is::Unknown, format!("What is on the patch branch for {line} is missing from this page: {} does not have that branch. {REBUILD}", file.path()))
}

/// That the branches and the patches have different commits of a branch.
pub fn unlike(branch: &str) -> Mark {
    Mark::new(Is::Inconsistent, format!("What this page says of {branch} may be wrong: {} and {} have different commits of it. {REBUILD}", File::Patches.path(), File::Branches.path()))
}

/// That someone has to look at patches on a branch, if so (`Checked::looks`): all, or those of the
/// fix of a release's advisory.
pub fn look(branch: &Branch, checked: &Checked, fix: Option<(&str, usize)>) -> Option<Mark> {
    let looks: Vec<String> = checked.looks(fix).into_iter().map(|at| (at + 1).to_string()).collect();
    let (what, why) = match looks.as_slice() {
        [] => return None,
        [one] => (format!("patch {one} of {} needs a look", branch.name), "it names no advisory, and only its title says that it is part of a fix"),
        all => (format!("patches {} of {} need a look", all.join(" and "), branch.name), "they name no advisory, and only their titles say that they are part of a fix"),
    };
    Some(Mark::new(Is::Look, format!("done, but {what}: {why}")))
}

/// How far what is on a branch can be told, and whether it can be given out.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    /// Whether the files that say what is on it can be relied on, and are of the same commits.
    pub files: Mark,
    /// That, and whether all of its patches are there.
    pub known: Mark,
    /// Why its patches cannot be given out, if they cannot: they are not shown to apply on a
    /// commit that is public (`patchset::Line::unusable`).
    pub unusable: Option<Mark>,
}

/// Reads how far what is on a branch can be told.
pub fn read(branch: &Branch, checked: &Checked, inputs: &Evidence) -> Read {
    // A patch that was not fetched could undo a fix that was.
    let seen = match branch.unseen() {
        Some(0) => Mark::new(Is::Done, ""),
        Some(_) => Mark::new(Is::Unknown, format!("Not all the patches on {} were fetched, and one that was not could undo a fix", branch.name)),
        None => Mark::new(Is::Inconsistent, format!("The patches fetched of {} are not those it is said to have", branch.name)),
    };
    // The patches have what each commit's message says, so they must be of it.
    let line = inputs.patches.file.as_deref().map(|patches| patches.lines.iter().find(|of| of.set == branch.set && of.line == branch.line));
    // A line can need no fix, and have none.
    let unusable = line.flatten().filter(|_| branch.ahead > 0 || checked.wanted > 0).and_then(|of| Some((of, of.unusable()?)));
    let same = match line {
        None => inputs.patches.mark.clone(),
        Some(None) => without(File::Patches, &branch.line),
        Some(Some(of)) if patchset::same_commits(of, branch) => Mark::new(Is::Done, ""),
        // Those of a branch that was not all fetched cannot be told to be the same.
        Some(Some(_)) if seen.is > Is::Done => Mark::new(Is::Done, ""),
        // There are none, and why is said.
        Some(Some(of)) if of.patches.is_empty() && of.problem.is_some() => Mark::new(Is::Unknown, format!("The patches on {} could not be made", branch.name)),
        Some(Some(_)) => unlike(&branch.name),
    };
    // What is said of other commits is not of these.
    let unusable = unusable.filter(|(of, _)| same.is <= Is::Done || of.patches.is_empty()).map(|(_, why)| Mark::new(Is::NotDone, format!("The patches on {} cannot be given out: {why}", branch.name)));
    let files = Mark::worst([&inputs.on_branches(), &inputs.patches.mark, &same]);
    let known = Mark::worst([&files, &seen]);
    Read { files, known, unusable }
}

/// The fixes that a branch is to have, for every release still to come: how many are there, and
/// how sure that is.
pub fn fixes(releases: &Releases, branch: &Branch, checked: &Checked, inputs: &Evidence) -> (usize, Mark) {
    use branches::Is as Placed;
    let known = read(branch, checked, inputs).known;
    let (mut count, mut marks) = (0, vec![Mark::new(Is::Done, "Every fix that its releases need is on it")]);
    for release in releases.coming(&branch.set).filter(|release| release.lines().any(|line| line == branch.line)) {
        for (at, _) in release.advisories.iter().enumerate().filter(|(_, entry)| release.wants(entry, &branch.line)) {
            match checked.fix_of(&release.slug, at) {
                None | Some((_, Placed::Reverted | Placed::Unsure)) => {}
                Some(_) => count += 1,
            }
            marks.extend(checked.fix_of(&release.slug, at).and_then(|(_, is)| match is {
                Placed::Unsure => Some(Mark::new(Is::Unknown, checked.unsure(&release.slug, at))),
                _ => None,
            }));
        }
    }
    marks.extend(folded(checked, None));
    marks.extend(rework(releases, checked, inputs, None).map(|(_, mark)| mark));
    marks.extend(missing(branch, checked, None).into_iter().filter(|(count, ..)| *count > 0).map(|(_, _, mark)| mark));
    (count, Mark::worst(&marks).given(&known))
}


/// The fixes a branch needs: those it does not have, then those it may have.
fn missing(branch: &Branch, checked: &Checked, release: Option<&Release>) -> [(usize, &'static str, Mark); 2] {
    let lacks: Vec<bool> = checked.missing.iter().filter(|(of, _)| release.is_none_or(|release| of.slug == release.slug)).map(|(of, at)| checked.perhaps(&of.slug, *at)).collect();
    let unsure = lacks.iter().filter(|perhaps| **perhaps).count();
    let is = if branch.unseen() == Some(0) { Is::NotDone } else { Is::Unknown };
    [(lacks.len() - unsure, "missing", Mark::new(is, "Fixes this branch needs but does not have")), (unsure, "not known", Mark::new(Is::Unknown, "Fixes of which only some of the pull request's commits are here, or that a commit names with others"))]
}

/// Those of these ids, which a patch gives away (`patchset::Patch::reveals`), that are not of these
/// releases: neither their advisories' nor those advisories' CVEs.
pub fn others<'a>(ids: &'a [String], of: &[&Release], inputs: &Evidence) -> Vec<&'a str> {
    let its = |id: &str| of.iter().flat_map(|release| &release.advisories).any(|entry| entry.ghsa == id || inputs.advisory(&entry.ghsa).is_ok_and(|advisory| advisory.cve.as_deref() == Some(id)));
    ids.iter().map(String::as_str).filter(|id| !its(id)).collect()
}

/// Whose ids the patches of a branch can name: a release's, or those of every one still to come.
fn named_by<'a>(releases: &'a Releases, branch: &'a Branch) -> Vec<&'a Release> {
    releases.coming(&branch.set).filter(|release| release.lines().any(|line| line == branch.line)).collect()
}

/// How sure it is that these ids are of none of the releases: a CVE can be that of an advisory of
/// one, if not all of those are known.
fn surely<'a>(mut ids: impl Iterator<Item = &'a &'a str>, inputs: &Evidence) -> Is {
    if inputs.every.is > Is::Done && ids.all(|id| id.starts_with("CVE-")) { Is::Unknown } else { Is::NotDone }
}

/// What `against` says of a patch that names an advisory of no release.
pub const ANOTHER: &str = "names another advisory";

/// That a patch undoes a fix before it, with what it says that shows it.
pub fn undoes(checked: &Checked, at: usize) -> Option<(&'static str, Mark)> {
    let says = checked.says.get(at).filter(|says| says.takes)?;
    Some(("undoes another", Mark::new(Is::NotDone, format!("It says “{}”, which reverts a fix before it, or puts one back", says.said.join("”, “")))))
}

/// That a label says that a review found issues in the fix of an advisory, if one does. Then the
/// fix is not finished, wherever it is.
fn issues(releases: &Releases, inputs: &Evidence, ghsa: &str) -> Option<Mark> {
    let given = signoff::review_issues(releases, inputs.labels.file.as_deref(), ghsa)?;
    Some(Mark::new(Is::NotDone, format!("A review found issues in this fix ({})", given.label)))
}

/// What ends the text that says how many fixes on a branch are not finished.
const REWORK: &str = "more work";

/// Whether something wrong with a branch is only that: a fix on it needs more work.
pub fn is_rework(wrong: &str) -> bool {
    wrong.ends_with(REWORK)
}

/// What ends the text that says how many patches have to be folded into another.
const FOLD: &str = "to fold";

/// Each fix on a branch that has more than one patch, of a release or of all.
fn folded(checked: &Checked, release: Option<&Release>) -> Vec<Mark> {
    let mut found: Vec<(&str, Mark)> = Vec::new();
    for fixes in checked.patches.iter().flat_map(|(commit, _)| &commit.fixes).filter(|fixes| release.is_none_or(|release| fixes.release == release.slug)) {
        if !found.iter().any(|(ghsa, _)| *ghsa == fixes.ghsa) {
            found.extend(checked.several(&fixes.release, fixes.at).map(|why| (fixes.ghsa.as_str(), Mark::new(Is::NotDone, format!("{}: {why}", fixes.ghsa)))));
        }
    }
    found.into_iter().map(|(_, mark)| mark).collect()
}

/// How many of the fixes on a branch a review found issues in, and which, if any. With a release,
/// only its own count.
fn rework(releases: &Releases, checked: &Checked, inputs: &Evidence, release: Option<&Release>) -> Option<(String, Mark)> {
    let there = checked.patches.iter().filter(|(_, is)| *is != branches::Is::Reverted).flat_map(|(commit, _)| &commit.fixes);
    let mut found: Vec<(&str, Mark)> = Vec::new();
    for fixes in there.filter(|fixes| release.is_none_or(|release| fixes.release == release.slug)) {
        if !found.iter().any(|(ghsa, _)| *ghsa == fixes.ghsa) {
            found.extend(issues(releases, inputs, &fixes.ghsa).map(|mark| (fixes.ghsa.as_str(), mark)));
        }
    }
    let why: Vec<String> = found.iter().map(|(ghsa, mark)| format!("{ghsa}: {}", mark.why)).collect();
    let needs = if found.len() == 1 { "needs" } else { "need" };
    (!found.is_empty()).then(|| (format!("{} {needs} {REWORK}", found.len()), Mark::new(Is::NotDone, why.join(". "))))
}

/// What is wrong with one patch of a branch, besides where it is there (`branches::Is`).
pub fn against(releases: &Releases, branch: &Branch, checked: &Checked, at: usize, inputs: &Evidence) -> Vec<(&'static str, Mark)> {
    let (commit, _) = checked.patches[at];
    let coming = named_by(releases, branch);
    let mut against = Vec::new();
    let others = others(&commit.reveals, &coming, inputs);
    if !others.is_empty() {
        let why = format!("It names {}, which {} not of a release to come from this branch", others.join(", "), if others.len() == 1 { "is" } else { "are" });
        against.push((ANOTHER, Mark::new(surely(others.iter(), inputs), why)));
    }
    if let Some(names) = commit.names.filter(|names| !commit.fixes.is_empty() && !names.all()) {
        against.push(("does not name its advisory", Mark::new(Is::NotDone, names.missing())));
    }
    if let Some(mark) = commit.fixes.iter().find_map(|fixes| issues(releases, inputs, &fixes.ghsa)) {
        against.push(("needs more work", mark));
    }
    if commit.described == Some(false) {
        against.push(("no description", Mark::new(Is::NotDone, "The commit has no description")));
    }
    against.extend(undoes(checked, at));
    let line = inputs.patches.file.as_deref().and_then(|patches| patches.lines.iter().find(|of| of.set == branch.set && of.line == branch.line));
    let patch = line.and_then(|line| line.patches.iter().find(|patch| patch.sha().is_some_and(|sha| crate::branches::same_sha(&sha, &commit.sha))));
    if line.zip(patch).is_some_and(|(line, patch)| line.empty.contains(&patch.name)) {
        against.push(("changes nothing", Mark::new(Is::NotDone, "`git am` stops on a patch that changes nothing")));
    }
    // Each release is made from all of the branch, so a patch for another keeps it from being ready.
    let stopped: Vec<&str> = coming.iter().filter(|release| !release.advisories.is_empty() && commit.fixes.iter().any(|fixes| fixes.release != release.slug)).map(|release| release.name.as_str()).collect();
    if !stopped.is_empty() {
        against.push(("shared branch", Mark::new(Is::Unknown, format!("It is not for {}, which is made from this branch too and cannot be ready with it", stopped.join(" and ")))));
    }
    against
}

/// What is wrong with the patches on a branch, each with how many there are, after what keeps
/// that from being known. With a release, only its fixes belong there; without, those of every
/// release still to come do.
pub fn wrong(releases: &Releases, branch: &Branch, checked: &Checked, inputs: &Evidence, release: Option<&Release>) -> Vec<(String, Mark)> {
    use branches::Is as Placed;
    let mut wrong = Vec::new();
    let read = read(branch, checked, inputs);
    if read.files.is > Is::Done {
        wrong.push((read.files.is.word().to_string(), read.files));
    }
    wrong.extend(read.unusable.map(|mark| ("cannot be given out".to_string(), mark)));
    for (count, what, mark) in missing(branch, checked, release) {
        if count > 0 {
            wrong.push((format!("{count} {what}"), mark));
        }
    }
    let mut add = |count: usize, what: &str, is: Is, why: &str| {
        if count > 0 {
            wrong.push((format!("{count} {what}"), Mark::new(is, why)));
        }
    };
    let its = |fixes: &branches::Placed| release.is_none_or(|release| fixes.release == release.slug);
    let count = |is: Placed| checked.patches.iter().filter(|(commit, was)| *was == is && commit.fixes.iter().any(its)).count();
    let several = folded(checked, release).into_iter().map(|mark| mark.why).collect::<Vec<_>>().join(". ");
    add(count(Placed::Fold), FOLD, Is::NotDone, &several);
    add(count(Placed::Reverted), "reverted", Is::NotDone, "Fixes that a later patch reverts");
    add(count(Placed::Unsure), "maybe reverted", Is::Unknown, "Fixes before a patch that is no fix, where whether that undoes one of them cannot be told");
    add(count(Placed::OutOfOrder), "out of order", Is::NotDone, "Fixes not in release and advisory order");
    add(count(Placed::NotWanted), "not wanted", Is::NotDone, "Fixes for advisories this line does not need");
    let extra = checked.patches.iter().filter(|(commit, is)| *is == Placed::Unknown || !commit.fixes.iter().all(its)).count();
    add(extra, "extra", Is::NotDone, if release.is_some() { "Patches that are not only for advisories of this release" } else { "Patches that belong to no upcoming release" });
    let named = |is: &dyn Fn(&Option<branches::Names>) -> bool| checked.patches.iter().filter(|(commit, was)| *was != Placed::Unknown && commit.fixes.iter().any(its) && is(&commit.names)).count();
    add(named(&|names| names.is_some_and(|names| !names.all())), "unnamed", Is::NotDone, "Fixes whose commit does not name the advisory in its message or the changelog");
    // Whoever gets a patch reads every id it names.
    let of: Vec<&Release> = match release {
        Some(release) => vec![release],
        None => named_by(releases, branch),
    };
    let others: Vec<Vec<&str>> = checked.patches.iter().map(|(commit, _)| others(&commit.reveals, &of, inputs)).filter(|others| !others.is_empty()).collect();
    let is = surely(others.iter().flatten(), inputs);
    let mut ids = others.concat();
    ids.sort();
    ids.dedup();
    add(others.len(), if others.len() == 1 { ANOTHER } else { "name other advisories" }, is, &format!("Patches that name {}, which {} not of {}", ids.join(", "), if ids.len() == 1 { "is" } else { "are" }, if release.is_some() { "this release" } else { "a release to come from this branch" }));
    // Every patch needs a description, whatever it is for.
    let described = |is: Option<bool>| checked.patches.iter().filter(|(commit, _)| commit.described == is).count();
    add(described(Some(false)), "not described", Is::NotDone, &format!("Patches on {} whose commit has no description", branch.name));
    add(described(None), "not read", Is::Unknown, "Patches whose commit message is not known, as the patches file does not have them");
    match branch.unseen() {
        Some(0) => {}
        Some(unseen) => add(unseen as usize, "not seen", Is::Unknown, "Patches that were not fetched, so what they are is not known"),
        None => wrong.push(("other patches".into(), Mark::new(Is::Inconsistent, "The patches fetched are not those the branch is said to have"))),
    }
    wrong.extend(rework(releases, checked, inputs, release));
    wrong
}

/// One of a release's lines: its branch, and how that matches what the release is made from.
#[derive(Clone, Debug, PartialEq)]
pub struct Stack<'a> {
    pub line: String,
    /// None if the branches file does not have it.
    pub branch: Option<&'a Branch>,
    pub checked: Checked<'a>,
    /// How far the branch can be read: it is there, with all its patches, and the files can be
    /// relied on.
    pub known: Mark,
    /// Why its patches cannot be given out, if they cannot.
    pub unusable: Option<Mark>,
    pub health: Option<Health>,
    /// What keeps it from being its base and the release's fixes in order, and nothing else.
    pub wrong: Vec<(String, Mark)>,
    /// That someone has to look at some of its patches, if so.
    pub look: Option<Mark>,
    /// Its health, that it matches, that its patches can be given out, and what there is to look at.
    pub mark: Mark,
}

impl<'a> Stack<'a> {
    fn of(releases: &'a Releases, release: &Release, inputs: &'a Evidence, line: &str) -> Stack<'a> {
        let branch = inputs.branches.file.as_deref().and_then(|file| file.branches.iter().find(|branch| Some(&branch.set) == release.set.as_ref() && branch.line == line));
        let Some(branch) = branch else {
            let known = match inputs.branches.file {
                Some(_) => unread(line),
                None => inputs.branches.mark.clone(),
            };
            return Stack { line: line.into(), branch: None, checked: Checked::default(), wrong: vec![("not known".into(), known.clone())], health: None, unusable: None, look: None, mark: known.clone(), known };
        };
        let health = health(releases, branch, inputs);
        if branch.missing.is_some() {
            let known = health.mark();
            return Stack { line: line.into(), branch: Some(branch), checked: Checked::default(), wrong: vec![("not there".into(), known.clone())], health: Some(health), unusable: None, look: None, mark: known.clone(), known };
        }
        let checked = branches::check(releases, branch);
        let Read { known, unusable, .. } = read(branch, &checked, inputs);
        let mut wrong = wrong(releases, branch, &checked, inputs, Some(release));
        if branch.behind > 0 {
            wrong.push((format!("{} behind base", branch.behind), health.upstream.clone()));
        }
        let look = look(branch, &checked, None);
        let mark = Mark::worst([&Mark::new(Is::Done, "")].into_iter().chain(wrong.iter().map(|(_, mark)| mark)).chain(health.said()).chain(&look));
        Stack { line: line.into(), branch: Some(branch), checked, known, unusable, health: Some(health), wrong, look, mark }
    }

    /// What keeps fixes that are on it from being finished: a review found issues in one, or one
    /// has more than one patch.
    pub fn unfinished(&self) -> impl Iterator<Item = &Mark> {
        self.wrong.iter().filter(|(text, _)| is_rework(text) || text.ends_with(FOLD)).map(|(_, mark)| mark)
    }

    /// How it is, with words also for when nothing is wrong with it.
    pub fn whole(&self) -> Mark {
        match self.mark.is {
            Is::Done => Mark::new(Is::Done, WHOLE),
            Is::Look => Mark::new(Is::Look, format!("{WHOLE}, but {}", self.mark.but())),
            _ => self.mark.clone(),
        }
    }

    /// Whether the fix of the release's advisory is on it, wherever it is.
    fn has(&self, release: &Release, at: usize) -> Option<Mark> {
        let (_, is) = self.checked.fix_of(&release.slug, at)?;
        match is {
            branches::Is::Reverted => None,
            branches::Is::Unsure => Some(Mark::new(Is::Unknown, self.checked.unsure(&release.slug, at))),
            _ => Some(Mark::new(Is::Done, format!("on {}", self.line)).given(&self.known)),
        }
    }

    /// How the fix of the release's advisory stands on it.
    fn fix(&self, release: &Release, at: usize) -> OnLine {
        use branches::Is as Placed;
        let found = self.checked.fix_of(&release.slug, at);
        let Some(branch) = self.branch.filter(|branch| branch.missing.is_none()) else { return OnLine { line: self.line.clone(), mark: self.known.clone(), at: Vec::new() } };
        let Some((place, is)) = found else {
            let mark = match branch.unseen() {
                _ if self.checked.perhaps(&release.slug, at) => Mark::new(Is::Unknown, "only some of its pull request's commits are on the branch, or a commit names it with others, so whether the fix is there is not known"),
                Some(0) => Mark::new(Is::NotDone, "not on the branch"),
                _ => Mark::new(Is::Unknown, "not among the patches fetched, which are not all of them"),
            };
            return OnLine { line: self.line.clone(), mark, at: Vec::new() };
        };
        let commit = self.checked.patches[place].0;
        let before = self.checked.patches[..place].iter().filter(|(_, is)| matches!(is, Placed::Unknown | Placed::NotWanted)).count();
        let nth = format!("patch {} of {}", place + 1, branch.name);
        let its = self.checked.patches_of(&release.slug, at);
        let mark = match is {
            Placed::Fold => Mark::new(Is::NotDone, self.checked.several(&release.slug, at).unwrap_or_default()),
            Placed::Reverted => Mark::new(Is::NotDone, format!("{nth}, but a later patch reverts it")),
            Placed::Unsure if before == 0 => Mark::new(Is::Unknown, format!("{nth}. {}", self.checked.unsure(&release.slug, at))),
            Placed::OutOfOrder => Mark::new(Is::NotDone, format!("{nth}, out of order")),
            // In order, but after patches that are not fixes the line wants, so not where it
            // should be.
            _ if before > 0 => Mark::new(Is::NotDone, format!("{nth}, after {before} {} not a fix this line wants", if before == 1 { "patch that is" } else { "patches that are" })),
            _ => Mark::new(Is::Done, nth.clone()),
        };
        // What is wrong with the messages of the commits that are the fix, said besides what else
        // is wrong with it.
        let mut lacks: Vec<String> = Vec::new();
        for (at, of) in its.iter().map(|at| (at, self.checked.patches[*at].0)) {
            // The commits of one pull request name it between them, so that is said once.
            let names = of.names.filter(|names| !names.all() && (*at == place || !of.part)).map(|names| names.missing());
            let described = (of.described == Some(false)).then(|| "The commit has no description".to_string());
            lacks.extend(names.into_iter().chain(described).map(|lack| if *at == place { lack } else { format!("Patch {}: {lack}", at + 1) }));
        }
        let mark = match mark.is {
            _ if !lacks.is_empty() => Mark::new(if mark.is == Is::Done { Is::NotDone } else { mark.is }, format!("{}. {}", mark.why, lacks.join(". "))),
            Is::Done if commit.names.is_none() || commit.described.is_none() => Mark::new(Is::Unknown, format!("{nth}, but what its commit message says is not known")),
            _ => mark,
        };
        // It is there, but nobody can be given it.
        let mark = match &self.unusable {
            Some(why) if mark.is == Is::Done => why.clone(),
            _ => mark,
        };
        // Last, whether someone has to look at any of the commits that are the fix.
        let mark = match mark.given(&self.known) {
            mark if mark.is == Is::Done => look(branch, &self.checked, Some((&release.slug, at))).unwrap_or(mark),
            mark => mark,
        };
        OnLine { line: self.line.clone(), mark, at: if its.is_empty() { vec![(place, commit.sha.clone())] } else { its.iter().map(|place| (*place, self.checked.patches[*place].0.sha.clone())).collect() } }
    }
}

/// The verdict on a release.
#[derive(Clone, Debug, PartialEq)]
pub struct Verdict<'a> {
    /// What must be said above everything else: `files`, `written`, and that it is late.
    pub notes: Vec<String>,
    /// Each file that cannot be relied on.
    pub files: Vec<Mark>,
    /// What is wrong in the release as written.
    pub written: Vec<Mark>,
    /// One per advisory, in the release's order.
    pub rows: Vec<Row>,
    /// One per line. None once the release is out, or if it has no branches.
    pub stacks: Vec<Stack<'a>>,
    /// The heading of the advisories.
    pub vulnerabilities: Mark,
    /// The heading of the branches, if they are tracked.
    pub patches: Option<Mark>,
    /// Whether its day has passed and it is not out.
    pub late: bool,
}

/// What is said of a branch with nothing wrong.
const WHOLE: &str = "The branch is healthy and matches the release";

/// How a heading says a state.
fn heading(worst: &Mark, done: &str) -> Mark {
    let start = match worst.is {
        Is::NotNeeded | Is::Done => return Mark::new(Is::Done, done),
        Is::Look => return Mark::new(Is::Look, format!("{done}, but {}", worst.but())),
        Is::NotDone => "Something required is missing or failing",
        Is::Inconsistent => "Things that should agree do not",
        Is::Stale => "Something required is out of date",
        Is::Unknown => "Something required is not known",
        Is::InProgress => "Something required is still in progress",
    };
    Mark::new(worst.is, format!("{start}: {}", worst.why))
}

/// Whether a release's day has passed and it is not out.
pub fn late(release: &Release, today: &str) -> bool {
    release.released.is_none() && release.target.as_deref().is_some_and(|target| target < today)
}

/// Whether what is made of a release, as its embargo email, is complete: everything the release
/// needs is done or still to come, as its page says, and what the thing itself needs is there
/// (`its`). What is still to come, like a CVE that is requested or a check that is not signed off,
/// does not stop it: the notice usually goes out before those are done. What has failed, is not
/// known, or is stale does, as a stale mark can hide one that is not known.
pub fn finished(releases: &Releases, release: &Release, inputs: &Evidence, its: bool) -> bool {
    let verdict = of(releases, release, inputs);
    its && !verdict.late && [&verdict.vulnerabilities].into_iter().chain(&verdict.patches).all(|mark| mark.is <= Is::InProgress)
}

/// Works out the verdict on a release.
pub fn of<'a>(releases: &'a Releases, release: &'a Release, inputs: &'a Evidence) -> Verdict<'a> {
    let coming = release.released.is_none();
    let tracked = release.tracked();
    let stacks: Vec<Stack> = if tracked { release.lines().map(|line| Stack::of(releases, release, inputs, line)).collect() } else { Vec::new() };
    let misordered = if coming { release.misordered() } else { Vec::new() };
    let rows: Vec<Row> = (0..release.advisories.len()).map(|at| row(releases, release, inputs, &stacks, at, misordered.iter().find(|(out, _)| *out == at).map(|(_, why)| why.as_str()))).collect();
    // What is wrong in the release as written: an entry left out, or one out of order.
    let written: Vec<Mark> = release.problems.iter().chain(misordered.iter().map(|(_, why)| why)).map(|why| Mark::new(Is::NotDone, why.as_str())).collect();
    let mut written = written;
    if let Some(released) = release.released.as_deref().filter(|released| !inputs.today.is_empty() && *released > inputs.today.as_str()) {
        written.push(Mark::new(Is::Inconsistent, format!("It is said to be released on {released}, which is still to come")));
    }
    // One that is out needs none. One still to come has nothing done yet.
    let none = Mark::new(if coming { Is::InProgress } else { Is::Done }, "This release has no advisories");
    let files = inputs.needed(releases, release);
    let shared: Vec<&Mark> = written.iter().chain(release.advisories.is_empty().then_some(&none)).chain(files.iter().copied()).collect();
    let when = release.when();
    let done = if coming { "Everything required is done".to_string() } else { format!("{when}, and every advisory is public") };
    let head = |worst: Mark, done: &str| if release.advisories.is_empty() && worst.is <= none.is { none.clone() } else { heading(&worst, done) };
    let vulnerabilities = head(Mark::worst(shared.iter().copied().chain(rows.iter().map(|row| &row.ready))), &done);
    let on: Vec<Mark> = stacks.iter().map(|stack| stack.mark.clone().about(stack.branch.map_or(&stack.line, |branch| &branch.name))).collect();
    let patches = tracked.then(|| head(Mark::worst(shared.iter().copied().chain(&on)), "Every branch is healthy and matches the release"));
    let files: Vec<Mark> = files.into_iter().filter(|mark| mark.is > Is::Done).cloned().collect();
    let mut notes: Vec<String> = files.iter().map(Mark::sentence).collect();
    if let Some(skipped) = inputs.advisories.file.as_ref().map(|file| file.skipped).filter(|skipped| *skipped > 0) {
        notes.push(format!("{skipped} advisories could not be read and may be missing here."));
    }
    let late = late(release, &inputs.today);
    if late {
        notes.push(format!("It is late: it was expected on {}.", release.target.as_deref().unwrap_or_default()));
    }
    notes.extend(written.iter().map(Mark::sentence));
    Verdict { notes, files, written, rows, stacks, vulnerabilities, patches, late }
}

fn row(releases: &Releases, release: &Release, inputs: &Evidence, stacks: &[Stack], at: usize, misordered: Option<&str>) -> Row {
    let entry = &release.advisories[at];
    let advisory = complete(Some(releases), inputs, &entry.ghsa, Some((release, entry)));
    let order = misordered.map_or(Mark::new(Is::Done, "in order"), |why| Mark::new(Is::NotDone, why));
    let not_affected = || Mark::new(Is::NotNeeded, "not affected");
    let written = |line: &str| if line == MAIN { entry.landed.is_some() } else { entry.backports.contains_key(line) && entry.backported.is_some() };
    let lines: Vec<OnLine> = release
        .lines()
        .map(|line| match stacks.iter().find(|stack| stack.line == line) {
            Some(stack) if !release.wants(entry, line) && matches!(stack.checked.fix_of(&release.slug, at), Some((_, branches::Is::NotWanted))) => {
                OnLine { mark: Mark::new(Is::Inconsistent, "marked not affected, but its fix is on the branch"), ..stack.fix(release, at) }
            }
            _ if !release.wants(entry, line) => OnLine { line: line.into(), mark: not_affected(), at: Vec::new() },
            Some(stack) => stack.fix(release, at),
            None if release.released.is_some() => OnLine { line: line.into(), mark: Mark::new(Is::Done, release.when()).given(&inputs.releases), at: Vec::new() },
            // A release with no branches has only what is written of it.
            None => OnLine { line: line.into(), mark: if written(line) { Mark::new(Is::Done, "marked landed").given(&inputs.releases) } else { Mark::new(Is::NotDone, "not marked landed") }, at: Vec::new() },
        })
        .collect();
    let (fix, review) = fixed(releases, release, inputs, stacks, at, &lines[0].mark);
    let backports = backports(release, inputs, stacks, at, &lines[1..]);
    let mut asked: Vec<Mark> = vec![order.clone()];
    asked.push(advisory.standing.clone().about("the advisory"));
    for column in releases.columns() {
        match column.check.as_str() {
            "ghsa" => asked.push(advisory.whole.clone().about("the advisory")),
            check => asked.extend(advisory.checks.iter().filter(|(of, _)| signoff::key(*of) == check).map(|(of, mark)| mark.clone().about(of.name()))),
        }
    }
    asked.extend([fix.clone().about("fix"), review.clone().about("review"), backports.clone().about("backports")]);
    asked.extend(lines.iter().map(|on| on.mark.clone().about(&on.line)));
    // Those that only sum up the lines, or are of a line with a patch that is the fix, or may be.
    let on_patch = |on: &&OnLine| !on.at.is_empty() || stacks.iter().any(|stack| stack.line == on.line && stack.checked.perhaps(&release.slug, at));
    let mut elsewhere: Vec<Mark> = lines.iter().filter(on_patch).map(|on| on.mark.clone().about(&on.line)).collect();
    if on_patch(&&lines[0]) {
        elsewhere.extend([fix.clone().about("fix"), fix.clone().about("review")]);
    }
    elsewhere.extend((!stacks.is_empty()).then(|| backports.clone().about("backports")));
    let mut lacks: Vec<Mark> = Vec::new();
    for mark in &asked {
        if !mark.is.done() && !elsewhere.contains(mark) && !lacks.contains(mark) {
            lacks.push(mark.clone());
        }
    }
    let worst = Mark::worst(&asked);
    let ready = if worst.is.done() { Mark::new(worst.is.max(Is::Done), if worst.is == Is::Look { format!("Ready, but {}", worst.but()) } else if release.released.is_some() { release.when() } else { "Ready".into() }) } else { Mark::new(worst.is, format!("{}: {}", if release.released.is_some() { "Not finished" } else if matches!(worst.is, Is::Unknown | Is::Stale) { "Not known if ready" } else { "Not ready" }, worst.why)) };
    // A fix that a review found issues in is not finished on any line, also where it is. That is
    // said once of the advisory, by its review.
    let (mut lines, mut backports) = (lines, backports);
    if let Some(issues) = release.released.is_none().then(|| issues(releases, inputs, &entry.ghsa)).flatten() {
        for on in lines.iter_mut().filter(|on| release.wants(entry, &on.line) && (!on.at.is_empty() || on.mark.is.done())) {
            on.mark = if on.mark.is.done() { issues.clone() } else { Mark::new(Is::NotDone, format!("{}. {}", issues.why, on.mark.why)) };
        }
        if matches!(backports.is, Is::Done | Is::Look) {
            backports = issues;
        }
    }
    let landed = Mark::worst(lines.iter().map(|on| &on.mark));
    Row { order, advisory, fix, review, backports, lines, landed, ready, lacks }
}

/// Whether an advisory has a pull request that fixes it, and whether that is reviewed. A fix on
/// main is both, whatever its pull request says, unless a label says a review found issues.
fn fixed(releases: &Releases, release: &Release, inputs: &Evidence, stacks: &[Stack], at: usize, main: &Mark) -> (Mark, Mark) {
    let entry = &release.advisories[at];
    if release.released.is_some() {
        let out = Mark::new(Is::Done, release.when()).given(&inputs.releases);
        return (out.clone(), out);
    }
    let by = &inputs.branches.mark;
    let on_main = match stacks.iter().find(|stack| stack.line == MAIN) {
        Some(stack) => stack.has(release, at),
        None => (main.is == Is::Done).then(|| main.clone()),
    };
    let pull = entry.fix.and_then(|number| inputs.branches.file.as_ref()?.pulls.get(&number));
    let (fix, review) = match (on_main, entry.fix, pull) {
        (Some(on), _, _) => (on.clone(), on),
        (None, None, _) => (Mark::new(Is::NotDone, "no pull request"), Mark::new(Is::Unknown, "no pull request to review")),
        (None, Some(number), None) => {
            let review = if entry.reviewed { Mark::new(Is::Done, "marked reviewed").given(&inputs.releases) } else { Mark::new(Is::InProgress, "not marked reviewed") };
            (Mark::new(Is::Unknown, format!("#{number}, not fetched")), review)
        }
        (None, Some(number), Some(pull)) => {
            let fix = match pull.state.as_str() {
                "merged" => Mark::new(Is::Done, format!("#{number} merged")),
                "closed" => Mark::new(Is::NotDone, format!("#{number} closed, not merged")),
                _ => Mark::new(Is::InProgress, format!("#{number} open")),
            };
            let review = match (pull.state.as_str(), pull.review.as_deref(), pull.checks.as_deref()) {
                ("merged", _, _) => Mark::new(Is::Done, "merged"),
                ("closed", _, _) => Mark::new(Is::NotDone, "closed, not merged"),
                // Nothing fetched about its review: use what is written.
                (_, None, None) if entry.reviewed => Mark::new(Is::Done, "marked reviewed"),
                (_, None, None) => Mark::new(Is::InProgress, "not marked reviewed"),
                (_, review, checks) => {
                    let is = match (review, checks) {
                        (Some("changes_requested"), _) | (_, Some("failure")) => Is::NotDone,
                        (Some("approved"), Some("success")) => Is::Done,
                        _ => Is::InProgress,
                    };
                    Mark::new(is, format!("{}, checks {}", review.unwrap_or("review not fetched").replace('_', " "), checks.unwrap_or("not fetched")))
                }
            };
            (fix.given(by), review.given(by))
        }
    };
    let review = match signoff::review_issues(releases, inputs.labels.file.as_deref(), &entry.ghsa) {
        Some(given) => Mark::new(Is::NotDone, signoff::said(given).replacen("Signed off", "Issues found", 1)),
        None => review.given(&inputs.labels_for(!releases.review_issues.is_empty())),
    };
    (fix, review)
}

/// Whether an advisory's backports are done: the fix is on every branch that needs it but main.
/// Until then, whether there is a pull request for each.
fn backports(release: &Release, inputs: &Evidence, stacks: &[Stack], at: usize, lines: &[OnLine]) -> Mark {
    let entry = &release.advisories[at];
    let needing: Vec<&OnLine> = lines.iter().filter(|on| release.wants(entry, &on.line)).collect();
    if needing.is_empty() {
        return Mark::new(Is::NotNeeded, "not affected on any branch");
    }
    if release.released.is_some() {
        return Mark::new(Is::Done, release.when()).given(&inputs.releases);
    }
    let there: Vec<Mark> = needing
        .iter()
        .filter_map(|on| match stacks.iter().find(|stack| stack.line == on.line) {
            Some(stack) => stack.has(release, at),
            None => (on.mark.is == Is::Done).then(|| on.mark.clone()),
        })
        .collect();
    let missing: Vec<&str> = needing.iter().map(|on| on.line.as_str()).filter(|line| !entry.backports.contains_key(*line)).collect();
    if there.len() == needing.len() {
        let worst = Mark::worst(&there);
        if worst.is == Is::Done { Mark::new(Is::Done, if stacks.is_empty() { "marked merged" } else { "on every branch" }) } else { worst }
    } else if !missing.is_empty() {
        Mark::new(Is::NotDone, format!("no backport for {}", missing.join(", ")))
    } else {
        Mark::new(Is::InProgress, "listed, not on every branch")
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::branches::{BRANCHES, Fetched as FetchedBranches};
    use crate::inputs::tests::at_minute;
    use crate::linked::LINKED;
    use crate::patchset::{Line, PATCHES, Patch};
    use crate::releases::{self, Config, RELEASES};
    use crate::tests::FORGE;
    use crate::{ADVISORIES, ADVISORY, views};
    use crusti_sdk::data::{self, Fetched, Given, give, give_as};
    use crusti_sdk::labels;
    use crusti_sdk::view::{Cell, Node};
    use serde_json::{Value, json};

    const TODAY: &str = "2099-01-10";
    const NOW: &str = "2099-01-10T06:00:00Z";
    const A: &str = "GHSA-aaaa-aaaa-aaaa";
    const B: &str = "GHSA-bbbb-bbbb-bbbb";

    /// Evidence that can be relied on, with these files. One not given is missing, but for the
    /// patches and the labels, of which nothing is asked.
    pub fn fine(today: &str, advisories: Option<Advisories>, branches: Option<Branches>) -> Evidence {
        fn of<T>(file: Option<T>, called: &str) -> Relied<T> {
            let mark = if file.is_some() { Mark::new(Is::Done, "") } else { Mark::new(Is::Unknown, format!("No {called}")) };
            Relied { file: file.map(Rc::new), mark }
        }
        let fine = || Mark::new(Is::Done, "");
        let advisories = of(advisories, "advisories");
        Evidence { today: today.into(), releases: fine(), every: advisories.mark.clone(), advisories, branches: of(branches, "branches"), patches: Relied { file: None, mark: fine() }, labels: Relied { file: None, mark: fine() }, loading: false }
    }

    const CONFIG: &str = r#"
pulls: acme/widget
changelog: [changes.yaml]
override: [pass]
review_issues: [issues]
checks: [cve, {check: versions, signed: [ok]}, credits, ghsa, fix, review, lines]
sets:
- {name: fixes, branch: "fixes/{line}", upstream: "base/{line}", source: "example/widget:{line}"}
releases:
- name: Next
  slug: next
  target: 2099-01-20
  branches: ["v1.2"]
  advisories:
  - {ghsa: GHSA-aaaa-aaaa-aaaa, fix: 10, backports: {"v1.2": 11}}
  - {ghsa: GHSA-bbbb-bbbb-bbbb, fix: 20, backports: {"v1.2": 21}}
"#;

    /// Everything a release is made from, as its commands read it, which are all done.
    #[derive(Clone)]
    struct Made {
        config: Value,
        advisories: Advisories,
        fetched: Value,
        patches: Patches,
        labels: Value,
        /// When each file was made, and the kinds that are not there, cannot be read or are old.
        at: std::collections::BTreeMap<&'static str, &'static str>,
        given: Vec<(&'static str, Given, bool)>,
        today: &'static str,
        /// The releases the branches and the patches are made from, if not these.
        of: Option<Value>,
    }

    fn sha(digit: &str) -> String {
        digit.repeat(40)
    }

    /// A patch whose commit has this body, and names an advisory in the changelog.
    fn patch_of(digit: &str, body: &str, ghsa: &str) -> Patch {
        Patch {
            name: format!("{digit}.patch"),
            text: format!("From {} Mon Sep 17 00:00:00 2001\nFrom: Someone <someone@example.org>\nSubject: [PATCH] Fix\n\n{body}\n---\n\ndiff --git a/changes.yaml b/changes.yaml\n+++ b/changes.yaml\n+{ghsa}\n--\n2.45.0\n", sha(digit)),
        }
    }

    /// A patch that names an advisory, and has a description.
    fn patch(digit: &str, ghsa: &str) -> Patch {
        patch_of(digit, &format!("A long header is read past its end.\n\n{ghsa}"), ghsa)
    }

    /// A patch that names an advisory, and has no description.
    fn bare(digit: &str, ghsa: &str) -> Patch {
        patch_of(digit, &format!("Fixes {ghsa}\n\nSigned-off-by: Someone <someone@example.org>"), ghsa)
    }

    impl Made {
        fn new() -> Made {
            let advisory = |id: &str| {
                let mut advisory = Advisory::of_forge(&crate::tests::given(), FORGE, "acme/widget").unwrap();
                (advisory.id, advisory.state, advisory.cve) = (id.into(), State::Draft, Some("CVE-2099-1".into()));
                advisory.credits.iter_mut().for_each(|credit| credit.state = "accepted".into());
                advisory
            };
            let compare = |line: &str, one: &str, two: &str| json!({"base": format!("base/{line}"), "head": format!("fixes/{line}"), "ahead": 2, "behind": 0, "tip": sha(two), "commits": [{"sha": sha(one), "subject": "Fix a"}, {"sha": sha(two), "subject": "Fix b"}]});
            let pull = |number: u64, title: &str| json!({"number": number, "title": title, "state": "open", "review": "approved", "checks": "success", "subjects": [title]});
            let checks = |line: &str, on: &str| json!({"branch": format!("fixes/{line}"), "state": "success", "at": "2099-01-09T00:00:00Z", "sha": sha(on)});
            let source = |line: &str| json!({"upstream": format!("base/{line}"), "repo": "example/widget", "branch": line, "behind": 0});
            let line = |name: &str, one: &str, two: &str| Line { set: "fixes".into(), line: name.into(), branch: format!("fixes/{name}"), base: Some(sha("9")), public: Some("public/main".into()), tip: Some(sha(two)), applies: true, patches: vec![patch(one, A), patch(two, B)], ..Line::default() };
            Made {
                config: serde_yaml::from_str(CONFIG).unwrap(),
                advisories: Advisories { schema: crate::SCHEMA, unpublished: true, advisories: vec![advisory(A), advisory(B)], ..Advisories::default() },
                fetched: json!({
                    "branches": ["fixes/main", "base/main", "fixes/v1.2", "base/v1.2"],
                    "compares": [compare("main", "a", "b"), compare("v1.2", "c", "d")],
                    "pulls": [pull(10, "Fix a"), pull(11, "[v1.2] Fix a"), pull(20, "Fix b"), pull(21, "[v1.2] Fix b")],
                    "checks": [checks("main", "b"), checks("v1.2", "d")],
                    "sources": [source("main"), source("v1.2")],
                }),
                patches: Patches { schema: patchset::SCHEMA, unpublished: true, lines: vec![line("main", "a", "b"), line("v1.2", "c", "d")], ..Patches::default() },
                labels: json!({"schema": labels::SCHEMA, "given": [{"kind": ADVISORY, "id": A, "label": "ok"}, {"kind": ADVISORY, "id": B, "label": "ok"}]}),
                at: Default::default(),
                given: Vec::new(),
                today: TODAY,
                of: None,
            }
        }

        fn when(&self, kind: &str) -> &str {
            self.at.get(kind).copied().unwrap_or(NOW)
        }

        /// Gives the plugin its files, and what it makes of them.
        fn read(&self) -> (Releases, Evidence) {
            let releases = |config: &Value| Releases::of_config(serde_json::from_value::<Config>(config.clone()).unwrap(), FORGE, self.when(RELEASES.0)).unwrap();
            let from = releases(self.of.as_ref().unwrap_or(&self.config));
            let branches = Branches::of_forge(&from, serde_json::from_value::<FetchedBranches>(self.fetched.clone()).unwrap(), self.when(BRANCHES.0)).unwrap();
            let patches = Patches { generated: self.when(PATCHES.0).into(), releases: from.digest(), ..self.patches.clone() };
            let releases = releases(&self.config);
            let advisories = Advisories { generated: self.when(ADVISORIES.0).into(), ..self.advisories.clone() };
            let mut labels = self.labels.clone();
            labels["generated"] = self.when(crusti_sdk::core::LABELS).into();
            let text = |value: Value| Given::Loaded(value.to_string());
            give(RELEASES.0, "", text(json!(releases)));
            give(BRANCHES.0, "", text(json!(branches)));
            give(PATCHES.0, "", text(json!(patches)));
            give(LINKED.0, "", Given::Missing);
            at_minute(&format!("{}T06:00", self.today));
            give(ADVISORIES.0, "", text(json!(advisories)));
            give(crusti_sdk::core::LABELS, "", text(labels.clone()));
            for (kind, given, old) in &self.given {
                match given {
                    // The same file, but old.
                    Given::Loaded(text) if text.is_empty() => {
                        let same = match *kind {
                            kind if kind == RELEASES.0 => json!(releases),
                            kind if kind == BRANCHES.0 => json!(branches),
                            kind if kind == PATCHES.0 => json!(patches),
                            kind if kind == crusti_sdk::core::LABELS => labels.clone(),
                            _ => json!(advisories),
                        };
                        give_as(kind, "", Given::Loaded(same.to_string()), *old);
                    }
                    given => give_as(kind, "", given.clone(), *old),
                }
            }
            let inputs = Evidence::of(&Inputs::read());
            (releases, inputs)
        }
    }

    /// What the verdict is expected to be: the headings, then each advisory's readiness, and
    /// part of why, which a heading says.
    type Expected<'a> = (Is, Is, [Is; 2], &'a str);

    /// The status of each patch on a branch's page.
    fn patch_rows(releases: &Releases, file: &Branches, inputs: &Evidence, name: &str) -> Vec<String> {
        let page = branches::branch(releases, file, inputs, name);
        let table = page.iter().find_map(|node| match node { Node::Table(table) if table.name == "patches" => Some(table), _ => None });
        table.map(|table| table.rows.iter().map(|row| format!("{:?}", row.last().unwrap())).collect()).unwrap_or_default()
    }

    #[test]
    fn a_patch_that_is_in_the_way_is_not_fine_on_its_branch_s_page() {
        let rows = |change: fn(&mut Made)| {
            let mut made = Made::new();
            change(&mut made);
            let (releases, inputs) = made.read();
            patch_rows(&releases, inputs.branches.file.as_ref().unwrap(), &inputs, "fixes/v1.2")
        };
        assert!(rows(|_| {}).iter().all(|row| row.contains("text: \"fine\"") && row.contains("state: Good")));
        const ELSE: &str = "GHSA-9999-9999-9999";
        fn also(made: &mut Made, body: &str) {
            made.patches.lines[1].patches[0] = patch_of("c", &format!("A long header is read past its end.\n\nFixes {A}{body}"), A);
        }
        // Each is said in the row of the patch that it is of, the first or the second.
        type Case = (&'static str, fn(&mut Made), usize, &'static str);
        let cases: [Case; 8] = [
            ("names another advisory", |made| also(made, &format!("\n{ELSE}")), 0, "It names GHSA-9999-9999-9999"),
            ("names another advisory", |made| made.patches.lines[1].patches[0].text = made.patches.lines[1].patches[0].text.replace("\n--\n", &format!("\n+{}\n--\n", ELSE.to_lowercase().replace('-', "_"))), 0, "It names GHSA-9999-9999-9999"),
            ("does not name its advisory", |made| made.patches.lines[1].patches[0] = patch("c", "none"), 0, "not named"),
            ("no description", |made| made.patches.lines[1].patches[0] = bare("c", A), 0, "has no description"),
            ("undoes another", |made| made.patches.lines[1].patches[1] = patch_of("d", &format!("It is read once.\n\nFixes {B}\n\nThis reverts commit {}.", sha("c")), B), 1, "reverts a fix before it"),
            ("cannot be given out", |made| made.patches.lines[1].applies = false, 0, "cannot be given out"),
            ("changes nothing", |made| made.patches.lines[1].empty = vec!["c.patch".into()], 0, "changes nothing"),
            ("extra", |made| add(made, "e", "Something else", "none"), 2, "no upcoming release"),
        ];
        for (text, change, at, why) in cases {
            let rows = rows(change);
            assert!(rows[at].contains(&format!("text: {text:?}")) && rows[at].contains(why) && !rows[at].contains("state: Good") && !rows[at].contains("\"fine\""), "{text}: {rows:?}");
            let only = !["cannot be given out", "changes nothing"].contains(&text);
            assert!(!only || rows.iter().enumerate().all(|(other, row)| other == at || !row.contains(&format!("text: {text:?}"))), "{text}: {rows:?}");
        }
    }

    fn expect(what: &str, made: &Made, (vulnerabilities, patches, rows, why): Expected) {
        let (releases, inputs) = made.read();
        let release = &releases.releases[0];
        let verdict = of(&releases, release, &inputs);
        let is: Vec<Is> = verdict.rows.iter().map(|row| row.ready.is).collect();
        let said = format!("{what}: {:?} {:?} {:?}", verdict.vulnerabilities, verdict.patches, verdict.rows.iter().map(|row| &row.ready).collect::<Vec<_>>());
        assert_eq!((verdict.vulnerabilities.is, verdict.patches.as_ref().map(|mark| mark.is)), (vulnerabilities, Some(patches)), "{said}");
        assert_eq!(is, rows, "{said}");
        assert!(said.contains(why), "{why}: {said}");
        // What is shown is the verdict: the headings, the numbers, and the list's squares.
        let page = releases::release(&releases, &release.slug, &inputs, &Ok(Rc::default()), Vec::new());
        let heading = |name: &str| page.iter().find_map(|node| match node { Node::Heading { text, state, why, .. } if text == name => Some((*state, why.clone().unwrap_or_default())), _ => None }).unwrap_or_else(|| panic!("{page:?}"));
        assert_eq!(heading("Vulnerabilities"), (vulnerabilities.going(), verdict.vulnerabilities.sentence()), "{what}");
        assert_eq!(heading("Patches"), (patches.going(), verdict.patches.as_ref().unwrap().sentence()), "{what}");
        let list = format!("{:?}", releases::list(&releases, &inputs));
        let shown = format!("{page:?}");
        // The list has a dot for the release and for each branch, with why on hover, and no word.
        let dot = |is: Is, why: &str| format!("{:?}", Node::Mark { state: is.going().unwrap_or_default(), why: why.into() });
        let both = format!("Vulnerabilities: {} Patches: {}", verdict.vulnerabilities.sentence(), verdict.patches.as_ref().unwrap().sentence());
        assert!(list.contains(&dot(verdict.vulnerabilities.is.max(verdict.patches.as_ref().unwrap().is), &both)), "{what}: {list}");
        for stack in &verdict.stacks {
            assert!(list.contains(&dot(stack.mark.is, &stack.whole().sentence())) && stack.whole().why.len() > 5, "{what}: {stack:?} {list}");
        }
        for word in ["in progress", "not done", "not known", "out of date", "does not agree", "done"] {
            assert!(!list.contains(&format!("text: \"{word}\"")), "{what}: {list}");
        }
        // What someone has to look at is said in the row of the patch on its branch's page, and
        // nowhere else. Above that it is a colour, whose hover says which patch.
        let words = "in the fix by its title only";
        let tab = inputs.branches.file.as_ref().map(|file| format!("{:?}", branches::overview(&releases, file, &inputs))).unwrap_or_default();
        assert!(![&shown, &list, &tab].iter().any(|page| page.contains(words)), "{what}");
        for (stack, branch) in verdict.stacks.iter().filter_map(|stack| Some((stack, stack.branch?))) {
            let looks = stack.checked.looks(None);
            let rows = patch_rows(&releases, inputs.branches.file.as_ref().unwrap(), &inputs, &branch.name);
            assert!(rows.iter().enumerate().all(|(at, row)| row.contains(words) == looks.contains(&at)), "{what}: {rows:?}");
            assert_eq!(stack.look.is_some(), !looks.is_empty(), "{what}");
            let Some(look) = &stack.look else { continue };
            assert!(shown.contains(look.but()) && stack.mark.is >= Look, "{what}: {look:?}");
            let page = format!("{:?}", branches::branch(&releases, inputs.branches.file.as_ref().unwrap(), &inputs, &branch.name));
            assert!(!page.contains(look.but()), "{what}: {page}");
            // So it is in the column's heading, the patch's cell and the last row.
            let table = branches::of_release(&releases, release, &inputs, &verdict);
            let head = table.head.iter().find(|head| head.text == stack.line).unwrap();
            assert!(head.title.as_ref().unwrap().contains(look.but()) && !matches!(head.state, None | Some(Going::Good)), "{what}: {head:?}");
        }
        // No row of a branch's page is green for a patch that is in the way.
        if let Some(file) = &inputs.branches.file {
            for branch in verdict.stacks.iter().filter_map(|stack| stack.branch) {
                let checked = branches::check(&releases, branch);
                for (at, row) in patch_rows(&releases, file, &inputs, &branch.name).iter().enumerate() {
                    let bad = checked.patches[at].1 != branches::Is::Fine || !against(&releases, branch, &checked, at, &inputs).is_empty() || checked.folds(at).is_some() || checked.looks(None).contains(&at) || read(branch, &checked, &inputs).unusable.is_some();
                    assert_eq!(row.contains("state: Good"), !bad && read(branch, &checked, &inputs).known.is <= Done, "{what}: {row}");
                }
            }
        }
        // The Patches tab is green only if every branch is, as is a branch's page.
        if let Some(file) = &inputs.branches.file {
            let tab = format!("{:?}", branches::overview(&releases, file, &inputs).into_iter().filter(|node| matches!(node, Node::Table(_))).collect::<Vec<_>>());
            let green = |text: &str| !["Bad", "Warn"].iter().any(|state| text.contains(&format!("state: {state}"))) && !["Failed", "Cancelled", "Other"].iter().any(|went| text.contains(&format!("went: {went}")));
            assert_eq!(green(&tab.replace("title: Some(\"No patches pull request is written for main\"), state: Bad", "").replace("title: Some(\"No patches pull request is written for v1.2\"), state: Bad", "")), verdict.stacks.iter().all(|stack| stack.mark.is <= Done), "{what}: {tab}");
            for stack in verdict.stacks.iter().filter(|stack| stack.unusable.is_some() || stack.known.is > Done) {
                let page = format!("{:?}", branches::branch(&releases, file, &inputs, stack.branch.map_or("fixes/v1.2", |branch| &branch.name)));
                assert!(!page.contains("text: \"fine\"") && !page.contains("text: \"nothing\""), "{what}: {page}");
            }
        }
        for (at, row) in verdict.rows.iter().enumerate() {
            // A fix has landed once it is on every line that needs it, not only on main.
            assert_eq!(row.landed.is == Done, row.lines.iter().all(|on| on.mark.is <= Done), "{what}: {:?}", row.lines);
            let number = format!("{:?}", releases::number(at, &row.ready));
            assert!(shown.contains(number.trim_start_matches("Of([").trim_end_matches("])")), "{what}: {number}");
            assert!(list.contains(&format!("went: {:?}", row.ready.is.went())), "{what}: {list}");
        }
        // The advisories list says the same: which are ready, and which have landed.
        let inputs = Inputs::read();
        let asked = views::Asked { resolution: Some(views::Resolution::Ready), ..views::Asked::default() };
        let page = views::page(&inputs, &asked);
        if let Some(Node::Table(table)) = page.iter().find(|node| matches!(node, Node::Table(table) if table.name == "advisories")) {
            let listed = format!("{:?}", table.rows);
            for (entry, row) in release.advisories.iter().zip(&verdict.rows) {
                let held = matches!(inputs.advisories.as_ref().unwrap().advisories.iter().find(|of| of.id == entry.ghsa), Some(of) if matches!(of.state, State::Triage | State::Draft | State::Published));
                assert_eq!(listed.contains(&crate::advisory::href(&entry.ghsa)), held && row.ready.is.done(), "{what}: {listed}");
            }
            let every = format!("{:?}", views::page(&inputs, &views::Asked { all: true, ..views::Asked::default() }));
            let landed = verdict.rows.iter().zip(&release.advisories).filter(|(row, entry)| matches!(row.landed.is, Done | Look) && matches!(inputs.advisories.as_ref().unwrap().advisories.iter().find(|of| of.id == entry.ghsa), Some(of) if of.state == State::Draft)).count();
            assert_eq!(every.matches("its fix has landed").count(), landed, "{what}: {every}");
            // A fix that someone has to look at is ready, in amber, with what on hover.
            for (entry, row) in release.advisories.iter().zip(&verdict.rows).filter(|(_, row)| row.ready.is == Look) {
                assert!(!every.contains(&crate::advisory::href(&entry.ghsa)) || every.contains(&format!("text: \"ready\", title: Some({:?}), state: Warn", row.ready.sentence())), "{what}: {every}");
            }
            assert!(!every.contains(words), "{what}");
        }
        // Nothing is green unless everything is, and whatever is not says why.
        assert!(vulnerabilities != Is::Done || verdict.rows.iter().all(|row| row.ready.is == Is::Done), "{said}");
        for mark in [&verdict.vulnerabilities].into_iter().chain(&verdict.patches).chain(verdict.rows.iter().map(|row| &row.ready)) {
            assert!(!mark.why.trim().is_empty() && !mark.why.ends_with(": "), "{said}");
        }
    }

    use Is::{Done, InProgress, Inconsistent, Look, NotDone, Stale, Unknown};

    #[test]
    fn a_commit_that_names_another_advisory_is_the_fix_of_that() {
        let mut made = Made::new();
        made.patches.lines[0].patches[0] = patch("a", B);
        let (releases, inputs) = made.read();
        let verdict = of(&releases, &releases.releases[0], &inputs);
        let row = &verdict.rows[0];
        // So the one that its pull request is for has none.
        assert_eq!((row.lines[0].mark.is, row.landed.is, row.ready.is), (NotDone, NotDone, NotDone), "{row:?}");
        let wrong: Vec<_> = verdict.stacks[0].wrong.iter().map(|(text, mark)| (text.as_str(), mark.is)).collect();
        assert!(wrong == [("1 missing", NotDone), ("1 to fold", NotDone)], "{wrong:?}");
    }

    #[test]
    fn what_a_commit_says_is_not_known_without_its_patch() {
        let (releases, mut inputs) = Made::new().read();
        assert_eq!(of(&releases, &releases.releases[0], &inputs).rows[0].ready.is, Done);
        // Nothing is wrong with the files, and yet the commit's message was not read.
        let branches = Rc::make_mut(inputs.branches.file.as_mut().unwrap());
        branches.branches[1].commits[0].described = None;
        let verdict = of(&releases, &releases.releases[0], &inputs);
        assert_eq!((verdict.rows[0].ready.is, verdict.rows[1].ready.is), (Unknown, Done));
        assert!(verdict.rows[0].ready.why.contains("what its commit message says is not known"), "{:?}", verdict.rows[0].ready);
    }

    #[test]
    fn only_a_release_still_to_come_has_advisories_that_are_ready_for_it() {
        let mut made = Made::new();
        made.config["releases"][0]["released"] = "2099-01-09".into();
        made.advisories.advisories.iter_mut().for_each(|advisory| advisory.state = State::Published);
        let (releases, inputs) = made.read();
        assert_eq!(of(&releases, &releases.releases[0], &inputs).vulnerabilities.is, Done);
        let shown = format!("{:?}", views::page(&Inputs::read(), &views::Asked { all: true, resolution: Some(views::Resolution::Ready), ..views::Asked::default() }));
        assert!(!shown.contains(&crate::advisory::href(A)), "{shown}");
    }

    #[test]
    fn a_release_is_green_only_when_everything_it_needs_is_there_and_done() {
        expect("as made", &Made::new(), (Done, Done, [Done, Done], "Everything required is done"));
        type Change = fn(&mut Made);
        let states: Vec<(&str, Change, Expected)> = vec![
            // What is on the branches.
            ("a fix the line does not want", |made| { made.config["releases"][0]["advisories"][1] = json!({"ghsa": B, "fix": 20, "unaffected": ["v1.2"]}); }, (Inconsistent, NotDone, [Done, Inconsistent], "this line does not need")),
            ("patches not seen", |made| made.fetched["compares"][1]["ahead"] = 7.into(), (Unknown, Unknown, [Unknown, Unknown], "could undo a fix")),
            ("patches that are not the branch's", |made| made.fetched["compares"][1]["tip"] = sha("e").into(), (Inconsistent, Inconsistent, [Inconsistent, Inconsistent], "are not those it is said to have")),
            ("a patch for no release", |made| add(made, "e", "Something else", "none"), (Unknown, NotDone, [Unknown, Unknown], "not only for advisories of this release")),
            ("a patch for no release, before the fixes", |made| { add(made, "e", "Something else", "none"); reorder(made, [2, 0, 1]); }, (NotDone, NotDone, [NotDone, NotDone], "after 1 patch that is not a fix")),
            ("a fix twice", |made| add(made, "e", "Fix a", A), (NotDone, NotDone, [NotDone, Done], "2 patches for this advisory: #1 and #3. Fold them into one")),
            ("fixes out of order", |made| reorder(made, [1, 0]), (NotDone, NotDone, [Done, NotDone], "out of order")),
            ("a fix not there", |made| drop(made), (NotDone, NotDone, [Done, NotDone], "not on the branch")),
            ("a fix reverted", |made| add(made, "e", "Revert \"Fix a\"", "none"), (NotDone, NotDone, [NotDone, Unknown], "a later patch reverts it")),
            ("a fix reverted and put back", |made| { add(made, "e", "Revert \"Fix b\"", "none"); add(made, "f", "Reapply \"Fix b\"", "none"); }, (Unknown, NotDone, [Unknown, Unknown], "not only for advisories of this release")),
            ("a fix its commit does not name", |made| made.patches.lines[0].patches[1] = patch_of("b", "A long header is read past its end.", "none"), (NotDone, NotDone, [Done, NotDone], "The advisory is not named in its commit message or the changelog")),
            // What its message names goes before its title.
            ("a fix under another title", |made| retitle(made, 1, "Another title"), (Done, Done, [Done, Done], "Everything")),
            ("a fix under another title, its ids fetched", |made| { retitle(made, 1, "Another title"); made.fetched["compares"][1]["commits"][1]["ids"] = json!([B]); }, (Done, Done, [Done, Done], "Everything")),
            ("a fix under another title that names its CVE", |made| { retitle(made, 1, "Another title"); made.advisories.advisories[1].cve = Some("CVE-2099-10002".into()); made.fetched["compares"][1]["commits"][1]["ids"] = json!(["CVE-2099-10002"]); }, (Done, Done, [Done, Done], "Everything")),
            ("a fix under another title that names no advisory", |made| { retitle(made, 1, "Another title"); made.patches.lines[1].patches[1] = patch("d", "none"); }, (NotDone, NotDone, [Unknown, NotDone], "not on the branch")),
            ("a fix with the ids not fetched", |made| made.fetched["compares"][1]["commits"][1]["ids"] = Value::Null, (Done, Done, [Done, Done], "Everything")),
            ("a fix that names another advisory", |made| made.patches.lines[1].patches[1] = patch("d", A), (NotDone, NotDone, [NotDone, NotDone], "not on the branch")),
            ("a fix on main that names another advisory", |made| made.patches.lines[0].patches[0] = patch("a", B), (NotDone, NotDone, [NotDone, NotDone], "not on the branch")),
            ("a fix, and another of its title that names another advisory", |made| add(made, "e", "Fix a", B), (NotDone, NotDone, [Done, NotDone], "#2 and #3. Fold them into one")),
            ("a fix that names two advisories", |made| made.patches.lines[1].patches[1] = patch_of("d", &format!("It is broken.\n\n{A} and {B}"), &format!("{A} {B}")), (Done, Done, [Done, Done], "Everything")),
            ("a fix under another title that names two advisories", |made| { retitle(made, 1, "Another title"); made.patches.lines[1].patches[1] = patch_of("d", &format!("It is broken.\n\n{A} and {B}"), &format!("{A} {B}")); }, (Unknown, NotDone, [Unknown, Unknown], "or a commit names it with others")),
            ("a patch that names an advisory that is fixed before it", |made| add(made, "e", "Something else", A), (NotDone, NotDone, [NotDone, Done], "#1 and #3. Fold them into one")),
            ("a revert that names what it takes out", |made| add(made, "e", "Revert \"Fix a\"", A), (NotDone, NotDone, [NotDone, Unknown], "a later patch reverts it")),
            ("a fix that is a revert of something else", |made| { drop(made); add(made, "e", "Revert \"Something else\"", B); }, (Done, Done, [Done, Done], "Everything")),
            // It is no fix, so it may undo any before it.
            ("a revert of something else", |made| add(made, "e", "Revert \"Something else\"", "none"), (Unknown, NotDone, [Unknown, Unknown], "cannot be told")),
            ("a revert of a title that is cut", |made| add(made, "e", "Revert \"Fix a, and then a title that goes on and is c…", "none"), (Unknown, NotDone, [Unknown, Unknown], "cannot be told")),
            ("a fix reverted twice over", |made| ["Revert \"Fix b\"", "Reapply \"Fix b\"", "Revert \"Reapply \"Fix b\"\""].iter().zip(["e", "f", "1"]).for_each(|(title, digit)| add(made, digit, title, "none")), (NotDone, NotDone, [Unknown, NotDone], "a later patch reverts it")),
            ("a revert under another title", |made| { add(made, "e", "Undo it", "none"); made.patches.lines[1].patches[2] = patch_of("e", &format!("It breaks the build.\n\nThis reverts commit {}.", sha("c")), "none"); }, (NotDone, NotDone, [NotDone, Unknown], "a later patch reverts it")),
            ("a revert under another title of the last of two", |made| { add(made, "e", "Take it out", "none"); made.patches.lines[1].patches[2] = patch_of("e", &format!("It breaks the build.\n\nThis reverts commit {}.", sha("d")), A); }, (NotDone, NotDone, [Unknown, NotDone], "a later patch reverts it")),
            ("a revert under another title of a commit that is not there", |made| { add(made, "e", "Take it out", "none"); made.patches.lines[1].patches[2] = patch_of("e", &format!("This reverts commit {}.", sha("7")), "none"); }, (Unknown, NotDone, [Unknown, Unknown], "cannot be told")),
            // Whether it can be given out.
            ("patches that do not apply", |made| (made.patches.lines[1].applies, made.patches.lines[1].problem) = (false, Some("the patches do not apply on the base".into())), (NotDone, NotDone, [NotDone, NotDone], "The patches on fixes/v1.2 cannot be given out: the patches do not apply on the base")),
            ("patches with a problem that are said to apply", |made| made.patches.lines[1].problem = Some("the base is on no public branch".into()), (NotDone, NotDone, [NotDone, NotDone], "cannot be given out: the base is on no public branch")),
            ("patches not shown to apply", |made| made.patches.lines[1].applies = false, (NotDone, NotDone, [NotDone, NotDone], "they are not shown to apply on a public commit")),
            ("patches with no base", |made| made.patches.lines[0].base = None, (NotDone, NotDone, [NotDone, NotDone], "not shown to apply on a public commit")),
            ("patches on a base not shown to be public", |made| made.patches.lines[1].public = None, (NotDone, NotDone, [NotDone, NotDone], "not shown to apply on a public commit")),
            ("a patch that changes nothing", |made| made.patches.lines[1].empty = vec!["c.patch".into()], (NotDone, NotDone, [NotDone, NotDone], "not shown to apply on a public commit")),
            ("patches that could not be made", |made| { let line = &mut made.patches.lines[1]; (line.applies, line.problem) = (false, Some("fixes/v1.2 is not in the clone".into())); line.patches.clear(); }, (Unknown, NotDone, [Unknown, Unknown], "fixes/v1.2 is not in the clone")),
            // It shows which commit is taken to be the fix.
            ("a patch that mentions an advisory not fixed", |made| { drop(made); add(made, "e", "Add a test", B); }, (Done, Done, [Done, Done], "Everything")),
            // What they give away.
            ("a fix that names an advisory of no release too", |made| made.patches.lines[1].patches[1] = patch("d", &format!("{B} GHSA-xxxx-xxxx-xxxx")), (Done, NotDone, [Done, Done], "Patches that name GHSA-xxxx-xxxx-xxxx, which is not of this release")),
            ("a fix that names another CVE too", |made| made.patches.lines[0].patches[1] = patch("b", &format!("{B} CVE-2099-7777")), (Done, NotDone, [Done, Done], "Patches that name CVE-2099-7777, which is not of this release")),
            ("a fix that names its CVE too", |made| made.patches.lines[0].patches[1] = patch("b", &format!("{B} CVE-2099-1")), (Done, Done, [Done, Done], "Everything")),
            ("a fix that names an advisory dropped from the release", |made| { made.config["releases"][0]["dropped"] = json!([{"ghsa": "GHSA-xxxx-xxxx-xxxx"}]); made.patches.lines[1].patches[1] = patch("d", &format!("{B} GHSA-xxxx-xxxx-xxxx")); }, (Done, NotDone, [Done, Done], "Patches that name GHSA-xxxx-xxxx-xxxx, which is not of this release")),
            ("a fix whose ids, as fetched, are more than its patch has", |made| made.fetched["compares"][1]["commits"][1]["ids"] = json!([B, "GHSA-xxxx-xxxx-xxxx"]), (Done, NotDone, [Done, Done], "Patches that name GHSA-xxxx-xxxx-xxxx, which is not of this release")),
            // What its commits say of it.
            ("a fix with no description", |made| made.patches.lines[1].patches[1] = bare("d", B), (NotDone, NotDone, [Done, NotDone], "patch 2 of fixes/v1.2. The commit has no description")),
            ("a fix on main with no description", |made| made.patches.lines[0].patches[0] = bare("a", A), (NotDone, NotDone, [NotDone, Done], "patch 1 of fixes/main. The commit has no description")),
            ("a patch for no release with no description", |made| { add(made, "e", "Something else", "none"); made.patches.lines[1].patches[2] = patch_of("e", "Signed-off-by: Someone <someone@example.org>", "none"); }, (Unknown, NotDone, [Unknown, Unknown], "not only for advisories of this release")),
            ("a fix with a message that is not known", |made| made.patches.lines[1].patches[1] = patch("e", B), (Inconsistent, Inconsistent, [Inconsistent, Inconsistent], "have different commits of it")),
            ("a fix with no name and no description", |made| made.patches.lines[0].patches[1] = patch_of("b", "Signed-off-by: Someone <someone@example.org>", "none"), (NotDone, NotDone, [Done, NotDone], "or the changelog. The commit has no description")),
            ("a fix out of order with no description", |made| { made.patches.lines[1].patches[1] = bare("d", B); reorder(made, [1, 0]); }, (NotDone, NotDone, [Done, NotDone], "out of order. The commit has no description")),
            ("a branch behind its base", |made| { made.fetched["compares"][1]["behind"] = 2.into(); made.fetched["compares"][1]["since"] = "2099-01-08T00:00:00Z".into(); }, (Done, InProgress, [Done, Done], "2 behind base/v1.2, for 2 days")),
            ("a branch long behind its base", |made| { made.fetched["compares"][1]["behind"] = 2.into(); made.fetched["compares"][1]["since"] = "2099-01-02T00:00:00Z".into(); }, (Done, NotDone, [Done, Done], "for 8 days")),
            ("a base behind what it follows", |made| made.fetched["sources"][1]["behind"] = 3.into(), (Done, InProgress, [Done, Done], "3 behind example/widget:v1.2")),
            ("a base against what it follows not known", |made| made.fetched["sources"] = json!([]), (Done, Unknown, [Done, Done], "against example/widget:main not known")),
            ("a branch not on the forge", |made| made.fetched["branches"] = json!(["fixes/main", "base/main", "base/v1.2"]), (NotDone, NotDone, [NotDone, NotDone], "fixes/v1.2 is not on the forge")),
            // Its CI.
            ("CI failing", |made| made.fetched["checks"][1]["state"] = "failure".into(), (Done, NotDone, [Done, Done], "CI failing")),
            ("CI not known", |made| made.fetched["checks"] = json!([]), (Done, Unknown, [Done, Done], "CI not known")),
            ("CI on another commit", |made| made.fetched["checks"][1]["sha"] = sha("c").into(), (Done, Stale, [Done, Done], "which is not the branch's last commit")),
            ("CI on no commit that is known", |made| made.fetched["checks"][1]["sha"] = Value::Null, (Done, Unknown, [Done, Done], "not known to be on the branch's last commit")),
            // The advisories.
            ("a report", |made| made.advisories.advisories[0].state = State::Triage, (NotDone, Done, [NotDone, Done], "not accepted yet")),
            ("a public advisory", |made| made.advisories.advisories[0].state = State::Published, (Inconsistent, Done, [Inconsistent, Done], "already public")),
            ("a closed advisory", |made| made.advisories.advisories[0].state = State::Closed, (Inconsistent, Done, [Inconsistent, Done], "was closed")),
            ("a withdrawn advisory", |made| made.advisories.advisories[0].state = State::Withdrawn, (Inconsistent, Done, [Inconsistent, Done], "was withdrawn")),
            ("an advisory not collected", |made| { made.advisories.advisories.pop(); }, (Unknown, Done, [Done, Unknown], "not in the collected advisories")),
            ("an advisory that could not be read", |made| { made.advisories.advisories.pop(); made.advisories.unreadable = vec![B.into()]; }, (Unknown, Done, [Done, Unknown], "could not be read when")),
            ("no CVE", |made| made.advisories.advisories[0].cve = None, (NotDone, Done, [NotDone, Done], "CVE")),
            ("a CVE requested", |made| { made.advisories.advisories[0].cve = None; made.config["releases"][0]["advisories"][0]["cve_requested"] = "2099-01-04".into(); }, (InProgress, Done, [InProgress, Done], "requested 2099-01-04, not yet issued")),
            ("no fixed version", |made| made.advisories.advisories[1].affected[0].patched.clear(), (NotDone, Done, [Done, NotDone], "no fixed version")),
            ("a credit not accepted", |made| made.advisories.advisories[1].credits = ["accepted", "pending"].map(|state| crate::Credit { login: "someone".into(), kind: "reporter".into(), state: state.into() }).into(), (InProgress, Done, [Done, InProgress], "in progress")),
            ("a check not signed off", |made| { made.labels["given"].as_array_mut().unwrap().pop(); }, (InProgress, Done, [Done, InProgress], "not signed off (ok)")),
            // The labels.
            ("a review that found issues", |made| label(made, A, "issues"), (NotDone, NotDone, [NotDone, Done], "Issues found (issues)")),
            ("a review that found issues, and an override", |made| { label(made, A, "issues"); label(made, A, "pass"); }, (NotDone, NotDone, [NotDone, Done], "Issues found (issues)")),
            ("a public advisory that is passed", |made| { made.advisories.advisories[0].state = State::Published; label(made, A, "pass"); }, (Done, Done, [Done, Done], "Everything")),
            ("a report that is passed", |made| { made.advisories.advisories[0].state = State::Triage; label(made, A, "pass"); }, (NotDone, Done, [NotDone, Done], "a report that is not accepted yet")),
            ("a withdrawn advisory that is passed", |made| { made.advisories.advisories[0].state = State::Withdrawn; label(made, A, "pass"); }, (Inconsistent, Done, [Inconsistent, Done], "was withdrawn")),
            // The release as written.
            ("an entry left out", |made| made.config["releases"][0]["advisories"].as_array_mut().unwrap().push(json!({"fix": 30})), (NotDone, NotDone, [Done, Done], "has no advisory, so it is left out")),
            ("a backport not listed", |made| { made.config["releases"][0]["advisories"][1]["backports"] = json!({}); drop_line(made, 1); }, (NotDone, NotDone, [Done, NotDone], "no backport for v1.2")),
        ];
        for (what, change, expected) in states {
            let mut made = Made::new();
            change(&mut made);
            expect(what, &made, expected);
        }
    }

    /// Adds a commit to the last branch, and its patch, which names an advisory.
    fn add(made: &mut Made, digit: &str, subject: &str, ghsa: &str) {
        let compare = &mut made.fetched["compares"][1];
        compare["ahead"] = (compare["ahead"].as_u64().unwrap() + 1).into();
        compare["tip"] = sha(digit).into();
        compare["commits"].as_array_mut().unwrap().push(json!({"sha": sha(digit), "subject": subject}));
        made.patches.lines[1].patches.push(patch(digit, ghsa));
        settle(made, 1);
    }

    /// Gives a commit of the last branch another title.
    fn retitle(made: &mut Made, at: usize, title: &str) {
        made.fetched["compares"][1]["commits"][at]["subject"] = title.into();
    }

    /// Makes a branch's tip, its CI run and its patches agree with its commits.
    fn settle(made: &mut Made, at: usize) {
        let commits = made.fetched["compares"][at]["commits"].as_array().unwrap();
        let (count, last) = (commits.len(), commits.last().unwrap()["sha"].as_str().unwrap().to_string());
        made.fetched["compares"][at]["ahead"] = count.into();
        made.fetched["compares"][at]["tip"] = last.clone().into();
        made.fetched["checks"][at]["sha"] = last.clone().into();
        made.patches.lines[at].tip = Some(last);
    }

    /// Puts the last branch's commits in another order.
    fn reorder(made: &mut Made, order: impl IntoIterator<Item = usize> + Clone) {
        let commits = made.fetched["compares"][1]["commits"].as_array().unwrap().clone();
        made.fetched["compares"][1]["commits"] = order.clone().into_iter().map(|at| commits[at].clone()).collect();
        made.patches.lines[1].patches = order.into_iter().map(|at| made.patches.lines[1].patches[at].clone()).collect();
        settle(made, 1);
    }

    /// Takes the last commit off a branch.
    fn drop_line(made: &mut Made, at: usize) {
        made.fetched["compares"][at]["commits"].as_array_mut().unwrap().pop();
        made.patches.lines[at].patches.pop();
        settle(made, at);
    }

    fn drop(made: &mut Made) {
        drop_line(made, 1);
    }

    fn label(made: &mut Made, id: &str, label: &str) {
        made.labels["given"].as_array_mut().unwrap().push(json!({"kind": ADVISORY, "id": id, "label": label}));
    }

    #[test]
    fn nothing_is_green_without_every_file_or_by_one_that_is_old_or_from_another_run() {
        let labels = crusti_sdk::core::LABELS;
        for (kind, called) in [(RELEASES.0, "releases"), (ADVISORIES.0, "advisories"), (BRANCHES.0, "branches"), (PATCHES.0, "patches"), (labels, "labels")] {
            let check = |made: &Made, is: Is, why: &str| {
                let (releases, inputs) = made.read();
                let verdict = of(&releases, &releases.releases[0], &inputs);
                assert_eq!((verdict.vulnerabilities.is, verdict.patches.as_ref().unwrap().is), (is, is), "{called}, {why}: {verdict:?}");
                assert!(verdict.notes.iter().any(|note| note.contains(why)), "{called}, {why}: {:?}", verdict.notes);
                assert!(verdict.vulnerabilities.why.contains(why), "{called}, {why}: {:?}", verdict.vulnerabilities);
                let page = format!("{:?}", releases::release(&releases, "next", &inputs, &Ok(Rc::default()), Vec::new()));
                assert!(page.contains(&format!("{:?}", Node::problem(verdict.notes[0].clone()))), "{page}");
            };
            if kind == labels {
                // They are written only as they change, so whenever that was is fine.
                for at in ["2098-01-01T00:00:00Z", ""] {
                    let mut made = Made::new();
                    made.at.insert(kind, at);
                    expect(called, &made, (Done, Done, [Done, Done], "Everything"));
                }
            } else {
                // Old: two days to the minute, unless the config says.
                let mut made = Made::new();
                made.at.insert(kind, "2099-01-08T06:00:30Z");
                expect(called, &made, (Done, Done, [Done, Done], "Everything"));
                made.at.insert(kind, "2099-01-08T05:59:30Z");
                check(&made, Stale, &format!("security/{called}.json was last collected 2 days ago, at 2099-01-08 05:59 UTC. Check the job that builds the site"));
                made.config["fresh_days"] = 3.into();
                expect(called, &made, (Done, Done, [Done, Done], "Everything"));
                made.config["fresh_days"] = 1.into();
                made.at.insert(kind, "2099-01-09T05:59:30Z");
                check(&made, Stale, "1 day ago");
                // When it was made is not known, or is yet to come.
                for (at, why) in [("", "does not say when it was collected"), ("now", "does not say when it was collected"), ("2099-01-10T06:06:00Z", "which is still to come")] {
                    let mut made = Made::new();
                    made.at.insert(kind, at);
                    check(&made, Unknown, why);
                }
            }
            // The copy from before it changed.
            let mut made = Made::new();
            made.given = vec![(kind, Given::Loaded(String::new()), true)];
            check(&made, Stale, "could not be fetched, so this is from the one before it");
            // The releases are shown only if they are loaded (`plugin`).
            if kind == RELEASES.0 {
                continue;
            }
            // Not there, not readable, or of another schema.
            let unread = format!("{called}.json could not be fetched or read");
            for (given, why) in [(Given::Missing, format!("{called}.json). The job that builds the site has to collect it")), (Given::Failed, unread.clone()), (Given::Loaded("{".into()), unread), (Given::Loaded(r#"{"schema": 99}"#.into()), format!("{called}.json has version 99 of its format"))] {
                let mut made = Made::new();
                made.given = vec![(kind, given, false)];
                check(&made, Unknown, &why);
            }
        }
        // Branches and patches made from releases that were different, or that do not say.
        let mut made = Made::new();
        let mut before = made.config.clone();
        before["releases"][0]["advisories"].as_array_mut().unwrap().swap(0, 1);
        made.of = Some(before);
        expect("made from other releases", &made, (Inconsistent, Inconsistent, [Inconsistent, Inconsistent], "security/branches.json was made for other releases than those in security/releases.json"));
        for (of, is) in [("", Unknown), ("0000000000000000", Inconsistent)] {
            let made = Made::new();
            let mut file = json!(branches_file(&made));
            file["releases"] = of.into();
            let made = Made { given: vec![(BRANCHES.0, Given::Loaded(file.to_string()), false)], ..made };
            expect("branches", &made, (is, is, [is, is], "branches"));
            let mut made = Made::new();
            made.read();
            let Fetched::Loaded(file) = data::fetched::<Patches>(PATCHES.0, "") else { panic!() };
            made.given = vec![(PATCHES.0, Given::Loaded(json!(Patches { releases: of.into(), ..(*file).clone() }).to_string()), false)];
            expect("patches", &made, (is, is, [is, is], "patches"));
        }
        // A line that a file does not have.
        let mut made = Made::new();
        made.patches.lines.pop();
        expect("a line with no patches", &made, (Unknown, Unknown, [Unknown, Unknown], "security/patches.json does not have that branch"));
        // Patches read at another commit than the branch.
        let mut made = Made::new();
        made.patches.lines[0].patches[0] = patch("e", A);
        expect("patches of other commits", &made, (Inconsistent, Inconsistent, [Inconsistent, Inconsistent], "have different commits of it"));
        // Only what is public.
        let mut made = Made::new();
        made.advisories.unpublished = false;
        made.advisories.advisories.pop();
        expect("only published advisories", &made, (Unknown, Unknown, [Unknown, Unknown], "has only those that are"));
        // But what is known of one of them is, when it is in no release.
        let (releases, inputs) = made.read();
        assert!(complete(Some(&releases), &inputs, A, None).checks.iter().all(|(_, mark)| mark.is == Done));
    }

    /// The branches file as the plugin is given it.
    fn branches_file(made: &Made) -> Branches {
        made.read();
        match data::fetched::<Branches>(BRANCHES.0, "") {
            Fetched::Loaded(file) => (*file).clone(),
            _ => panic!(),
        }
    }

    #[test]
    fn without_the_time_nothing_is_relied_on() {
        Made::new().read();
        give(crusti_sdk::core::MINUTE, "", Given::Loading);
        let inputs = Evidence::of(&Inputs::read());
        for mark in [&inputs.releases, &inputs.advisories.mark, &inputs.every, &inputs.branches.mark, &inputs.patches.mark] {
            assert!(mark.is == Unknown && mark.why.contains("does not know what time it is"), "{mark:?}");
        }
    }

    #[test]
    fn a_file_still_loading_is_waited_for() {
        let made = Made::new();
        assert!(!made.read().1.loading);
        for kind in [ADVISORIES.0, BRANCHES.0, PATCHES.0, crusti_sdk::core::LABELS] {
            let made = Made { given: vec![(kind, Given::Loading, false)], ..made.clone() };
            assert!(made.read().1.loading, "{kind}");
        }
    }

    #[test]
    fn labels_are_needed_only_if_the_releases_ask_something_of_them() {
        let mut made = Made::new();
        made.given = vec![(crusti_sdk::core::LABELS, Given::Missing, false)];
        for key in ["override", "review_issues"] {
            made.config[key] = json!([]);
        }
        made.config["checks"][1] = "versions".into();
        expect("no labels asked for", &made, (Done, Done, [Done, Done], "Everything"));
        let no_labels = "The labels are missing from this page, so what they sign off is not counted: this site has no list of labels (labels.json). The job that builds the site has to collect it".to_string();
        // A review that may have found issues is not done.
        made.config["review_issues"] = json!(["issues"]);
        let (releases, inputs) = made.read();
        let verdict = of(&releases, &releases.releases[0], &inputs);
        assert_eq!((verdict.rows[0].review.is, &verdict.rows[0].review.why), (Unknown, &no_labels));
        // Nor is it known whether a check is signed off.
        made.config["checks"][1] = json!({"check": "versions", "signed": ["ok"]});
        let (releases, inputs) = made.read();
        let verdict = of(&releases, &releases.releases[0], &inputs);
        assert_eq!(verdict.rows[0].advisory.check(Check::Versions), Mark::new(Unknown, no_labels));
    }

    #[test]
    fn a_branch_that_is_not_there_is_not_made_up_for_by_what_is_written() {
        let mut made = Made::new();
        for at in 0..2 {
            let entry = &mut made.config["releases"][0]["advisories"][at];
            (entry["landed"], entry["backported"], entry["reviewed"]) = ("2099-01-05".into(), "2099-01-06".into(), true.into());
        }
        made.fetched["branches"] = json!(["base/main", "fixes/v1.2", "base/v1.2"]);
        expect("main not there", &made, (NotDone, NotDone, [NotDone, NotDone], "fixes/main is not on the forge"));
        // Only a release with no branches goes by it.
        made.config["sets"] = json!([]);
        made.fetched = json!({"branches": ["main"], "pulls": made.fetched["pulls"]});
        let (releases, inputs) = made.read();
        let verdict = of(&releases, &releases.releases[0], &inputs);
        assert_eq!((verdict.vulnerabilities.is, verdict.patches.is_none()), (Done, true), "{verdict:?}");
        made.config["releases"][0]["advisories"][1]["landed"] = Value::Null;
        let (releases, inputs) = made.read();
        assert_eq!(of(&releases, &releases.releases[0], &inputs).rows[1].lines[0].mark, Mark::new(NotDone, "not marked landed"));
    }

    #[test]
    fn a_fix_that_undoes_one_before_it_says_so() {
        // The first fix, then the second, whose message says that the first is out.
        let with = |body: &str| {
            let mut made = Made::new();
            made.patches.lines[1].patches[1] = patch_of("d", &format!("A long header is read past its end.\n\nFixes {B}\n\n{body}"), B);
            made
        };
        expect("with more text", &with("It is read once."), (Done, Done, [Done, Done], "Everything"));
        // It names the first: by its title, its advisory or its pull request, as of the branch or of main.
        for body in ["* Fix b\n* Revert \"Fix a\"", &format!("This reverts {A}."), "This reverts PR #11", "This reverts https://forge.example/acme/widget/pull/10", "The first try, #11, is out:\n#11 was reverted.", "---\nThis reverts #11."] {
            expect(body, &with(body), (NotDone, NotDone, [NotDone, Done], "a later patch reverts it"));
        }
        // On main, a backport's pull request is the same fix.
        let mut made = Made::new();
        made.patches.lines[0].patches[1] = patch_of("b", &format!("It is read once.\n\nFixes {B}\n\nReverts #11."), B);
        expect("a backport's number on main", &made, (NotDone, NotDone, [NotDone, Done], "a later patch reverts it"));
        // Nothing is said of it by one that names none of them, as a fix is often a revert of what
        // was there before.
        for body in ["This reverts the fix.", "Roll back the patch to the header map.", "This reverts #12.", "The first try (#12) was reverted.", "- Reapply \"Fix a\"", "This reverts part of #11", "#11 is removed.", "Follow-up to #11, which removed the old reader.", "Back out 0123456789", "Revert \"Something else\"", "This reverts commit 0123456789."] {
            let made = with(body);
            expect(body, &made, (Done, Done, [Done, Done], "Everything"));
            let (releases, inputs) = made.read();
            assert!(patch_rows(&releases, inputs.branches.file.as_ref().unwrap(), &inputs, "fixes/v1.2").iter().all(|row| row.contains("\"fine\"")), "{body}");
        }
        // Also if that is its title, and its advisory is known only from its message.
        for title in ["Revert \"Add a reader\"", "Revert \"Add a reader (#7)\" (#30)", "Undo the reader"] {
            let mut made = Made::new();
            retitle(&mut made, 1, title);
            made.patches.lines[1].patches[1] = patch_of("d", &format!("It reads past the end.\n\nThis reverts commit {}.\n\nFixes {B}", sha("7")), B);
            expect(title, &made, (Done, Done, [Done, Done], "Everything"));
        }
        // By the CVE of the first, and by its own.
        let cve = |id: &str| {
            let mut made = with(&format!("This takes out what {id} was about."));
            (made.advisories.advisories[0].cve, made.advisories.advisories[1].cve) = (Some("CVE-2099-10001".into()), Some("CVE-2099-10002".into()));
            made.patches.lines[1].patches[1] = patch_of("d", &format!("It is read once.\n\nFixes {B}\n\nReverts {id}."), B);
            made
        };
        expect("its own CVE", &cve("CVE-2099-10002"), (Done, Done, [Done, Done], "Everything"));
        expect("the CVE of the first", &cve("CVE-2099-10001"), (NotDone, NotDone, [NotDone, Done], "a later patch reverts it"));
        // That a patch has a file that is not text is normal: only its row says so, in grey.
        let mut made = with("It is read once.");
        made.patches.lines[1].patches[0].text.push_str("GIT binary patch\nliteral 1\nIcmZQz\n");
        expect("a file that is not text", &made, (Done, Done, [Done, Done], "Everything"));
        let (releases, inputs) = made.read();
        assert!(patch_rows(&releases, inputs.branches.file.as_ref().unwrap(), &inputs, "fixes/v1.2")[0].contains("Muted(\"has a file that is not text\")"));
        assert!(!format!("{:?}", releases::release(&releases, "next", &inputs, &Ok(Rc::default()), Vec::new())).contains("not text"));
        // By the sha of the first, also below a line that ends the message for `git am`.
        for body in [format!("This reverts commit {}.", sha("c")), format!("---\nThis reverts commit {}.", sha("c"))] {
            expect(&body, &with(&body), (NotDone, NotDone, [NotDone, Done], "a later patch reverts it"));
        }
    }

    #[test]
    fn a_patch_that_is_no_fix_says_nothing_of_those_after_it() {
        let mut made = Made::new();
        add(&mut made, "e", "Something else", "none");
        reorder(&mut made, [0, 2, 1]);
        let (releases, inputs) = made.read();
        let is = |made: &Evidence| branches::check(&releases, &made.branches.file.as_ref().unwrap().branches[1]).patches.iter().map(|(_, is)| *is).collect::<Vec<_>>();
        assert_eq!(is(&inputs), [branches::Is::Unsure, branches::Is::Unknown, branches::Is::Fine]);
        // Nor does one that takes it out undo a fix.
        made.patches.lines[1].patches[2] = patch_of("d", &format!("It is read once.\n\nFixes {B}\n\nThis reverts commit {}.", sha("e")), B);
        reorder(&mut made, [1, 0, 2]);
        let (releases, inputs) = made.read();
        assert!(patch_rows(&releases, inputs.branches.file.as_ref().unwrap(), &inputs, "fixes/v1.2")[2].contains("\"fine\""));
    }

    #[test]
    fn a_patch_that_is_no_fix_leaves_those_before_it_not_known() {
        for title in ["Partially revert the fix", "Drop the fix", "Use the old reader", "Update the changelog"] {
            let mut made = Made::new();
            add(&mut made, "e", title, "none");
            expect(title, &made, (Unknown, NotDone, [Unknown, Unknown], "cannot be told"));
            // It is in the way already, so it is not one of those to look at.
            let (releases, inputs) = made.read();
            assert_eq!(branches::check(&releases, &inputs.branches.file.as_ref().unwrap().branches[1]).looks(None).len(), 0, "{title}");
            // Only those that are before it.
            reorder(&mut made, [0, 2, 1]);
            expect(title, &made, (NotDone, NotDone, [Unknown, NotDone], "after 1 patch that is not a fix"));
        }
        // One that names what it undoes does undo that.
        for title in ["Revert \"Fix a\" (#30)", "Undo 'Fix a'", "Back out #11"] {
            let mut made = Made::new();
            add(&mut made, "e", title, "none");
            expect(title, &made, (NotDone, NotDone, [NotDone, Unknown], "a later patch reverts it"));
        }
    }

    #[test]
    fn a_second_patch_for_an_advisory_is_part_of_its_fix() {
        // As the follow-up says of the first: its pull request, its title or its advisory.
        let bodies = [
            format!("Follow-up to {A}. The first patch checks one header. This checks them all."),
            format!("Follow-up to #11 for {A}: trailers are checked too. This can be reverted by the guard `widget.length`."),
            format!("\"Fix a\" left a way around it. This removes that, with the old reader.\n\nFixes {A}"),
            format!("The limit that #10 added is dropped, as {A} needs a lower one."),
        ];
        for body in &bodies {
            // After the first, at the end, and before it.
            for (order, second) in [([0, 2, 1], 1), ([0, 1, 2], 2), ([2, 0, 1], 1), ([2, 1, 0], 2)] {
                let mut made = Made::new();
                add(&mut made, "e", "Check the trailers too", "none");
                made.patches.lines[1].patches[2] = patch_of("e", body, A);
                reorder(&mut made, order);
                // Only its own fix is not finished, and that is all that is wrong.
                let why = format!("2 patches for this advisory: #1 and #{}. Fold them into one", second + 1);
                expect(body, &made, (NotDone, NotDone, [NotDone, Done], &why));
                let (releases, inputs) = made.read();
                let verdict = of(&releases, &releases.releases[0], &inputs);
                let wrong: Vec<_> = verdict.stacks[1].wrong.iter().map(|(text, mark)| (text.as_str(), mark.why.clone())).collect();
                let table = branches::of_release(&releases, &releases.releases[0], &inputs, &verdict);
                let heads: Vec<_> = verdict.stacks.iter().map(|stack| table.head.iter().find(|head| head.text == stack.line).unwrap()).collect();
                assert!(heads[0].state == Some(Going::Good) && heads[1].state == Some(Going::Bad) && heads[1].title.as_ref().unwrap().contains(&why), "{body}: {heads:?}");
                assert_eq!(wrong, [("1 to fold", format!("{A}: {why}"))], "{body}");
                assert_eq!((verdict.rows[0].lines[1].mark.is, &verdict.rows[0].lines[1].mark.why, verdict.rows[0].lines[1].at.len()), (NotDone, &why, 2), "{body}");
                for (at, row) in patch_rows(&releases, inputs.branches.file.as_ref().unwrap(), &inputs, "fixes/v1.2").iter().enumerate() {
                    let first = format!("\"fold patch {} into this\"", second + 1);
                    let red = |text: &str| row.contains(text) && row.contains(&why) && row.contains("state: Bad") && !row.contains("\"fine\"");
                    assert!(if at == second { red("\"fold into patch 1\"") } else if at == 0 { red(&first) } else { row.contains("\"fine\"") }, "{body}: {row}");
                }
            }
        }
        // Each of them has to name it and be described, and any of them can be undone.
        let with = |body: &str, changelog: &str| {
            let mut made = Made::new();
            add(&mut made, "e", "Check the trailers too", "none");
            made.patches.lines[1].patches[2] = patch_of("e", body, changelog);
            made
        };
        expect("no description", &with(&format!("Fixes {A}"), A), (NotDone, NotDone, [NotDone, Done], "Fold them into one. Patch 3: The commit has no description"));
        expect("it undoes the first", &with(&format!("It is another way.\n\nReverts #11.\n\nFixes {A}"), A), (NotDone, NotDone, [NotDone, Unknown], "a later patch reverts it"));
        let mut undone = with(&bodies[0], A);
        add(&mut undone, "f", "Revert \"Check the trailers too\"", "none");
        expect("it is undone", &undone, (NotDone, NotDone, [NotDone, Unknown], "a later patch reverts it"));
        // Out of order are only the first patches of each fix.
        let mut moved = with(&bodies[0], A);
        reorder(&mut moved, [1, 0, 2]);
        expect("the fixes out of order", &moved, (NotDone, NotDone, [NotDone, NotDone], "out of order"));
    }

    #[test]
    fn a_fix_is_by_the_whole_of_its_pull_request() {
        // The fixes' commits are on the branches one by one, not by their pull requests' titles.
        let mut made = Made::new();
        let subjects = |made: &mut Made, at: usize, title: &str, subjects: &[&str]| (made.fetched["pulls"][at]["title"], made.fetched["pulls"][at]["subjects"]) = (title.into(), json!(subjects));
        subjects(&mut made, 2, "The second", &["Fix b", "Update the changelog"]);
        subjects(&mut made, 3, "[v1.2] The second", &["Fix b", "Update the changelog"]);
        // Only some of them are there: on main the fix, on the other only what rides along.
        made.fetched["compares"][1]["commits"][1]["subject"] = "Update the changelog".into();
        expect("part of a fix", &made, (Unknown, NotDone, [Unknown, Unknown], "only some of its pull request's commits"));
        // All of them are.
        made.fetched["compares"][1]["commits"][1]["subject"] = "Fix b".into();
        for (at, digit) in [(0, "e"), (1, "f")] {
            made.fetched["compares"][at]["commits"].as_array_mut().unwrap().push(json!({"sha": sha(digit), "subject": "Update the changelog"}));
            made.patches.lines[at].patches.push(patch(digit, "none"));
            settle(&mut made, at);
        }
        expect("all of a fix", &made, (NotDone, NotDone, [Done, NotDone], "main: 2 patches for this advisory: #2 and #3. Fold them into one"));
        // One of them names the advisory, which is enough until then. If neither does, it is not named.
        let mut unnamed = made.clone();
        unnamed.patches.lines[0].patches[1] = patch("b", "none");
        expect("a fix no commit of names its advisory", &unnamed, (NotDone, NotDone, [Done, NotDone], "The advisory is not named"));
        // But each of them needs a description.
        let mut undescribed = made.clone();
        undescribed.patches.lines[0].patches[2] = patch_of("e", "Signed-off-by: Someone <someone@example.org>", "none");
        expect("a fix with one commit not described", &undescribed, (NotDone, NotDone, [Done, NotDone], "Fold them into one. Patch 3: The commit has no description"));
        // One of them is undone, so the fix is not there.
        let mut undone = made.clone();
        add(&mut undone, "1", "Revert \"Update the changelog\"", "none");
        expect("part of a fix undone", &undone, (NotDone, NotDone, [Unknown, NotDone], "Something required is missing or failing"));
        let (releases, inputs) = undone.read();
        assert!(of(&releases, &releases.releases[0], &inputs).rows[1].lines[1].mark.why.contains("a later patch reverts it"));
        // It is out of the second branch, so there is nothing to look at there.
        let (releases, inputs) = undone.read();
        assert_eq!(of(&releases, &releases.releases[0], &inputs).stacks.iter().map(|stack| stack.look.is_some()).collect::<Vec<_>>(), [true, false]);
        // What the pull requests of both have is the fix of neither.
        subjects(&mut made, 0, "The first", &["Update the changelog"]);
        subjects(&mut made, 1, "[v1.2] The first", &["Update the changelog"]);
        (made.patches.lines[0].patches[0], made.patches.lines[1].patches[0]) = (patch("a", "none"), patch("c", "none"));
        let (releases, inputs) = made.read();
        let verdict = of(&releases, &releases.releases[0], &inputs);
        assert!(verdict.rows[0].lines.iter().all(|on| on.at.is_empty() && on.mark.is == NotDone), "{verdict:?}");
    }

    #[test]
    fn the_parts_of_one_fix_do_not_name_the_advisory_of_another() {
        // Both fixes are on the branches in two parts each, and only the first names its advisory.
        let mut made = Made::new();
        for (at, title, subjects) in [(0, "The first", ["Fix a", "Test a"]), (1, "[v1.2] The first", ["Fix a", "Test a"]), (2, "The second", ["Fix b", "Test b"]), (3, "[v1.2] The second", ["Fix b", "Test b"])] {
            (made.fetched["pulls"][at]["title"], made.fetched["pulls"][at]["subjects"]) = (title.into(), json!(subjects));
        }
        let parts = |made: &mut Made, of_a: &str, of_b: &str| {
            for (at, digits) in [(0, ["a", "1", "b", "2"]), (1, ["c", "3", "d", "4"])] {
                let commits = digits.iter().zip(["Fix a", "Test a", "Fix b", "Test b"]).map(|(digit, title)| json!({"sha": sha(digit), "subject": title})).collect();
                made.fetched["compares"][at]["commits"] = Value::Array(commits);
                made.patches.lines[at].patches = digits.iter().zip([of_a, "none", of_b, "none"]).map(|(digit, id)| patch(digit, id)).collect();
                settle(made, at);
            }
        };
        parts(&mut made, A, B);
        expect("two fixes of two parts", &made, (NotDone, NotDone, [NotDone, NotDone], "main: 2 patches for this advisory: #3 and #4. Fold them into one"));
        // A part that does not name it is known only by its title.
        let (releases, inputs) = made.read();
        let page = format!("{:?}", branches::branch(&releases, inputs.branches.file.as_ref().unwrap(), &inputs, "fixes/main"));
        assert_eq!(page.matches("part of the fix only by its title").count(), 2, "{page}");
        assert!(inputs.branches.file.as_ref().unwrap().branches[0].commits.iter().map(|commit| commit.by_title).eq([false, true, false, true]));
        // That the first names the second's advisory too does not say that the second does.
        parts(&mut made, &format!("{A} {B}"), "none");
        expect("the second fix named by no part", &made, (NotDone, NotDone, [NotDone, NotDone], "The advisory is not named"));
    }

    #[test]
    fn one_pull_request_can_fix_two_advisories() {
        let mut made = Made::new();
        let entries = &mut made.config["releases"][0]["advisories"];
        (entries[1]["fix"], entries[1]["backports"]) = (10.into(), json!({"v1.2": 11}));
        for at in 0..2 {
            drop_line(&mut made, at);
            let digit = ["a", "c"][at];
            made.patches.lines[at].patches = vec![patch(digit, &format!("{A} {B}"))];
        }
        expect("one for two", &made, (Done, Done, [Done, Done], "Everything"));
        // Its commit must name both.
        made.patches.lines[0].patches = vec![patch("a", A)];
        expect("one for two that names one", &made, (NotDone, NotDone, [NotDone, NotDone], "The advisory is not named"));
        made.patches.lines[0].patches = vec![patch("a", &format!("{A} {B}"))];
        // The second is not affected on a line, where the first still needs it.
        made.config["releases"][0]["advisories"][1] = json!({"ghsa": B, "fix": 10, "unaffected": ["v1.2"]});
        expect("one for two, one of them not affected", &made, (Done, Done, [Done, Done], "Everything"));
    }

    #[test]
    fn a_fix_is_its_pull_request_s_merge_commit_before_one_with_its_title() {
        let mut made = Made::new();
        // Both pull requests for main have one title.
        (made.fetched["pulls"][0]["title"], made.fetched["pulls"][2]["title"]) = ("Fix it".into(), "Fix it".into());
        (made.fetched["pulls"][0]["merge_sha"], made.fetched["pulls"][2]["merge_sha"]) = (sha("a").into(), sha("b").into());
        for at in 0..2 {
            made.fetched["compares"][0]["commits"][at]["subject"] = "Fix it".into();
        }
        expect("two of one title", &made, (Done, Done, [Done, Done], "Everything"));
    }

    #[test]
    fn what_is_wrong_with_a_branch_is_counted_under_it() {
        let wrong = |change: fn(&mut Made)| {
            let mut made = Made::new();
            change(&mut made);
            let (releases, inputs) = made.read();
            let verdict = of(&releases, &releases.releases[0], &inputs);
            let table = format!("{:?}", branches::of_release(&releases, &releases.releases[0], &inputs, &verdict).rows.last().unwrap());
            let wrong: Vec<String> = verdict.stacks[1].wrong.iter().map(|(text, _)| text.clone()).collect();
            assert!(wrong.iter().all(|text| table.contains(&format!("text: \"{text}\""))), "{table}");
            wrong
        };
        assert!(wrong(|_| {}).is_empty());
        assert_eq!(wrong(|made| made.fetched["compares"][1]["behind"] = 2.into()), ["2 behind base"]);
        assert_eq!(wrong(|made| add(made, "e", "Revert \"Fix b\"", "none")), ["1 missing", "1 reverted", "1 maybe reverted", "1 extra"]);
        assert_eq!(wrong(|made| add(made, "e", "Revert \"Something\"", "none")), ["2 maybe reverted", "1 extra"]);
        assert_eq!(wrong(|made| add(made, "e", "Fix a", A)), ["1 to fold"]);
        assert_eq!(wrong(|made| reorder(made, [1, 0])), ["1 out of order"]);
        assert_eq!(wrong(|made| made.patches.lines[1].patches[0] = patch("c", "none")), ["1 unnamed"]);
        assert_eq!(wrong(|made| made.patches.lines[1].patches[0] = bare("c", A)), ["1 not described"]);
        // Each patch needs a description, also one for no release.
        assert_eq!(wrong(|made| { add(made, "e", "Something else", "none"); made.patches.lines[1].patches[2] = patch_of("e", "Signed-off-by: Someone <someone@example.org>", "none"); }), ["2 maybe reverted", "1 extra", "1 not described"]);
        assert_eq!(wrong(|made| made.given = vec![(PATCHES.0, Given::Missing, false)]), ["not known", "2 not read"]);
        assert_eq!(wrong(|made| { made.patches.lines[1].patches[0] = patch("e", A); }), ["does not agree", "1 not read"]);
        assert_eq!(wrong(|made| made.patches.lines[1].tip = Some(sha("e"))), ["does not agree"]);
        assert_eq!(wrong(|made| made.at = [(BRANCHES.0, "2099-01-01T00:00:00Z")].into()), ["out of date"]);
        // The branch's page says at the top that the files have different commits, and which.
        let mut made = Made::new();
        let page = |made: &Made| {
            let (releases, inputs) = made.read();
            branches::branch(&releases, inputs.branches.file.as_ref().unwrap(), &inputs, "fixes/v1.2")
        };
        let said = Node::problem(unlike("fixes/v1.2").sentence());
        assert!(!page(&made).contains(&said));
        made.patches.lines[1].tip = Some(sha("e"));
        assert_eq!(page(&made)[0], said);
    }

    #[test]
    fn no_square_is_green_by_a_file_that_cannot_be_relied_on() {
        for kind in [RELEASES.0, BRANCHES.0] {
            let mut made = Made::new();
            made.at.insert(kind, "2099-01-01T00:00:00Z");
            let (releases, inputs) = made.read();
            let verdict = of(&releases, &releases.releases[0], &inputs);
            for row in &verdict.rows {
                assert!([&row.fix, &row.review, &row.backports].into_iter().chain(row.lines.iter().map(|on| &on.mark)).all(|mark| mark.is == Stale), "{kind}: {row:?}");
            }
            // Nor is what the Patches tab says of the branches.
            let file = inputs.branches.file.clone().unwrap();
            let shown = format!("{:?}", branches::overview(&releases, &file, &inputs));
            assert!(!shown.contains("text: \"nothing\""), "{shown}");
            let branch = &file.branches[1];
            assert_eq!(fixes(&releases, branch, &branches::check(&releases, branch), &inputs).1.is, Stale);
            assert_eq!(shown.contains("went: Passed"), kind == RELEASES.0, "{shown}");
        }
    }

    #[test]
    fn a_line_the_branches_file_does_not_have_is_not_known() {
        let made = Made::new();
        let (releases, _) = made.read();
        let mut file = branches_file(&made);
        file.branches.pop();
        let made = Made { given: vec![(BRANCHES.0, Given::Loaded(json!(file).to_string()), false)], ..made };
        expect("a line with no branch", &made, (Unknown, Unknown, [Unknown, Unknown], "security/branches.json does not have that branch"));
        // The Patches tab says so, as does the page that the branch would have.
        let (_, inputs) = made.read();
        let overview = branches::overview(&releases, &file, &inputs);
        assert!(format!("{overview:?}").contains("text: \"fixes/v1.2\"") && format!("{overview:?}").contains("security/branches.json does not have that branch."), "{overview:?}");
        assert_eq!(branches::branch(&releases, &file, &inputs, "fixes/v1.2")[0], Node::problem(unread("v1.2").sentence()));
        assert_eq!(branches::branch(&releases, &file, &inputs, "fixes/v1.3")[0], Node::problem("No upcoming release has a branch called fixes/v1.3.".to_string()));
        // Its column is still there.
        let (_, inputs) = made.read();
        let table = branches::of_release(&releases, &releases.releases[0], &inputs, &of(&releases, &releases.releases[0], &inputs));
        assert_eq!(table.head.last().map(|head| (head.text.as_str(), head.state)), Some(("v1.2", Some(Going::Warn))));
    }

    #[test]
    fn the_cve_counts_when_it_is_the_only_check_asked_for() {
        let mut made = Made::new();
        made.config["checks"] = json!(["cve"]);
        // The rest of the advisory is not asked for, but its fix always is.
        made.advisories.advisories[1].weaknesses.clear();
        expect("only the CVE", &made, (Done, Done, [Done, Done], "Everything"));
        // Whether it is public counts whatever is asked for.
        let mut public = made.clone();
        public.advisories.advisories[0].state = State::Published;
        expect("public, with no check of it asked for", &public, (Inconsistent, Done, [Inconsistent, Done], "already public"));
        made.advisories.advisories[0].cve = None;
        expect("no CVE", &made, (NotDone, Done, [NotDone, Done], "CVE: "));
        made.advisories.advisories[0].cve = Some("CVE-2099-1".into());
        drop(&mut made);
        expect("no fix", &made, (NotDone, NotDone, [Done, NotDone], "not on the branch"));
    }

    #[test]
    fn a_release_with_no_advisories_is_not_done() {
        let mut made = Made::new();
        made.config["releases"][0]["advisories"] = json!([]);
        for at in 0..2 {
            made.fetched["compares"][at]["commits"] = json!([]);
            made.fetched["compares"][at]["ahead"] = 0.into();
            made.patches.lines[at].patches.clear();
        }
        let (releases, inputs) = made.read();
        let verdict = of(&releases, &releases.releases[0], &inputs);
        assert_eq!((verdict.vulnerabilities.is, verdict.vulnerabilities.why.as_str()), (InProgress, "This release has no advisories"), "{verdict:?}");
        let list = |releases: &Releases, inputs: &Evidence| format!("{:?}", releases::list(releases, inputs));
        let shown = list(&releases, &inputs);
        assert!(shown.contains("state: Warn, why: \"This release has no advisories.\"") && !shown.contains("in progress"), "{shown}");
        // That is nothing to see to once it is out.
        made.config["releases"][0]["released"] = "2099-01-09".into();
        let (releases, inputs) = made.read();
        let shown = list(&releases, &inputs);
        assert!(shown.contains("state: Good, why: \"This release has no advisories.\"") && !shown.contains("in progress"), "{shown}");
    }

    #[test]
    fn a_branch_s_tip_is_its_last_commit_only_if_all_are_there() {
        let mut made = Made::new();
        let tip = |made: &Made| made.read().1.branches.file.unwrap().branches[1].tip.clone();
        assert_eq!(tip(&made), Some(sha("d")));
        made.fetched["compares"][1]["tip"] = Value::Null;
        assert_eq!(tip(&made), Some(sha("d")));
        made.fetched["compares"][1]["ahead"] = 7.into();
        assert_eq!(tip(&made), None);
        // Then a CI run is not known to be on it.
        let (releases, inputs) = made.read();
        assert_eq!(health(&releases, &inputs.branches.file.as_ref().unwrap().branches[1], &inputs).ci.is, Unknown);
    }

    #[test]
    fn a_fix_not_on_main_yet_goes_by_its_pull_request() {
        let mut made = Made::new();
        drop_line(&mut made, 0);
        let is = |made: &Made| {
            let (releases, inputs) = made.read();
            let row = of(&releases, &releases.releases[0], &inputs).rows[1].clone();
            (row.fix.is, row.review.is, row.backports.is)
        };
        assert_eq!(is(&made), (InProgress, Done, Done));
        let cases = [("open", "approved", "failure", (InProgress, NotDone)), ("open", "changes_requested", "success", (InProgress, NotDone)), ("open", "review_required", "success", (InProgress, InProgress)), ("open", "approved", "pending", (InProgress, InProgress)), ("closed", "approved", "success", (NotDone, NotDone))];
        for (state, review, checks, (fix, reviewed)) in cases {
            let pull = &mut made.fetched["pulls"][2];
            (pull["state"], pull["review"], pull["checks"]) = (state.into(), review.into(), checks.into());
            assert_eq!(is(&made), (fix, reviewed, Done), "{state} {review} {checks}");
        }
        // What is written counts only if nothing of the review was fetched.
        let pull = &mut made.fetched["pulls"][2];
        (pull["state"], pull["review"], pull["checks"]) = ("open".into(), "review_required".into(), Value::Null);
        made.config["releases"][0]["advisories"][1]["reviewed"] = true.into();
        assert_eq!(is(&made).1, InProgress);
        made.fetched["pulls"][2]["review"] = Value::Null;
        assert_eq!(is(&made).1, Done);
        made.config["releases"][0]["advisories"][1]["reviewed"] = false.into();
        assert_eq!(is(&made).1, InProgress);
        // A merged pull request is reviewed, but its fix is still not on the branch.
        made.fetched["pulls"][2]["merged"] = true.into();
        assert_eq!(is(&made), (Done, Done, Done));
        expect("merged, not on the branch", &made, (NotDone, NotDone, [Done, NotDone], "main: not on the branch"));
    }

    #[test]
    fn patches_that_were_not_fetched_are_not_known() {
        let (releases, inputs) = Made::new().read();
        let branch = &inputs.branches.file.as_ref().unwrap().branches[0];
        assert_eq!(branch.unseen(), Some(0));
        let more = Branch { ahead: 7, ..branch.clone() };
        assert_eq!(more.unseen(), Some(5));
        // The last patch is not the tip, or there are more than are counted.
        assert_eq!(Branch { tip: Some(sha("e")), ..branch.clone() }.unseen(), None);
        assert_eq!(Branch { ahead: 1, ..branch.clone() }.unseen(), None);
        // Only what the branches file says is asked of here.
        let inputs = Evidence { patches: Relied { file: None, mark: Mark::new(Done, "") }, ..inputs.clone() };
        let said = |branch: &Branch, at: usize| {
            let checked = branches::check(&releases, branch);
            let wrong = wrong(&releases, branch, &checked, &inputs, None);
            (wrong[at].0.clone(), wrong[at].1.is)
        };
        assert_eq!(said(&more, 0), ("5 not seen".into(), Unknown));
        assert_eq!(said(&Branch { tip: Some(sha("e")), ..branch.clone() }, 0), ("other patches".into(), Inconsistent));
        // A fix that is not among those fetched may be among the others.
        let fewer = Branch { commits: branch.commits[..1].to_vec(), ahead: 2, ..branch.clone() };
        assert_eq!(said(&fewer, 0), ("1 missing".into(), Unknown));
        let (count, mark) = fixes(&releases, &fewer, &branches::check(&releases, &fewer), &inputs);
        assert_eq!((count, mark.is), (1, Unknown));
    }

    #[test]
    fn a_release_that_is_out_is_finished_when_its_advisories_are_public() {
        let mut made = Made::new();
        made.config["releases"][0]["released"] = "2099-01-09".into();
        made.advisories.advisories.iter_mut().for_each(|advisory| advisory.state = State::Published);
        // Nothing is asked of its branches, patches or labels, nor of what its advisories lack.
        made.advisories.advisories[0].cve = None;
        made.given = vec![(BRANCHES.0, Given::Missing, false), (PATCHES.0, Given::Missing, false), (crusti_sdk::core::LABELS, Given::Missing, false)];
        made.fetched = json!({"branches": ["main"]});
        let is = |made: &Made| {
            let (releases, inputs) = made.read();
            let verdict = of(&releases, &releases.releases[0], &inputs);
            (verdict.vulnerabilities.is, verdict.vulnerabilities.why.clone(), verdict.rows[1].ready.is, verdict.patches.is_none() && verdict.notes.is_empty())
        };
        assert_eq!(is(&made), (Done, "Released 2099-01-09, and every advisory is public".into(), Done, true));
        let (releases, inputs) = made.read();
        let page = format!("{:?}", releases::release(&releases, "next", &inputs, &Ok(Rc::default()), Vec::new()));
        assert!(page.contains("Branches are not tracked after release.") && !page.contains("went: Failed") && !page.contains("went: Cancelled"), "{page}");
        // One that is not public yet, was closed, or is not known.
        let with = |state: State| {
            let mut made = made.clone();
            made.advisories.advisories[1].state = state;
            is(&made)
        };
        assert_eq!([with(State::Draft).0, with(State::Triage).0, with(State::Closed).0, with(State::Withdrawn).0], [NotDone, NotDone, Inconsistent, Done]);
        assert!(with(State::Draft).1.contains("is not published, though the release is out"));
        made.advisories.advisories.pop();
        assert_eq!(is(&made).0, Unknown);
    }

    #[test]
    fn a_release_that_is_out_is_only_as_sure_as_what_says_so() {
        let mut made = Made::new();
        made.config["releases"][0]["released"] = "2098-12-09".into();
        made.config["releases"][0]["advisories"][1]["backports"] = json!({});
        made.advisories.advisories.iter_mut().for_each(|advisory| advisory.state = State::Published);
        let is = |made: &Made| {
            let (releases, inputs) = made.read();
            let verdict = of(&releases, &releases.releases[0], &inputs);
            let list = format!("{:?}", releases::list(&releases, &inputs));
            (verdict.vulnerabilities.is, verdict.rows.iter().all(|row| row.ready.is == verdict.vulnerabilities.is), list.contains("state: Bad") || list.contains("went: Failed"))
        };
        assert_eq!(is(&made), (Done, true, false));
        // Releases that are old, or do not say when they were made, are no news of it being wrong.
        for (at, then) in [("2099-01-01T00:00:00Z", Stale), ("", Unknown)] {
            made.at.insert(RELEASES.0, at);
            assert_eq!(is(&made), (then, true, false), "{at}");
        }
        // A day that is still to come is not one it was released on.
        let mut made = Made { at: Default::default(), ..made };
        let (mut releases, inputs) = made.read();
        releases.releases[0].released = Some("2099-01-11".into());
        let verdict = of(&releases, &releases.releases[0], &inputs);
        assert_eq!(verdict.vulnerabilities, Mark::new(Inconsistent, "Things that should agree do not: It is said to be released on 2099-01-11, which is still to come"));
        made.config["releases"][0]["released"] = "2099-01-10".into();
        assert_eq!(is(&made).0, Done);
    }

    #[test]
    fn a_fix_that_its_message_names_is_like_any_other_whatever_its_title_is() {
        // The same patch, with the title of its pull request, or with another, as its merge commit
        // or not. The pages differ in nothing but the title.
        let shown = |title: &str, pull: &str, merged: bool| {
            let mut made = Made::new();
            drop(&mut made);
            add(&mut made, "e", title, B);
            made.fetched["pulls"][3]["title"] = pull.into();
            if merged {
                made.fetched["pulls"][3]["merge_sha"] = sha("e").into();
            }
            expect(title, &made, (Done, Done, [Done, Done], "Everything"));
            let (releases, inputs) = made.read();
            let release = releases::release(&releases, "next", &inputs, &Ok(Rc::default()), Vec::new());
            let branch = branches::branch(&releases, inputs.branches.file.as_ref().unwrap(), &inputs, "fixes/v1.2");
            format!("{release:?} {branch:?} {:?} {:?}", crate::advisory::page(B, &Inputs::read()), releases::list(&releases, &inputs)).replace(title, "TITLE")
        };
        let same = shown("Add a test", "Add a test", false);
        assert!(shown("Fix it all", "Add a test", false) == same && shown("Fix it all", "Add a test", true) == same);
        assert_eq!(same.matches("TITLE").count(), 1, "{same}");
        // Nor if its title is that of the pull request of the other.
        let mut made = Made::new();
        retitle(&mut made, 1, "[v1.2] Fix a");
        expect("the title of another", &made, (Done, Done, [Done, Done], "Everything"));
    }

    #[test]
    fn the_patches_tab_counts_the_fixes_that_are_there() {
        let count = |change: fn(&mut Made)| {
            let mut made = Made::new();
            change(&mut made);
            let (releases, inputs) = made.read();
            let branch = &inputs.branches.file.as_ref().unwrap().branches[1];
            let (count, mark) = fixes(&releases, branch, &branches::check(&releases, branch), &inputs);
            (count, mark.is)
        };
        assert_eq!(count(|_| {}), (2, Done));
        assert_eq!(count(|made| made.patches.lines[1].patches[1] = patch("d", A)), (1, NotDone));
        assert_eq!(count(drop), (1, NotDone));
        assert_eq!(count(|made| add(made, "e", "Revert \"Fix a\"", "none")), (0, NotDone));
        assert_eq!(count(|made| add(made, "e", "Revert \"Something\"", "none")), (0, Unknown));
        assert_eq!(count(|made| made.given = vec![(PATCHES.0, Given::Missing, false)]), (2, Unknown));
        assert_eq!(count(|made| { made.at.insert(PATCHES.0, "2099-01-01T00:00:00Z"); }), (2, Stale));
    }

    #[test]
    fn a_backport_marked_merged_needs_its_pull_request() {
        // With no branches, what is written says whether it is there.
        let mut made = Made::new();
        made.config["sets"] = json!([]);
        made.fetched = json!({"branches": ["main"], "pulls": made.fetched["pulls"]});
        for at in 0..2 {
            let entry = &mut made.config["releases"][0]["advisories"][at];
            (entry["landed"], entry["backported"]) = ("2099-01-05".into(), "2099-01-06".into());
        }
        made.config["releases"][0]["advisories"][1]["backports"] = json!({});
        let (releases, inputs) = made.read();
        let verdict = of(&releases, &releases.releases[0], &inputs);
        assert_eq!([0, 1].map(|at| verdict.rows[at].lines[1].mark.is), [Done, NotDone]);
    }

    #[test]
    fn a_release_past_its_day_is_late() {
        let mut made = Made::new();
        let late = |made: &Made| {
            let (releases, inputs) = made.read();
            let verdict = of(&releases, &releases.releases[0], &inputs);
            (verdict.late, format!("{:?}", releases::release(&releases, "next", &inputs, &Ok(Rc::default()), Vec::new())).contains("It is late: it was expected on 2099-01-20."))
        };
        assert_eq!(late(&made), (false, false));
        made.config["releases"][0]["target"] = "2099-01-10".into();
        assert!(!late(&made).0);
        made.config["releases"][0]["target"] = "2099-01-09".into();
        assert!(late(&made).0);
        made.config["releases"][0]["released"] = "2099-01-10".into();
        assert!(!late(&made).0);
    }

    #[test]
    fn an_advisory_whose_fix_is_everywhere_has_a_green_number_while_its_cve_is_coming() {
        // The colour of each advisory's number in the patches table.
        let numbers = |made: &Made| {
            let (releases, inputs) = made.read();
            let verdict = of(&releases, &releases.releases[0], &inputs);
            let table = branches::of_release(&releases, &releases.releases[0], &inputs, &verdict);
            table.rows[..2].iter().map(|row| match &row[0] { Cell::Of(nodes) => match &nodes[..] { [Node::Said { state, .. }] => *state, other => panic!("{other:?}") }, other => panic!("{other:?}") }).collect::<Vec<_>>()
        };
        let mut made = Made::new();
        assert_eq!(numbers(&made), [Going::Good, Going::Good]);
        // A CVE that is requested is still to come, but nothing has failed.
        made.advisories.advisories[0].cve = None;
        made.config["releases"][0]["advisories"][0]["cve_requested"] = "2099-01-04".into();
        let (releases, inputs) = made.read();
        assert_eq!(of(&releases, &releases.releases[0], &inputs).rows[0].ready.is, InProgress);
        assert_eq!(numbers(&made), [Going::Good, Going::Good]);
        // A fix that is not finished on a line keeps it as it is, whatever the CVE.
        label(&mut made, A, "issues");
        assert_eq!(numbers(&made), [Going::Bad, Going::Good]);
        // And so does a CVE that is not even requested.
        let mut made = Made::new();
        made.advisories.advisories[0].cve = None;
        assert_eq!(numbers(&made), [Going::Bad, Going::Good]);
    }

    #[test]
    fn what_is_made_of_a_release_waits_for_nothing_that_is_still_to_come() {
        let finished = |made: &Made| {
            let (releases, inputs) = made.read();
            super::finished(&releases, &releases.releases[0], &inputs, true)
        };
        let made = Made::new();
        assert!(finished(&made));
        // A CVE that is requested is still to come.
        let mut requested = Made::new();
        requested.advisories.advisories[0].cve = None;
        requested.config["releases"][0]["advisories"][0]["cve_requested"] = "2099-01-04".into();
        assert!(finished(&requested));
        // One that is not even requested has failed, and CI that is not known is not known to pass.
        let mut none = Made::new();
        none.advisories.advisories[0].cve = None;
        assert!(!finished(&none));
        let mut unknown = Made::new();
        unknown.fetched["checks"] = json!([]);
        assert!(!finished(&unknown));
        // CI on another commit is stale, which could hide CI that is not known on another branch.
        let mut stale = Made::new();
        stale.fetched["checks"][1]["sha"] = sha("c").into();
        assert!(!finished(&stale));
    }

    #[test]
    fn a_fix_that_a_review_found_issues_in_is_red_wherever_it_is() {
        let mut made = Made::new();
        label(&mut made, A, "issues");
        let why = "A review found issues in this fix (issues)";
        let (releases, inputs) = made.read();
        let verdict = of(&releases, &releases.releases[0], &inputs);
        let [with, without] = &verdict.rows[..] else { panic!("{verdict:?}") };
        assert!(with.lines.iter().all(|on| on.mark == Mark::new(NotDone, why)) && without.lines.iter().all(|on| on.mark.is == Done), "{verdict:?}");
        assert_eq!((with.backports.is, with.landed.is, with.ready.is, without.ready.is), (NotDone, NotDone, NotDone, Done));
        // Up from there: each branch, both headings and the release.
        let table = branches::of_release(&releases, &releases.releases[0], &inputs, &verdict);
        for stack in &verdict.stacks {
            let head = table.head.iter().find(|head| head.text == stack.line).unwrap();
            assert!(head.state == Some(Going::Bad) && head.title.as_ref().unwrap().contains(why) && stack.mark.is == NotDone, "{head:?}");
        }
        assert!(verdict.patches.as_ref().unwrap().why.contains(why));
        // Every fix is there, but one is not finished.
        let last = format!("{:?}", table.rows.last().unwrap());
        assert!(last.matches("all there, 1 needs more work").count() == 2 && !last.contains("matches") && !last.contains("Good"), "{last}");
        let list = format!("{:?}", releases::list(&releases, &inputs));
        assert_eq!(list.matches(&format!(" GHSA-aaaa-aaaa-aaaa: {why}\"")).count(), 2, "{list}");
        // On the branch's page it is in the patch's row.
        let file = inputs.branches.file.as_ref().unwrap();
        let rows = patch_rows(&releases, file, &inputs, "fixes/main");
        assert!(rows[0].contains("needs more work") && rows[0].contains(why) && !rows[0].contains("\"fine\"") && rows[1].contains("\"fine\""), "{rows:?}");
        assert_eq!(fixes(&releases, &file.branches[0], &branches::check(&releases, &file.branches[0]), &inputs).1.is, NotDone);
        // With both there are two, and one that is missing is only that.
        label(&mut made, B, "issues");
        made.fetched["compares"][1]["commits"].as_array_mut().unwrap().pop();
        made.patches.lines[1].patches.pop();
        settle(&mut made, 1);
        made.fetched["compares"][1]["ahead"] = 1.into();
        made.fetched["compares"][1]["tip"] = Value::Null;
        let (releases, inputs) = made.read();
        let verdict = of(&releases, &releases.releases[0], &inputs);
        let last = format!("{:?}", branches::of_release(&releases, &releases.releases[0], &inputs, &verdict).rows.last().unwrap());
        assert!(last.contains("all there, 2 need more work") && last.contains("\"1 missing\"") && last.contains("\"1 needs more work\""), "{last}");
        assert_eq!(verdict.rows[1].lines[1].mark.why, "not on the branch");
    }

    #[test]
    fn a_base_a_little_behind_what_it_follows_is_normal() {
        let mut made = Made::new();
        // It is 2099-01-10. A file is too old after 2 days if the releases do not say.
        let shown = |made: &mut Made, since: &str| {
            (made.fetched["sources"][1]["behind"], made.fetched["sources"][1]["since"]) = (3.into(), since.into());
            let (releases, inputs) = made.read();
            let file = inputs.branches.file.as_ref().unwrap();
            let is = health(&releases, &file.branches[1], &inputs).mark().is;
            let page = format!("{:?}", branches::branch(&releases, file, &inputs, "fixes/v1.2"));
            let tab = format!("{:?}", branches::overview(&releases, file, &inputs));
            let note = "Muted(\", base 3 behind example/widget:v1.2\")";
            assert!(!tab.contains(note), "{tab}");
            (is, page.contains(note), tab.contains("base 3 behind"))
        };
        assert_eq!(shown(&mut made, "2099-01-09T00:00:00Z"), (Done, true, false));
        assert_eq!(shown(&mut made, "2099-01-07T00:00:00Z"), (InProgress, false, true));
        assert_eq!(shown(&mut made, "2099-01-02T00:00:00Z"), (NotDone, false, true));
        made.config["fresh_days"] = 3.into();
        assert_eq!(shown(&mut made, "2099-01-07T12:00:00Z"), (Done, true, false));
    }

    #[test]
    fn a_branch_s_age_counts_to_today() {
        let mut made = Made::new();
        (made.fetched["compares"][1]["behind"], made.fetched["compares"][1]["since"]) = (2.into(), "2099-01-06T00:00:00Z".into());
        made.config["fresh_days"] = 30.into();
        let standing = |made: &Made| {
            let (releases, inputs) = made.read();
            health(&releases, &inputs.branches.file.as_ref().unwrap().branches[1], &inputs).upstream
        };
        assert_eq!(standing(&made), Mark::new(InProgress, "2 behind base/v1.2, for 4 days"));
        // The file is the same, but it is some days later.
        made.today = "2099-01-12";
        assert_eq!(standing(&made), Mark::new(NotDone, "2 behind base/v1.2, for 6 days"));
    }

    #[test]
    fn the_worst_of_several_is_what_they_are() {
        let order = [Is::NotNeeded, Done, InProgress, Unknown, Stale, Inconsistent, NotDone];
        for (at, is) in order.iter().enumerate() {
            for other in &order[..=at] {
                assert_eq!(Mark::worst([&Mark::new(*other, ""), &Mark::new(*is, "")]).is, *is);
            }
            // Only what is done is green, and only by something that is.
            assert_eq!((is.going() == Some(Going::Good), is.went() == Went::Passed), (*is == Done, *is == Done));
            assert_eq!(Mark::new(Done, "").given(&Mark::new(*is, "")).is, if at > 1 { *is } else { Done });
            assert_eq!(Mark::new(NotDone, "").given(&Mark::new(*is, "")).is, NotDone);
        }
        // What is not known does not look like what is not needed.
        assert_ne!(Unknown.went(), Is::NotNeeded.went());
    }
}
