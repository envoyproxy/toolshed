//! What whoever is on-call has to do, as it is kept beside the rotation as `oncall/tasks.json`:
//! pull requests which no maintainer has, or whose review is overdue, issues to triage, and runs
//! waiting for a maintainer to approve them. What failed on the default branch is in the
//! reports, as which of its commits were not green.
//!
//! It is worked out from what GitHub's API gives, which whatever updates the data fetches, by
//! rules which it says, as projects have their own. As it is put on the site, it has only what
//! the site shows of each: numbers, logins, times, and titles, which are made plain. Nothing
//! else of what anybody wrote is kept, and nothing is linked to but GitHub, by the repository
//! and the number.

use super::reviews::{Ci, Decision, Review, reviews};
use super::same_login;
use super::{Had, Known};
use crate::model::{day_of, is_monday, seconds_of, time_of};
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeSet;

/// The most characters of a title which are kept.
pub const LONGEST_TITLE: usize = 200;

/// A pull request, as it is waiting.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Pull {
    pub number: u64,
    pub title: String,
    pub author: String,
    pub assignees: Vec<String>,
    /// When it was last updated, which is how long it has been waiting.
    pub updated: String,
    /// How many comments, and threads of review, there are of it, whether it is approved, and
    /// who approved it, or asked for changes, if that is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comments: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<Decision>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub approved_by: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changes_by: Vec<String>,
    /// How its CI is going, if that is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ci: Option<Ci>,
}

/// An issue, as it is waiting to be triaged.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Issue {
    pub number: u64,
    pub title: String,
    pub author: String,
    pub created: String,
}

/// A pull request whose CI is waiting to be approved, which is to be looked at before it is.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Deploy {
    pub number: u64,
    pub title: String,
    pub author: String,
    /// The latest run of it which is waiting, to approve, and the commit it is of, which is
    /// what is to be looked at before it is approved, if it is a commit's full sha.
    pub run: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sha: String,
    /// The branch it would merge into, against which its changes, as of `sha`, are shown, if it
    /// is a branch's name which can be linked to as it is.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub base: String,
    /// When the first of them started waiting.
    pub created: String,
}

/// What there is to do, when it was worked out, and of which repository (`owner/name`). Each
/// of the lists must be there, even if empty, so that one which is not, as it was named
/// otherwise, is not read as having nothing in it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Tasks {
    #[serde(default)]
    pub generated: String,
    #[serde(default)]
    pub repo: String,
    pub unassigned: Vec<Pull>,
    pub stalled: Vec<Pull>,
    pub triage: Vec<Issue>,
    pub deploys: Vec<Deploy>,
    /// Those of the lists, by their keys, of which GitHub did not give all there is, so that
    /// they are not shown as if they were all there is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partial: Vec<String>,
}

/// How long after they are worked out they are old, as whatever updates them has stopped, so
/// what is in them may be done, and what is not may be waiting, in hours.
pub const STALE_HOURS: i64 = 6;

impl Tasks {
    /// Whether they are old, as of `now`, as they were worked out more than `STALE_HOURS` before.
    pub fn stale(&self, now: &str) -> bool {
        seconds_of(now).zip(seconds_of(&self.generated)).is_some_and(|(now, then)| now - then > STALE_HOURS * 3_600)
    }

    /// What is known of what is waiting, as of `now`, as they were had, `known`: if they are
    /// old, only some of it, so none of them which is empty is shown as clear.
    pub fn known_at(&self, now: &str, known: Known) -> Known {
        if known.may_be_clear() && self.stale(now) { Known::Partial("The task lists are out of date, so some of what's waiting may not be shown.") } else { known }
    }

    /// That GitHub did not give all of some of them, as is said above them, if it did not.
    pub fn partly(&self) -> Option<&'static str> {
        self.partial.iter().any(|key| key != "reviews").then_some("GitHub didn't return everything when the task lists were made, so some of them may be missing some of what's waiting.")
    }

    /// That some of the reviews could not be had, as is said above them, if they could not.
    pub fn reviews_said(&self) -> Option<&'static str> {
        let partly = self.partial.iter().any(|key| key == "reviews");
        partly.then(|| super::known(super::Source::Reviews, Had::Partial, true).said()).flatten()
    }

    /// How they were had, once read: as they could not be read, if when they were worked out
    /// is not a time, as it is not if what was read is not what was written, or is nothing.
    pub fn had(&self) -> Had {
        if seconds_of(&self.generated).is_some() { Had::Loaded } else { Had::Unreadable }
    }

    /// Where something of the repository is on GitHub, as `pull/1`, `issues/1` or
    /// `actions/runs/1`, if the repository is one.
    pub fn href(&self, of: &str) -> Option<String> {
        is_repo(&self.repo).then(|| format!("https://github.com/{}/{of}", self.repo))
    }
}

/// How what there is to do is worked out, as a project has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    /// Those whose pull requests are not waiting on anybody, such as bots.
    pub skip_authors: Vec<String>,
    /// What the labels of pull requests that are waiting on their authors start with.
    pub waiting_prefix: Option<String>,
    /// A label of pull requests that somebody other than a maintainer has.
    pub owned_label: Option<String>,
    /// The checks which fail while they wait on somebody, such as to approve the CI, so a pull
    /// request of which only they failed is waiting.
    pub ci_waiting_checks: Vec<String>,
    /// The maintainers, one of whom is to be assigned each pull request.
    pub maintainers: Vec<String>,
    /// How long a review is due in, in hours, and on a Monday, as it is after the weekend.
    pub slo_hours: u32,
    pub slo_monday_hours: u32,
    /// How long after it is due a review is stalled.
    pub stalled_after_hours: u32,
}

impl Default for Rules {
    fn default() -> Rules {
        Rules {
            skip_authors: Vec::new(),
            waiting_prefix: None,
            owned_label: None,
            ci_waiting_checks: Vec::new(),
            maintainers: Vec::new(),
            slo_hours: 24,
            slo_monday_hours: 72,
            stalled_after_hours: 36,
        }
    }
}

/// What GitHub's API gives of each, as JSON: the open pull requests, the issues to triage, and
/// the runs waiting to be approved. Each is as
/// `gh api --paginate` gives it, a list, or an object with the list in it, or several of either.
/// And how the reviews of the pull requests are going, if that is given, as `reviews` reads it.
pub struct Given<'a> {
    pub pulls: &'a str,
    pub issues: &'a str,
    pub deploys: &'a str,
    pub reviews: Option<&'a str>,
}

impl Tasks {
    /// What there is to do, as of `now` (`YYYY-MM-DDTHH:MM:SSZ`).
    pub fn of(repo: &str, now: &str, given: &Given, rules: &Rules) -> Result<Tasks, String> {
        Tasks::warned(repo, now, given, rules, &mut Vec::new())
    }

    /// What there is to do, as of `now`, as `of` has it, and what of what was given was not all
    /// of it, `warned`, as GitHub often cannot give all of it; which is kept, as it is mostly
    /// right, rather than none of it being, as the lists would then not be kept up to date.
    pub fn warned(repo: &str, now: &str, given: &Given, rules: &Rules, warned: &mut Vec<String>) -> Result<Tasks, String> {
        if !is_repo(repo) {
            return Err(format!("\"{repo}\" is not a repository (owner/name)"));
        }
        let Some(at) = seconds_of(now) else { return Err(format!("\"{now}\" is not a time (YYYY-MM-DDTHH:MM:SSZ)")) };
        let maintained = |pull: &GitPull| pull.assignees.iter().any(|a| rules.maintainers.iter().any(|m| same_login(m, &a.login)));
        let labelled = |pull: &GitPull, label: &Option<String>, by: fn(&str, &str) -> bool| {
            label.as_deref().is_some_and(|label| pull.labels.iter().any(|l| by(&l.name, label)))
        };
        let slo = if day_of(now).is_some_and(is_monday) { rules.slo_monday_hours } else { rules.slo_hours };
        let stalled_after = (i64::from(slo) + i64::from(rules.stalled_after_hours)) * 3_600;
        let mut unassigned = Vec::new();
        let mut stalled = Vec::new();
        // Which of the lists are not of all there is, as what they are of was not all given, or
        // some of it could not be read, which is warned of.
        let mut partial: BTreeSet<&str> = BTreeSet::new();
        let short = |partial: &mut BTreeSet<&str>, warned: &Vec<String>, before: usize, keys: &[&'static str]| {
            if warned.len() > before {
                partial.extend(keys);
            }
        };
        const PULLS: &[&str] = &["unassigned", "stalled", "deploys"];
        let before = warned.len();
        // What is said, though not as making a list not all there is.
        let mut noted = Vec::new();
        let pulls = items::<GitPull>(given.pulls, "pulls", warned, &mut noted)?;
        let pulls = once_each(numbered(pulls, "pulls", |pull| pull.number, warned), |pull| pull.number);
        short(&mut partial, warned, before, PULLS);
        let before = warned.len();
        let reviewed = match given.reviews {
            Some(text) => reviews(text, &rules.ci_waiting_checks, warned)?,
            None => None,
        };
        short(&mut partial, warned, before, &["reviews"]);
        let before = warned.len();
        let mut unreviewed = 0;
        for pull in &pulls {
            let skipped = pull.draft
                || pull.state == "closed"
                || pull.user.as_ref().is_some_and(|user| rules.skip_authors.iter().any(|skip| same_login(skip, &user.login)))
                || labelled(pull, &rules.waiting_prefix, |name, prefix| name.starts_with(prefix));
            if skipped {
                continue;
            }
            let Some(updated) = seconds_of(&pull.updated_at) else {
                warned.push(format!("When #{} was updated is not known, so it is left out", pull.number));
                continue;
            };
            let waiting = Pull {
                number: pull.number,
                title: plain(&pull.title),
                author: login(pull.user.as_ref()),
                assignees: pull.assignees.iter().map(|a| login(Some(a))).filter(|a| !a.is_empty()).collect(),
                updated: pull.updated_at.clone(),
                ..Pull::default()
            };
            let waiting = match reviewed.as_ref() {
                // Of those whose reviews were fetched; of one which was not, as it was opened
                // since, nothing is said, rather than that it has none.
                Some(reviewed) => match reviewed.get(&pull.number).cloned() {
                    Some(Review { comments, decision, approved_by, changes_by, ci }) => {
                        Pull { comments: Some(comments), review: decision, approved_by, changes_by, ci, ..waiting }
                    }
                    None => {
                        unreviewed += 1;
                        waiting
                    }
                },
                None => waiting,
            };
            if at - updated > stalled_after {
                stalled.push(waiting.clone());
            }
            if !maintained(pull) && !labelled(pull, &rules.owned_label, |name, label| name == label) {
                unassigned.push(waiting);
            }
        }
        short(&mut partial, warned, before, &["unassigned", "stalled"]);
        // Of those of which no reviews were given, though some were, as they were fetched at
        // another time, nothing is said, which is warned of.
        if unreviewed > 0 {
            warned.push(format!("{unreviewed} of the pull requests are not in the reviews, so none of theirs are said"));
            partial.insert("reviews");
        }
        let before = warned.len();
        let issues = items::<GitIssue>(given.issues, "issues", warned, &mut noted)?;
        let issues = once_each(numbered(issues, "issues", |issue| issue.number, warned), |issue| issue.number);
        let mut triage = Vec::new();
        for issue in issues.into_iter().filter(|issue| issue.pull_request.is_none()) {
            if seconds_of(&issue.created_at).is_none() {
                warned.push(format!("When #{} was opened is not known, so it is left out", issue.number));
                continue;
            }
            triage.push(Issue { number: issue.number, title: plain(&issue.title), author: login(issue.user.as_ref()), created: issue.created_at });
        }
        short(&mut partial, warned, before, &["triage"]);
        let not_ready = |pull: &GitPull| pull.draft || labelled(pull, &rules.waiting_prefix, |name, prefix| name.starts_with(prefix));
        let before = warned.len();
        let runs = items::<GitRun>(given.deploys, "deploys", warned, &mut noted)?;
        let runs = once_each(numbered(runs, "deploys", |run| run.id, warned), |run| run.id);
        let deploys = deploys(&pulls, runs, not_ready, warned, &mut noted);
        short(&mut partial, warned, before, &["deploys"]);
        warned.extend(noted);
        let mut tasks = Tasks {
            generated: time_of(at),
            repo: repo.into(),
            unassigned,
            stalled,
            triage,
            deploys,
            partial: partial.into_iter().map(String::from).collect(),
        };
        // Those which have been waiting longest first.
        tasks.unassigned.sort_by(|a, b| (&a.updated, a.number).cmp(&(&b.updated, b.number)));
        tasks.stalled.sort_by(|a, b| (&a.updated, a.number).cmp(&(&b.updated, b.number)));
        tasks.triage.sort_by(|a, b| (&a.created, a.number).cmp(&(&b.created, b.number)));
        tasks.deploys.sort_by(|a, b| (&a.created, a.number).cmp(&(&b.created, b.number)));
        Ok(tasks)
    }
}

/// The open pull requests whose runs are waiting to be approved, a pull request each. The runs
/// of pull requests from forks do not say which they are of, so they are found by the commit, or
/// else by the branch of the fork. Runs of none which are open are of those which have moved on,
/// and are left out, as are those of pull requests which are not ready for it: drafts, which are
/// not approved until they are ready to be reviewed, and those which are waiting on something
/// else, as they are labelled.
/// What is left out as it may not be what it seems, as when it started is not known, or which
/// pull request it is of is not, is `warned` of; those of no open pull request are `noted`.
fn deploys(pulls: &[GitPull], runs: Vec<GitRun>, not_ready: impl Fn(&GitPull) -> bool, warned: &mut Vec<String>, noted: &mut Vec<String>) -> Vec<Deploy> {
    let mut deploys: Vec<Deploy> = Vec::new();
    for run in runs {
        if seconds_of(&run.created_at).is_none() {
            warned.push(format!("When run {} started is not known, so it is left out", run.id));
            continue;
        }
        // Of the open pull requests it is of, the one of its branch too, as more than one can
        // have the same commit; if which is not known, it is left, so it is not approved of the
        // code of another. A run of the branch, but not of its commit, is only of it if it is
        // newer than what is known of the pull request, as it was pushed to since; else it is of
        // older code, which is not what is to be approved.
        // Strictly newer, as both are only to the second, so a run as old as the push which
        // moved the pull request on may be of the commit before it; and not if either is not
        // a time.
        let newer = |pull: &GitPull| matches!((seconds_of(&run.created_at), seconds_of(&pull.updated_at)), (Some(run), Some(pull)) if run > pull);
        let of: Vec<&GitPull> = pulls
            .iter()
            .filter(|pull| pull.state != "closed" && (pull.head.is_commit(&run) || (pull.head.is_branch(&run) && newer(pull))))
            .collect();
        let pull = match of.as_slice() {
            [pull] => *pull,
            // Of none which is open, as it was closed, or moved on, or is not in what was given,
            // which is said, though not as making the list not all there is, as runs of those
            // which were closed wait for as long as they are not approved.
            // Unless it may be of one of which what it would merge is not known, or of the branch
            // of one of which when it was updated is not, so whether it is of its code is not.
            [] => {
                let unsure = |is: &dyn Fn(&GitPull) -> bool| -> Vec<String> {
                    pulls
                        .iter()
                        .filter(|pull| pull.state != "closed" && !not_ready(pull) && is(pull))
                        .map(|pull| format!("#{}", pull.number))
                        .collect()
                };
                let unmerged = unsure(&|pull| pull.head.sha.is_empty());
                let untimed = unsure(&|pull| pull.head.is_branch(&run) && seconds_of(&pull.updated_at).is_none());
                if !unmerged.is_empty() {
                    warned.push(format!("Whether run {} is of {} is not known, as what it would merge is not, so it is left out", run.id, unmerged.join(", ")));
                }
                if !untimed.is_empty() {
                    warned.push(format!("Whether run {} is of {} is not known, as when it was updated is not, so it is left out", run.id, untimed.join(", ")));
                }
                if unmerged.is_empty() && untimed.is_empty() {
                    noted.push(format!("Run {} is of no open pull request given, so it is left out", run.id));
                }
                continue;
            }
            many => match many.iter().filter(|pull| pull.head.is_branch(&run)).collect::<Vec<_>>().as_slice() {
                [pull] => **pull,
                _ => {
                    let numbers: Vec<String> = many.iter().map(|pull| format!("#{}", pull.number)).collect();
                    warned.push(format!("Run {} could be of any of {}, so it is left out", run.id, numbers.join(", ")));
                    continue;
                }
            },
        };
        if not_ready(pull) {
            continue;
        }
        match deploys.iter_mut().find(|deploy| deploy.number == pull.number) {
            Some(deploy) => {
                if run.id > deploy.run {
                    deploy.run = run.id;
                    deploy.sha = sha_of(&run.head_sha);
                }
                if seconds_of(&run.created_at) < seconds_of(&deploy.created) {
                    deploy.created = run.created_at;
                }
            }
            None => deploys.push(Deploy {
                number: pull.number,
                title: plain(&pull.title),
                author: login(pull.user.as_ref()),
                run: run.id,
                sha: sha_of(&run.head_sha),
                base: Some(pull.base.branch.clone()).filter(|base| is_branch(base)).unwrap_or_default(),
                created: run.created_at,
            }),
        }
    }
    deploys
}

/// Whether it is the name of a branch which can be put in a link as it is: of letters, digits,
/// `.`, `_`, `-` and `/`, not starting with `-` or `/`, and without `..`, as git would have it.
pub fn is_branch(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))
        && !name.starts_with(['-', '/'])
        && !name.ends_with(['/', '.'])
        && !name.contains("..")
        && !name.contains("//")
}

/// A commit's full sha, if it is one, or else nothing, as it is all that is kept of it.
fn sha_of(sha: &str) -> String {
    let full = sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit());
    if full { sha.to_ascii_lowercase() } else { String::new() }
}

/// Whether it could be a repository on GitHub, `owner/name`, which is all that is linked to.
pub fn is_repo(repo: &str) -> bool {
    let Some((owner, name)) = repo.split_once('/') else { return false };
    is_github_login(owner)
        && !name.is_empty()
        && name.len() <= 100
        && !matches!(name, "." | "..")
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Whether it could be someone on GitHub: letters, digits and hyphens, from a letter or digit,
/// or an app, as `name[bot]`.
pub(super) fn is_github_login(login: &str) -> bool {
    let name = login.strip_suffix("[bot]").unwrap_or(login);
    name.len() <= 39 && name.starts_with(|c: char| c.is_ascii_alphanumeric()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Someone's login, if it could be one, or else nobody.
fn login(user: Option<&User>) -> String {
    user.map(|user| user.login.as_str()).filter(|login| is_github_login(login)).unwrap_or_default().to_string()
}

/// A title made plain: without what controls how text is shown, its spaces of any kind each one
/// space, and only so long.
pub fn plain(title: &str) -> String {
    // Which are not seen, as Unicode has them (`Default_Ignorable_Code_Point`), as those which
    // change the direction of what is after them are.
    let hidden = |c: char| {
        matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{061C}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF0}'..='\u{FFF8}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E0FFF}'
        )
    };
    let words: Vec<String> = title
        .split(|c: char| c.is_whitespace() || c.is_control())
        .map(|word| word.chars().filter(|c| !hidden(*c)).collect::<String>())
        .filter(|word| !word.is_empty())
        .collect();
    let plain = words.join(" ");
    if plain.chars().count() <= LONGEST_TITLE {
        return plain;
    }
    let mut cut: String = plain.chars().take(LONGEST_TITLE - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    cut
}

/// What GitHub's API gives, of what is kept, and what decides whether it is.

#[derive(Default, Deserialize)]
#[serde(default)]
struct User {
    #[serde(deserialize_with = "text")]
    login: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Label {
    #[serde(deserialize_with = "text")]
    name: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct GitPull {
    #[serde(deserialize_with = "nullable")]
    number: u64,
    #[serde(deserialize_with = "text")]
    title: String,
    user: Option<User>,
    #[serde(deserialize_with = "nullable")]
    draft: bool,
    #[serde(deserialize_with = "text")]
    state: String,
    #[serde(deserialize_with = "list")]
    labels: Vec<Label>,
    #[serde(deserialize_with = "list")]
    assignees: Vec<User>,
    #[serde(deserialize_with = "text")]
    updated_at: String,
    #[serde(deserialize_with = "nullable")]
    head: GitHead,
    #[serde(deserialize_with = "nullable")]
    base: GitBase,
}

/// The branch a pull request would merge into.
#[derive(Default, Deserialize)]
#[serde(default)]
struct GitBase {
    #[serde(rename = "ref", deserialize_with = "text")]
    branch: String,
}

/// What a pull request would merge: a commit of a branch, of a repository, which is a fork's if
/// it is from one, and which may be gone.
#[derive(Default, Deserialize)]
#[serde(default)]
struct GitHead {
    #[serde(deserialize_with = "text")]
    sha: String,
    #[serde(rename = "ref", deserialize_with = "text")]
    branch: String,
    repo: Option<GitRepo>,
}

impl GitHead {
    /// Whether a run is of its commit.
    fn is_commit(&self, run: &GitRun) -> bool {
        !self.sha.is_empty() && self.sha == run.head_sha
    }

    /// Whether a run is of its branch, of its fork.
    fn is_branch(&self, run: &GitRun) -> bool {
        let repo = |repo: &Option<GitRepo>| repo.as_ref().map(|repo| repo.full_name.to_ascii_lowercase()).filter(|name| !name.is_empty());
        !self.branch.is_empty() && self.branch == run.head_branch && repo(&self.repo).is_some() && repo(&self.repo) == repo(&run.head_repository)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct GitRepo {
    #[serde(deserialize_with = "text")]
    full_name: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct GitIssue {
    #[serde(deserialize_with = "nullable")]
    number: u64,
    #[serde(deserialize_with = "text")]
    title: String,
    user: Option<User>,
    #[serde(deserialize_with = "text")]
    created_at: String,
    /// Which issues that are pull requests have.
    pull_request: Option<IgnoredAny>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct GitRun {
    #[serde(deserialize_with = "nullable")]
    id: u64,
    #[serde(deserialize_with = "text")]
    created_at: String,
    #[serde(deserialize_with = "text")]
    head_sha: String,
    #[serde(deserialize_with = "text")]
    head_branch: String,
    head_repository: Option<GitRepo>,
}

/// A text, or none if it is null.
fn text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

/// A list, or none if it is null, without any of it which is null.
fn list<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<Vec<T>, D::Error> {
    Ok(Option::<Vec<Option<T>>>::deserialize(deserializer)?.unwrap_or_default().into_iter().flatten().collect())
}

/// What it is, or as if it were not there if it is null.
fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(deserializer: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// Those which have a number, or id, as those which do not are not anything, which is `warned`
/// of.
fn numbered<T>(items: Vec<T>, what: &str, number: fn(&T) -> u64, warned: &mut Vec<String>) -> Vec<T> {
    let (numbered, not): (Vec<T>, Vec<T>) = items.into_iter().partition(|item| number(item) != 0);
    if !not.is_empty() {
        warned.push(format!("{} of the {what} had no number, so they are left out", not.len()));
    }
    numbered
}

/// Each of them once, the first of it, as a page may be fetched as more is added, so that what was
/// at the end of one is at the start of the next too.
fn once_each<T>(mut items: Vec<T>, key: fn(&T) -> u64) -> Vec<T> {
    let mut seen = std::collections::BTreeSet::new();
    items.retain(|item| seen.insert(key(item)));
    items
}

/// The items of what the API gives, which may be in pages one after another: each a list, or an
/// object with the list in it, as runs are in `workflow_runs`, and what is searched for in
/// `items`. There must be at least one, as there is none if it could not be fetched, which is
/// not that there is nothing. What a search says is not all it found, as it timed out, is
/// `warned` of, and what it did find is kept; what is given twice is `noted`, and kept once.
fn items<T: DeserializeOwned>(text: &str, what: &str, warned: &mut Vec<String>, noted: &mut Vec<String>) -> Result<Vec<T>, String> {
    if text.trim().is_empty() {
        return Err(format!("There are no {what}, not even an empty list"));
    }
    // Each given, once, by its number, or id, as a page may repeat what was at the end of the one
    // before; and those which have neither, each.
    let (mut found, mut given, mut unnamed, mut said, mut twice, mut pages) = (Vec::new(), BTreeSet::new(), 0u64, 0u64, 0u64, 0);
    for page in serde_json::Deserializer::from_str(text).into_iter::<serde_json::Value>() {
        // What is cut short, after what was given, as the fetch of it stopped, is left, and that
        // it was is warned of; but what is not JSON at all is not read.
        let page = match page {
            Ok(page) => page,
            Err(e) if pages > 0 => {
                warned.push(format!("The rest of the {what} could not be read, so some may be left out: {e}"));
                break;
            }
            Err(e) => return Err(format!("The {what} are not JSON: {e}")),
        };
        pages += 1;
        // How many there are, as is said of each page, which may change as they are fetched.
        if let Some(total) = page.get("total_count").and_then(|total| total.as_u64()) {
            said = said.max(total);
        }
        let list = match page {
            serde_json::Value::Array(list) => list,
            // What GitHub says in place of a page it could not give, as when it is asked too
            // often: what the other pages gave is kept, and that it is not all is warned of.
            serde_json::Value::Object(object)
                if object.get("message").is_some_and(|message| message.is_string()) && !object.contains_key("items") && !object.contains_key("workflow_runs") =>
            {
                let message = object.get("message").and_then(|message| message.as_str()).unwrap_or_default();
                warned.push(format!("Some of the {what} could not be fetched, as GitHub said: {message}"));
                continue;
            }
            serde_json::Value::Object(mut object) => match object.remove("workflow_runs").or_else(|| object.remove("items")) {
                Some(serde_json::Value::Array(list)) if object.get("incomplete_results").is_some_and(|i| i != &serde_json::Value::Bool(false)) => {
                    warned.push(format!("Not all of the {what} were found, so some may be left out"));
                    list
                }
                Some(serde_json::Value::Array(list)) => list,
                _ => return Err(format!("The {what} are not a list, nor have one")),
            },
            _ => return Err(format!("The {what} are not a list, nor have one")),
        };
        for item in &list {
            match item.get("number").or_else(|| item.get("id")).and_then(|key| key.as_u64()) {
                Some(key) => {
                    twice += u64::from(!given.insert(key));
                }
                None => unnamed += 1,
            }
        }
        // Each which can be read, and that some could not, as they are left out.
        for item in list {
            match serde_json::from_value(item) {
                Ok(item) => found.push(item),
                Err(e) => warned.push(format!("One of the {what} could not be read, so it is left out: {e}")),
            }
        }
    }
    // Fewer than there are said to be, as a page could not be had, or more were added as they
    // were fetched: what was given is kept, as it is mostly right.
    // Given twice, as one was added as they were paged through, which moved the rest on: as they
    // are newest first, that is all, so it is only `noted`. That one was taken away, which moves
    // the rest back, so one is not given at all, leaves nothing to know it by.
    if twice > 0 {
        noted.push(format!("{twice} of the {what} were given twice, as more were added as they were fetched, so each is kept once"));
    }
    let given = given.len() as u64 + unnamed;
    if given < said {
        warned.push(format!("Only {given} of the {said} {what} were given, so some may be left out"));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Monday.
    const NOW: &str = "2026-12-07T12:00:00Z";

    fn pull(number: u64, author: &str, updated: &str, labels: &[&str], assignees: &[&str]) -> String {
        let labels: Vec<String> = labels.iter().map(|l| format!(r#"{{"name": "{l}", "color": "fff"}}"#)).collect();
        let assignees: Vec<String> = assignees.iter().map(|a| format!(r#"{{"login": "{a}"}}"#)).collect();
        format!(
            r#"{{"number": {number}, "title": "PR {number}", "body": "Anything at all", "draft": false, "state": "open",
                 "user": {{"login": "{author}"}}, "updated_at": "{updated}", "html_url": "https://elsewhere.example",
                 "labels": [{}], "assignees": [{}]}}"#,
            labels.join(", "),
            assignees.join(", ")
        )
    }

    fn rules() -> Rules {
        Rules {
            skip_authors: vec!["dependabot[bot]".into()],
            waiting_prefix: Some("waiting".into()),
            owned_label: Some("contrib".into()),
            maintainers: vec!["Ann".into(), "bob".into()],
            ..Rules::default()
        }
    }

    fn given<'a>(pulls: &'a str, issues: &'a str, deploys: &'a str) -> Given<'a> {
        Given { pulls, issues, deploys, reviews: None }
    }

    fn numbers(pulls: &[Pull]) -> Vec<u64> {
        pulls.iter().map(|p| p.number).collect()
    }

    #[test]
    fn pull_requests_are_unassigned_or_stalled_as_the_rules_say() {
        let pulls = [
            // Nobody has it, and it is new.
            pull(1, "eve", "2026-12-07T10:00:00Z", &[], &[]),
            // A maintainer has it, whatever the case of their login, and it is overdue, but not
            // stalled, as it is Monday: 72 + 36 hours.
            pull(2, "eve", "2026-12-03T00:00:00Z", &[], &["ANN"]),
            // Somebody who is not a maintainer has it, and it is stalled.
            pull(3, "eve", "2026-12-01T00:00:00Z", &["area/http"], &["first-pass"]),
            // Somebody else is looking after it.
            pull(4, "eve", "2026-12-07T10:00:00Z", &["contrib"], &[]),
            // Waiting on its author.
            pull(5, "eve", "2026-11-01T00:00:00Z", &["waiting:any"], &[]),
            // Of a bot.
            pull(6, "dependabot[bot]", "2026-11-01T00:00:00Z", &[], &[]),
            // A maintainer has it, and it is stalled.
            pull(7, "eve", "2026-11-30T00:00:00Z", &[], &["bob", "not a login"]),
        ];
        let draft = r#"[{"number": 8, "draft": true, "updated_at": "2026-11-01T00:00:00Z"},
                        {"number": 9, "state": "closed", "updated_at": "2026-11-01T00:00:00Z"},
                        {"number": 10, "updated_at": "yesterday"}]"#;
        let text = format!("[{}]{draft}", pulls.join(","));
        let mut warned = Vec::new();
        let tasks = Tasks::warned("envoyproxy/envoy", NOW, &given(&text, "[]", "[]"), &rules(), &mut warned).unwrap();
        assert_eq!(numbers(&tasks.unassigned), vec![3, 1]);
        // One of which when it was updated is not known is left out, which is warned of, and so
        // the lists it would be in are not all there is.
        assert_eq!(warned, vec!["When #10 was updated is not known, so it is left out"]);
        assert_eq!(tasks.partial, vec!["stalled", "unassigned"]);
        assert_eq!(numbers(&tasks.stalled), vec![7, 3]);
        assert_eq!(tasks.stalled[0].assignees, vec!["bob"]);
        assert_eq!(
            tasks.unassigned[1],
            Pull { number: 1, title: "PR 1".into(), author: "eve".into(), updated: "2026-12-07T10:00:00Z".into(), ..Pull::default() }
        );
        // How their reviews are going, if that is given, by their numbers.
        let reviews = r#"{"data": {"repository": {"pullRequests": {"nodes": [
            {"number": 7, "reviewDecision": "CHANGES_REQUESTED", "comments": {"totalCount": 4}, "reviewThreads": {"totalCount": 1},
             "mergeable": "CONFLICTING", "latestOpinionatedReviews": {"nodes": [{"state": "CHANGES_REQUESTED", "author": {"login": "bob"}}]}}]}}}}"#;
        let reviewed = Tasks::of("envoyproxy/envoy", NOW, &Given { reviews: Some(reviews), ..given(&text, "[]", "[]") }, &rules()).unwrap();
        let seven = &reviewed.stalled[0];
        assert_eq!((seven.comments, seven.review, seven.changes_by.clone()), (Some(5), Some(Decision::ChangesRequested), vec!["bob".to_string()]));
        // Of one whose reviews were not fetched, as it was opened since, nothing is said.
        assert_eq!((reviewed.stalled[1].comments, reviewed.stalled[1].review), (None, None));
        let json = serde_json::to_string(&reviewed.stalled[0]).unwrap();
        assert!(json.contains(r#""review":"changes_requested""#), "{json}");
        assert!(json.contains(r#""ci":"conflicting""#), "{json}");
        let lists = reviewed.lists(NOW);
        assert!(lists[1].columns().ci && lists[1].items[0].ci.is_some());
        let unsaid = serde_json::to_string(&tasks.stalled[0]).unwrap();
        assert!(!unsaid.contains("comments") && !unsaid.contains("\"ci\""), "{unsaid}");
        // Nor of any, if none were given, as they need not be.
        let none = Given { reviews: Some(""), ..given(&text, "[]", "[]") };
        let none = Tasks::of("envoyproxy/envoy", NOW, &none, &rules()).unwrap();
        assert_eq!(none.partial, vec!["reviews", "stalled", "unassigned"]);
        assert_eq!(Tasks { partial: tasks.partial.clone(), ..none }, tasks);
        // On another day than Monday, it is due in 24 hours, and stalled 36 after.
        let tuesday = tasks_of(&text, "2026-12-08T12:00:00Z");
        assert_eq!(numbers(&tuesday.stalled), vec![7, 3, 2]);
        // Without the rules of a project, only drafts are not waiting.
        let plain = Tasks::of("envoyproxy/envoy", NOW, &given(&text, "[]", "[]"), &Rules::default()).unwrap();
        assert_eq!(numbers(&plain.unassigned), vec![5, 6, 7, 3, 2, 1, 4]);
    }

    fn tasks_of(pulls: &str, now: &str) -> Tasks {
        Tasks::of("envoyproxy/envoy", now, &given(pulls, "[]", "[]"), &rules()).unwrap()
    }

    /// Of each of what is given, as GitHub may give any of it as it should not be, the lists are
    /// still written, with all that was given as it should be in them, those of what was not all
    /// given are said to be partial, and why is warned of.
    #[test]
    fn whatever_github_gives_the_lists_are_written() {
        const PULLS: &[&str] = &["deploys", "stalled", "unassigned"];
        const LONG_AGO: &str = "2026-12-01T00:00:00Z";
        let pull = |n: u64, updated: &str| {
            format!(r#"{{"number": {n}, "title": "PR {n}", "user": {{"login": "ann"}}, "updated_at": {updated},
                        "head": {{"sha": "s{n}", "ref": "b{n}", "repo": {{"full_name": "ann/envoy"}}}}}}"#)
        };
        let issue = |n: u64, created: &str| format!(r#"{{"number": {n}, "title": "Issue {n}", "user": {{"login": "eve"}}, "created_at": {created}}}"#);
        let run = |id: u64, sha: &str, created: &str| {
            format!(r#"{{"id": {id}, "created_at": {created}, "head_sha": "{sha}", "head_branch": "x", "head_repository": {{"full_name": "eve/envoy"}}}}"#)
        };
        let node = |n: u64, comments: &str| {
            format!(r#"{{"number": {n}, "reviewDecision": "APPROVED", "comments": {{"totalCount": {comments}}}, "reviewThreads": {{"totalCount": 1}},
                        "latestOpinionatedReviews": {{"pageInfo": {{"hasNextPage": false}}, "nodes": [{{"state": "APPROVED", "author": {{"login": "bob"}}}}]}}}}"#)
        };
        let rest = |key: &str, items: &[String], total: u64, incomplete: bool| {
            format!(r#"{{"total_count": {total}, "incomplete_results": {incomplete}, "{key}": [{}]}}"#, items.join(", "))
        };
        let graph = |nodes: &[String], more: bool| {
            format!(r#"{{"data": {{"repository": {{"pullRequests": {{"pageInfo": {{"hasNextPage": {more}}}, "nodes": [{}]}}}}}}}}"#, nodes.join(", "))
        };
        let at = |time: &str| format!("\"{time}\"");
        let (p1, p2) = (pull(1, &at(LONG_AGO)), pull(2, &at(LONG_AGO)));
        let i5 = issue(5, &at("2026-12-06T00:00:00Z"));
        let (r9, r10) = (run(9, "s1", &at("2026-12-06T00:00:00Z")), run(10, "s2", &at("2026-12-06T01:00:00Z")));
        let (n1, n2) = (node(1, "3"), node(2, "0"));
        let pulls = rest("items", &[p1.clone(), p2.clone()], 2, false);
        let issues = rest("items", std::slice::from_ref(&i5), 1, false);
        let deploys = rest("workflow_runs", &[r9.clone(), r10.clone()], 2, false);
        let reviews = graph(&[n1.clone(), n2.clone()], false);
        let limited = r#" {"message": "API rate limit exceeded"}"#;
        let headless = r#"{"number": 2, "title": "PR 2", "user": {"login": "ann"}, "updated_at": "2026-12-01T00:00:00Z", "head": null}"#;
        let shaless = pull(2, &at(LONG_AGO)).replace(r#""sha": "s2""#, r#""sha": """#);
        // Each of the lists, of what is in it, by its number.
        let lists = |tasks: &Tasks| {
            let value = serde_json::to_value(tasks).unwrap();
            ["unassigned", "stalled", "triage", "deploys"].map(|list| {
                let items = value.get(list).and_then(|l| l.as_array()).cloned().unwrap_or_else(|| panic!("{list} is not written"));
                (list, items.into_iter().map(|item| (item["number"].as_u64().unwrap(), item)).collect::<Vec<_>>())
            })
        };
        let run_with = |pulls: &str, issues: &str, deploys: &str, reviews: &str| {
            let mut warned = Vec::new();
            let given = Given { pulls, issues, deploys, reviews: Some(reviews) };
            Tasks::warned("envoyproxy/envoy", NOW, &given, &rules(), &mut warned).map(|tasks| (tasks, warned))
        };
        // As it should be, of which nothing is said.
        let (whole, warned) = run_with(&pulls, &issues, &deploys, &reviews).unwrap();
        assert_eq!((warned, whole.partial.clone()), (vec![], vec![]));
        let whole = lists(&whole);
        let numbers = |list: &[(u64, serde_json::Value)]| list.iter().map(|(n, _)| *n).collect::<Vec<_>>();
        assert_eq!(whole.clone().map(|(list, items)| (list, numbers(&items))), [
            ("unassigned", vec![1, 2]),
            ("stalled", vec![1, 2]),
            ("triage", vec![5]),
            ("deploys", vec![1, 2])
        ]);
        assert_eq!(whole[0].1[0].1["comments"], 4);
        assert_eq!(whole[0].1[0].1["approved_by"], serde_json::json!(["bob"]));
        // Of each, how it may be given as it should not be, or why it cannot be, which lists are
        // then partial, and of what was given as it should be, what is not, as it was not.
        type Case<'a> = (&'a str, &'a str, Result<String, &'a str>, &'a [&'a str], &'a [u64]);
        let na = |why: &'static str| Err::<String, _>(why);
        let both = |p2: &str| rest("items", &[p1.clone(), p2.into()], 2, false);
        let runs = |extra: &str| rest("workflow_runs", &[r9.clone(), r10.clone(), extra.into()], 3, false);
        // Given twice is said, though it is not partial: as they are newest first, it is of one
        // which was added as they were fetched, moving the rest on. That one was taken away, which
        // moves them back, so that one is not given at all, cannot be known.
        let cases: Vec<Case> = vec![
            ("pulls", "error envelope", Ok(format!("{pulls}{limited}")), PULLS, &[]),
            ("pulls", "fewer than said", Ok(rest("items", &[p1.clone(), p2.clone()], 3, false)), PULLS, &[]),
            ("pulls", "cut short", Ok(format!(r#"{pulls} {{"items": [{{"number": 3,"#)), PULLS, &[]),
            ("pulls", "more left", Ok(rest("items", &[p1.clone(), p2.clone()], 2, true)), PULLS, &[]),
            ("pulls", "missing", na("the others are of the pulls, which are of nothing else"), &[], &[]),
            ("pulls", "twice", Ok(format!("{pulls} {}", rest("items", std::slice::from_ref(&p2), 2, false))), &[], &[]),
            ("pulls", "null field", Ok(both(&pull(2, "null"))), &["stalled", "unassigned"], &[2]),
            ("pulls", "null head", Ok(both(headless)), &["deploys"], &[2]),
            ("pulls", "empty sha", Ok(both(&shaless)), &["deploys"], &[2]),
            ("pulls", "null item", Ok(rest("items", &[p1.clone(), p2.clone(), "null".into()], 2, false)), PULLS, &[]),
            ("pulls", "bad time", Ok(both(&pull(2, &at("soon")))), &["stalled", "unassigned"], &[2]),
            ("issues", "error envelope", Ok(format!("{issues}{limited}")), &["triage"], &[]),
            ("issues", "fewer than said", Ok(rest("items", std::slice::from_ref(&i5), 2, false)), &["triage"], &[]),
            ("issues", "cut short", Ok(format!(r#"{issues} {{"items": [{{"number": 6,"#)), &["triage"], &[]),
            ("issues", "more left", Ok(rest("items", std::slice::from_ref(&i5), 1, true)), &["triage"], &[]),
            ("issues", "missing", na("the issues are of nothing else"), &[], &[]),
            ("issues", "twice", Ok(format!("{issues} {issues}")), &[], &[]),
            ("issues", "null field", Ok(rest("items", &[i5.clone(), issue(6, "null")], 2, false)), &["triage"], &[]),
            ("issues", "null item", Ok(rest("items", &[i5.clone(), "null".into()], 1, false)), &["triage"], &[]),
            ("issues", "bad time", Ok(rest("items", &[i5.clone(), issue(6, &at("soon"))], 2, false)), &["triage"], &[]),
            ("deploys", "error envelope", Ok(format!("{deploys}{limited}")), &["deploys"], &[]),
            ("deploys", "fewer than said", Ok(rest("workflow_runs", &[r9.clone(), r10.clone()], 3, false)), &["deploys"], &[]),
            ("deploys", "cut short", Ok(format!(r#"{deploys} {{"workflow_runs": [{{"id": 11,"#)), &["deploys"], &[]),
            ("deploys", "more left", Ok(rest("workflow_runs", &[r9.clone(), r10.clone()], 2, true)), &["deploys"], &[]),
            // Said, though not as partial, as the runs of those which were closed wait for as
            // long as they are not approved.
            ("deploys", "missing", Ok(runs(&run(11, "s3", &at("2026-12-06T00:00:00Z")))), &[], &[]),
            ("deploys", "twice", Ok(format!("{deploys} {deploys}")), &[], &[]),
            ("deploys", "null field", Ok(runs(&run(11, "s3", "null"))), &["deploys"], &[]),
            ("deploys", "null item", Ok(rest("workflow_runs", &[r9.clone(), r10.clone(), "null".into()], 2, false)), &["deploys"], &[]),
            ("deploys", "bad time", Ok(runs(&run(11, "s3", &at("soon")))), &["deploys"], &[]),
            ("reviews", "error envelope", Ok(format!("{reviews}{limited}")), &["reviews"], &[]),
            ("reviews", "fewer than said", na("GraphQL says how many there are by whether there are more"), &[], &[]),
            ("reviews", "cut short", Ok(format!(r#"{reviews} {{"data": {{"#)), &["reviews"], &[]),
            ("reviews", "more left", Ok(graph(&[n1.clone(), n2.clone()], true)), &["reviews"], &[]),
            ("reviews", "missing", Ok(graph(std::slice::from_ref(&n1), false)), &["reviews"], &[2]),
            // Unlike the others, as they are paged by where the last page ended, not by how many
            // came before it, so that one is given twice is not that more were added.
            ("reviews", "twice", Ok(format!("{reviews} {}", graph(std::slice::from_ref(&n2), false))), &["reviews"], &[]),
            ("reviews", "null field", Ok(graph(&[n1.clone(), node(2, "null")], false)), &["reviews"], &[2]),
            ("reviews", "null item", Ok(graph(&[n1.clone(), n2.clone(), "null".into()], false)), &["reviews"], &[]),
            ("reviews", "bad time", na("the reviews have no times"), &[], &[]),
        ];
        for (input, mode, text, partial, lost) in cases {
            let Ok(text) = text else { continue };
            let (tasks, warned) = match input {
                "pulls" => run_with(&text, &issues, &deploys, &reviews),
                "issues" => run_with(&pulls, &text, &deploys, &reviews),
                "deploys" => run_with(&pulls, &issues, &text, &reviews),
                _ => run_with(&pulls, &issues, &deploys, &text),
            }
            .unwrap_or_else(|e| panic!("{input}, {mode}: {e}"));
            assert!(!warned.is_empty(), "{input}, {mode}: nothing is warned of");
            assert_eq!(tasks.partial, partial, "{input}, {mode}: {warned:?}");
            for ((list, items), (_, had)) in lists(&tasks).into_iter().zip(whole.clone()) {
                // Each is of what it would be, if it is not partial.
                if !partial.contains(&list) {
                    assert_eq!(numbers(&items), numbers(&had), "{input}, {mode}: {list}: {warned:?}");
                }
                // And has all that was given as it should be, as it would be, though it is.
                for (number, item) in had.iter().filter(|(number, _)| !lost.contains(number)) {
                    assert!(items.iter().any(|(_, it)| it == item), "{input}, {mode}: {list} has not #{number} as it would be: {items:?}");
                }
            }
        }
        // And a run of the branch of one of which when it was updated is not known, is not known
        // to be of it, so is not said, which makes the deploys partial.
        let unsure = rest("items", &[p1.clone(), pull(2, "null")], 2, false);
        let branch = r#"{"id": 11, "created_at": "2026-12-06T00:00:00Z", "head_sha": "new", "head_branch": "b2", "head_repository": {"full_name": "ann/envoy"}}"#;
        let (tasks, warned) = run_with(&unsure, &issues, &rest("workflow_runs", &[r9.clone(), branch.into()], 2, false), &reviews).unwrap();
        assert_eq!(tasks.partial, PULLS);
        assert!(warned.contains(&"Whether run 11 is of #2 is not known, as when it was updated is not, so it is left out".to_string()), "{warned:?}");
    }

    #[test]
    fn issues_and_runs() {
        let issues = r#"[{"number": 3, "title": "Crash", "user": {"login": "eve"}, "created_at": "2026-12-06T00:00:00Z", "body": "x"},
                         {"number": 3, "title": "Crash, again", "created_at": "2026-12-06T00:00:00Z"},
                         {"number": 2, "title": "Old", "user": null, "created_at": "2026-11-06T00:00:00Z"},
                         {"number": 4, "title": "A PR", "created_at": "2026-11-06T00:00:00Z", "pull_request": {"url": "x"}}]"#;
        let pulls = r#"[{"number": 7, "title": "Add a filter", "user": {"login": "eve"}, "updated_at": "2026-12-07T09:00:00Z",
                         "head": {"sha": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "ref": "filter", "repo": {"full_name": "eve/envoy"}}, "base": {"ref": "main"}},
                        {"number": 8, "title": "Fix", "user": {"login": "dan"}, "updated_at": "2026-12-07T09:00:00Z",
                         "head": {"sha": "bbb", "ref": "main", "repo": {"full_name": "Dan/envoy"}}, "base": {"ref": "release/v1.30"}},
                        {"number": 9, "title": "Gone", "user": {"login": "gus"}, "updated_at": "2026-12-07T09:00:00Z",
                         "head": {"sha": "ccc", "ref": "main", "repo": null}},
                        {"number": 12, "title": "Waits", "user": {"login": "hal"}, "updated_at": "2026-12-07T09:00:00Z",
                         "labels": [{"name": "waiting:any"}], "head": {"sha": "fff", "ref": "waits", "repo": {"full_name": "hal/envoy"}}},
                        {"number": 10, "title": "One", "user": {"login": "fay"}, "updated_at": "2026-12-07T09:00:00Z",
                         "head": {"sha": "ddd", "ref": "one", "repo": {"full_name": "fay/envoy"}}},
                        {"number": 11, "title": "Other", "user": {"login": "gil"}, "updated_at": "2026-12-07T09:00:00Z",
                         "head": {"sha": "ddd", "ref": "other", "repo": {"full_name": "gil/envoy"}}, "base": {"ref": "../main"}},
                        {"number": 13, "title": "Pushed", "user": {"login": "ivy"}, "updated_at": "2026-12-07T09:00:00Z",
                         "head": {"sha": "ggg", "ref": "pushed", "repo": {"full_name": "ivy/envoy"}}},
                        {"number": 14, "title": "Whenever", "user": {"login": "jo"}, "updated_at": "soon",
                         "head": {"sha": "iii", "ref": "whenever", "repo": {"full_name": "jo/envoy"}}},
                        {"number": 15, "title": "Not yet", "user": {"login": "kim"}, "updated_at": "2026-12-07T09:00:00Z", "draft": true,
                         "head": {"sha": "kkk", "ref": "not-yet", "repo": {"full_name": "kim/envoy"}}}]
                       [{"number": 11, "title": "Other, again in the next page", "updated_at": "2026-12-07T09:00:00Z",
                         "head": {"sha": "ddd", "ref": "other", "repo": {"full_name": "gil/envoy"}}}]"#;
        let run = |id: u64, sha: &str, branch: &str, repo: &str, created: &str| {
            format!(r#"{{"id": {id}, "name": "Request", "display_title": "x", "created_at": "{created}", "head_sha": "{sha}",
                         "head_branch": "{branch}", "head_repository": {{"full_name": "{repo}"}}, "pull_requests": []}}"#)
        };
        let deploys = format!(
            r#"{{"total_count": 5, "workflow_runs": [{}]}}"#,
            [
                // Of #7, by its commit, twice, of which the first is how long it has waited.
                run(12, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "filter", "eve/envoy", "2026-12-07T09:00:00Z"),
                run(13, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "filter", "eve/envoy", "2026-12-07T08:00:00Z"),
                // Of #8, by the branch of its fork, as it has been pushed to since it was fetched,
                // but not of an older commit of it, before it was last updated.
                run(11, "ABCDEF0000000000000000000000000000000000", "main", "dan/envoy", "2026-12-07T10:00:00Z"),
                run(18, "old", "main", "dan/envoy", "2026-12-06T09:00:00Z"),
                // Of a pull request which is not open, or of a branch whose fork is gone.
                run(14, "zzz", "elsewhere", "eve/envoy", "2026-12-06T09:00:00Z"),
                run(15, "old", "main", "", "2026-12-06T09:00:00Z"),
                // Of a commit more than one has, of the one whose branch it is of, or else of
                // neither, as which is not known.
                run(16, "ddd", "other", "gil/envoy", "2026-12-07T10:00:00Z"),
                run(17, "ddd", "else", "hal/envoy", "2026-12-07T10:00:00Z"),
                // Of one which is waiting on something else, as it is labelled.
                run(19, "fff", "waits", "hal/envoy", "2026-12-07T10:00:00Z"),
                // Of a draft, which is not approved until it is ready to be reviewed.
                run(22, "kkk", "not-yet", "kim/envoy", "2026-12-07T10:00:00Z"),
                // Of the branch, but not the commit, of one updated as late as the run, or of one
                // not known to be updated when, which may be of the commit before.
                run(20, "hhh", "pushed", "ivy/envoy", "2026-12-07T09:00:00Z"),
                run(21, "jjj", "whenever", "jo/envoy", "2026-12-07T10:00:00Z"),
            ]
            .join(",")
        );
        let mut warned = Vec::new();
        let tasks = Tasks::warned("envoyproxy/envoy", NOW, &given(pulls, issues, &deploys), &rules(), &mut warned).unwrap();
        assert_eq!(tasks.triage.iter().map(|i| (i.number, i.author.as_str())).collect::<Vec<_>>(), vec![(2, ""), (3, "eve")]);
        // That which of two a run is of is not known, so it is left out, is warned of, and so are
        // those of which when they were updated is not; and those given twice, as more were
        // added as they were paged through, and runs of none which are open, are said, though
        // they do not make the list not all there is.
        assert_eq!(
            warned,
            vec![
                "When #14 was updated is not known, so it is left out",
                "Run 17 could be of any of #10, #11, so it is left out",
                "Whether run 21 is of #14 is not known, as when it was updated is not, so it is left out",
                "1 of the pulls were given twice, as more were added as they were fetched, so each is kept once",
                "1 of the issues were given twice, as more were added as they were fetched, so each is kept once",
                "Run 18 is of no open pull request given, so it is left out",
                "Run 14 is of no open pull request given, so it is left out",
                "Run 15 is of no open pull request given, so it is left out",
                "Run 20 is of no open pull request given, so it is left out",
            ]
        );
        assert_eq!(tasks.partial, vec!["deploys", "stalled", "unassigned"]);
        assert_eq!(
            tasks.deploys,
            vec![
                Deploy { number: 7, title: "Add a filter".into(), author: "eve".into(), run: 13, sha: "a".repeat(40), base: "main".into(), created: "2026-12-07T08:00:00Z".into() },
                Deploy { number: 8, title: "Fix".into(), author: "dan".into(), run: 11, sha: format!("abcdef{}", "0".repeat(34)), base: "release/v1.30".into(), created: "2026-12-07T10:00:00Z".into() },
                // Of a commit which is not a full sha, which is not kept.
                Deploy { number: 11, title: "Other".into(), author: "gil".into(), run: 16, sha: String::new(), base: String::new(), created: "2026-12-07T10:00:00Z".into() },
            ]
        );
        // Only a branch which can be linked to as it is, against which its changes are shown.
        assert!(is_branch("main") && is_branch("release/v1.30"));
        assert!(["", "../main", "a b", "-x", "/x", "x/", "a..b", "a//b", "x."].iter().all(|name| !is_branch(name)));
        assert_eq!(tasks.generated, NOW);
        assert_eq!(tasks.href("pull/1").as_deref(), Some("https://github.com/envoyproxy/envoy/pull/1"));
    }

    #[test]
    fn only_what_is_shown_is_kept_and_made_plain() {
        let pulls = r#"[{"number": 1, "title": "  A\n\ttitle\u202e with\u0000 <b>tags</b>\u061c\u180e  ", "user": {"login": "x\"><script>"},
                         "updated_at": "2026-12-07T10:00:00Z", "body": "<script>alert(1)</script>"}]"#;
        let tasks = Tasks::of("envoyproxy/envoy", NOW, &given(pulls, "[]", "[]"), &rules()).unwrap();
        let json = serde_json::to_string(&tasks).unwrap();
        assert!(!json.contains("script") && !json.contains("body"), "{json}");
        assert_eq!(tasks.unassigned[0].title, "A title with <b>tags</b>");
        assert_eq!(tasks.unassigned[0].author, "");
        let long = plain(&"word ".repeat(100));
        assert_eq!(long.chars().count(), LONGEST_TITLE);
        assert!(long.ends_with("word…"));
        assert_eq!(plain(&"é".repeat(LONGEST_TITLE)), "é".repeat(LONGEST_TITLE));
        // What is not seen is taken out before it is cut, so that it cannot hide the rest.
        assert_eq!(plain(&format!("{}Seen\u{206a}\u{fe0f}\u{e0041}", "\u{034f}".repeat(LONGEST_TITLE))), "Seen");
    }

    #[test]
    fn what_is_not_as_it_should_be_is_said() {
        let none = given("[]", "[]", "[]");
        assert_eq!(Tasks::of("envoy", NOW, &none, &rules()).unwrap_err(), "\"envoy\" is not a repository (owner/name)");
        assert_eq!(Tasks::of("envoyproxy/envoy", "now", &none, &rules()).unwrap_err(), "\"now\" is not a time (YYYY-MM-DDTHH:MM:SSZ)");
        let not = given("{\"a\": 1}", "[]", "[]");
        assert_eq!(Tasks::of("envoyproxy/envoy", NOW, &not, &rules()).unwrap_err(), "The pulls are not a list, nor have one");
        let empty = given("[]", "[]", " \n");
        assert_eq!(Tasks::of("envoyproxy/envoy", NOW, &empty, &rules()).unwrap_err(), "There are no deploys, not even an empty list");
        let broken = given("[]", "[", "[]");
        assert!(Tasks::of("envoyproxy/envoy", NOW, &broken, &rules()).unwrap_err().starts_with("The issues are not JSON"));
        // What a search found, if it says it is not all, is kept, and that is warned of.
        let issue = r#"{"number": 7, "title": "Crash", "created_at": "2026-12-06T00:00:00Z"}"#;
        let warned_of = |issues: &str| {
            let mut warned = Vec::new();
            let tasks = Tasks::warned("envoyproxy/envoy", NOW, &given("[]", issues, "[]"), &rules(), &mut warned).unwrap();
            (tasks.triage.iter().map(|i| i.number).collect::<Vec<_>>(), warned)
        };
        let some = vec!["Not all of the issues were found, so some may be left out".to_string()];
        assert_eq!(warned_of(&format!(r#"{{"total_count": 1, "incomplete_results": true, "items": [{issue}]}}"#)), (vec![7], some.clone()));
        assert_eq!(warned_of(r#"{"incomplete_results": "no", "items": []}"#), (vec![], some));
        assert_eq!(warned_of(&format!(r#"{{"total_count": 1, "incomplete_results": false, "items": [{issue}]}}"#)), (vec![7], vec![]));
        // Which of the lists are not of all there is, as what they are of was not all given, is
        // kept with them, and said of them, so that none of them is shown as clear.
        let partly = |pulls: &str, issues: &str, deploys: &str| {
            let tasks = Tasks::of("envoyproxy/envoy", NOW, &given(pulls, issues, deploys), &rules()).unwrap();
            let written: Tasks = serde_json::from_str(&serde_json::to_string(&tasks).unwrap()).unwrap();
            assert_eq!(written, tasks);
            tasks
        };
        let short = r#"{"total_count": 1, "incomplete_results": true, "items": []}"#;
        let tasks = partly("[]", short, "[]");
        assert_eq!((tasks.partial.clone(), tasks.partly().is_some()), (vec!["triage".to_string()], true));
        let lists = tasks.lists(NOW);
        let triage = lists.iter().find(|list| list.key == "triage").unwrap();
        assert_eq!((triage.status, triage.why, triage.empty()), (crate::model::Status::Overdue, crate::model::PARTIAL, crate::model::PARTIAL));
        assert!(lists.iter().filter(|list| list.key != "triage").all(|list| list.status == crate::model::Status::Clear));
        let mut keys = partly(r#"{"total_count": 9, "items": []}"#, "[]", short).partial;
        keys.sort();
        assert_eq!(keys, vec!["deploys", "stalled", "unassigned"]);
        // Each counted once, though a page repeats it, as the next may begin with the last.
        let pull = r#"{"number": 3, "title": "x", "draft": true, "updated_at": "2026-12-01T00:00:00Z"}"#;
        let twice = format!(r#"{{"total_count": 2, "items": [{pull}]}} {{"total_count": 2, "items": [{pull}]}}"#);
        let mut keys = partly(&twice, "[]", "[]").partial;
        keys.sort();
        assert_eq!(keys, vec!["deploys", "stalled", "unassigned"]);
        let mut warned = Vec::new();
        Tasks::warned("envoyproxy/envoy", NOW, &given(&twice, "[]", "[]"), &rules(), &mut warned).unwrap();
        assert_eq!(
            warned,
            vec![
                "Only 1 of the 2 pulls were given, so some may be left out",
                "1 of the pulls were given twice, as more were added as they were fetched, so each is kept once"
            ]
        );
        // What GitHub says in place of a page, beside those it gave, which are kept.
        let limited = r#"{"message": "API rate limit exceeded", "documentation_url": "https://docs.github.com/rest"}"#;
        let issues = format!(r#"[{issue}] {limited}"#);
        let mut warned = Vec::new();
        let tasks = Tasks::warned("envoyproxy/envoy", NOW, &given("[]", &issues, "[]"), &rules(), &mut warned).unwrap();
        assert_eq!((tasks.triage.len(), tasks.partial.clone()), (1, vec!["triage".to_string()]));
        assert_eq!(warned, vec!["Some of the issues could not be fetched, as GitHub said: API rate limit exceeded"]);
        // As is one which is only that, of which none are kept, so none is clear.
        let tasks = partly("[]", "[]", limited);
        assert_eq!(tasks.partial, vec!["deploys".to_string()]);
        // But not what is not JSON, nor an object which is neither.
        assert!(Tasks::of("envoyproxy/envoy", NOW, &given("[]", "{", "[]"), &rules()).unwrap_err().starts_with("The issues are not JSON"));
        // Though what is cut short after a page is, as the rest was not given.
        let mut warned = Vec::new();
        let tasks = Tasks::warned("envoyproxy/envoy", NOW, &given("[]", "[] {", "[]"), &rules(), &mut warned).unwrap();
        assert_eq!(tasks.partial, vec!["triage"]);
        assert!(warned[0].starts_with("The rest of the issues could not be read"), "{warned:?}");
        let odd = given("[]", r#"{"message": 1}"#, "[]");
        assert_eq!(Tasks::of("envoyproxy/envoy", NOW, &odd, &rules()).unwrap_err(), "The issues are not a list, nor have one");
        let tasks = partly("[]", "[]", "[]");
        assert_eq!((tasks.partial.len(), tasks.partly()), (0, None));
        assert!(!serde_json::to_string(&tasks).unwrap().contains("partial"));
        // As are fewer than there are said to be, of all the pages, as one may not have been had.
        let short = vec!["Only 1 of the 3 issues were given, so some may be left out".to_string()];
        let pages = format!(r#"{{"total_count": 2, "items": [{issue}]}} {{"total_count": 3, "items": []}}"#);
        assert_eq!(warned_of(&pages), (vec![7], short));
        let none = vec!["Only 0 of the 1 issues were given, so some may be left out".to_string()];
        assert_eq!(warned_of(r#"{"total_count": 1, "incomplete_results": false, "items": []}"#), (vec![], none));
        // As are the reviews, as far as they could be given, and else none.
        let pulls = r#"[{"number": 1, "title": "x", "user": {"login": "ann"}, "updated_at": "2026-12-01T00:00:00Z"}]"#;
        for (reviews, warnings) in [(" ", 1), (r#"{"errors": [{"message": "x"}], "data": {"repository": {"pullRequests": {"nodes": [{"number": 1}]}}}}"#, 3)] {
            let given = Given { reviews: Some(reviews), ..given(pulls, "[]", "[]") };
            let mut warned = Vec::new();
            let tasks = Tasks::warned("envoyproxy/envoy", NOW, &given, &rules(), &mut warned).unwrap();
            assert_eq!((tasks.unassigned[0].number, tasks.unassigned[0].comments, warned.len()), (1, None, warnings));
        }
        // Nor of one not in them, as they were fetched at another time, which is warned of.
        let others = r#"{"data": {"repository": {"pullRequests": {"nodes": [{"number": 2, "reviewDecision": null, "comments": {"totalCount": 0},
            "reviewThreads": {"totalCount": 0}, "latestOpinionatedReviews": {"nodes": []}}]}}}}"#;
        let mut warned = Vec::new();
        let tasks = Tasks::warned("envoyproxy/envoy", NOW, &Given { reviews: Some(others), ..given(pulls, "[]", "[]") }, &rules(), &mut warned).unwrap();
        assert_eq!((tasks.unassigned[0].comments, tasks.partial.clone()), (None, vec!["reviews".to_string()]));
        assert_eq!(warned, vec!["1 of the pull requests are not in the reviews, so none of theirs are said"]);
        // And if none could be, the lists are as they are without them.
        let failed = Given { reviews: Some(r#"{"errors": [{"message": "x"}]}"#), ..given(pulls, "[]", "[]") };
        let mut warned = Vec::new();
        let tasks = Tasks::warned("envoyproxy/envoy", NOW, &failed, &rules(), &mut warned).unwrap();
        assert_eq!(Tasks { partial: vec![], ..tasks.clone() }, Tasks::of("envoyproxy/envoy", NOW, &given(pulls, "[]", "[]"), &rules()).unwrap());
        // Which is said, though the lists are as they are.
        assert_eq!((tasks.partial.clone(), tasks.partly()), (vec!["reviews".to_string()], None));
        assert_eq!(tasks.reviews_said(), Some("Some reviews couldn't be read, so their comments and status may be missing."));
        assert_eq!(warned.last().map(String::as_str), Some("None of the reviews could be fetched, so none are said"));
        // Nor is anything which is not JSON, nor any of them if there are none.
        let empty = given(" ", "[]", "[]");
        assert_eq!(Tasks::of("envoyproxy/envoy", NOW, &empty, &rules()).unwrap_err(), "There are no pulls, not even an empty list");
        // But one which cannot be read is left out, and the rest kept, and that it was is warned
        // of, and the lists it would be in are not all there is.
        let mut warned = Vec::new();
        let wrong = given("[]", "[]", "[{\"id\": \"one\"}]");
        let tasks = Tasks::warned("envoyproxy/envoy", NOW, &wrong, &rules(), &mut warned).unwrap();
        assert_eq!(tasks.partial, vec!["deploys"]);
        assert!(warned[0].starts_with("One of the deploys could not be read, so it is left out"), "{warned:?}");
        // Nor are nulls where GitHub has them, of what can be without them, nor in lists; and an
        // item which is null, or has no number, is left out.
        let nulls = r#"[null, {"number": null, "updated_at": "2026-12-01T00:00:00Z"},
            {"number": 1, "title": null, "draft": null, "state": null, "user": null, "labels": null, "assignees": [null, {"login": "eve"}],
             "head": null, "base": null, "updated_at": "2026-12-01T00:00:00Z"}]"#;
        let mut warned = Vec::new();
        let tasks = Tasks::warned("envoyproxy/envoy", NOW, &given(nulls, "[null]", "[]"), &rules(), &mut warned).unwrap();
        assert_eq!((numbers(&tasks.unassigned), tasks.unassigned[0].assignees.clone(), tasks.unassigned[0].title.clone()), (vec![1], vec!["eve".to_string()], "".to_string()));
        assert_eq!(warned.len(), 3, "{warned:?}");
        assert!(warned[1] == "1 of the pulls had no number, so they are left out", "{warned:?}");
        assert_eq!(tasks.partial, vec!["deploys", "stalled", "triage", "unassigned"]);
        // An issue, or run, of which when it was is not known, is left out, and warned of.
        let issues = r#"[{"number": 4, "created_at": "soon"}]"#;
        let runs = r#"[{"id": 5, "created_at": "soon", "head_sha": "e1"}]"#;
        let mut warned = Vec::new();
        let tasks = Tasks::warned("envoyproxy/envoy", NOW, &given("[]", issues, runs), &rules(), &mut warned).unwrap();
        assert_eq!(warned, vec!["When #4 was opened is not known, so it is left out", "When run 5 started is not known, so it is left out"]);
        assert_eq!(tasks.partial, vec!["deploys", "triage"]);
        for repo in ["envoyproxy/envoy", "a-b/c.d_e", "dependabot[bot]/x"] {
            assert!(is_repo(repo), "{repo}");
        }
        for repo in ["envoyproxy", "envoyproxy/", "/envoy", "-a/b", "a/b/c", "a/..", "a/b?c", "a b/c", "evil.com/x"] {
            assert!(!is_repo(repo), "{repo}");
        }
        assert_eq!(Tasks { repo: "a/..".into(), ..Tasks::default() }.href("pull/1"), None);
    }
}
