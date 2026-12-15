//! The branches that security releases are built from. Each set of patch branches has one branch
//! per line of an unreleased release. Each branch carries patches on top of its upstream, in
//! order. Each patch is matched to the advisory it fixes or backports.
//!
//! `security branches --config <releases.yaml> --wants` lists what to fetch from the forge: the
//! repository's branches, a comparison of each branch with its upstream, and each pull request
//! the releases name. `security branches --config <releases.yaml>` reads the fetched data and
//! writes the file the plugin reads (`Branches`). The plugin shows each branch with its missing
//! fixes, its patches that belong to no release, and its out-of-order patches. It also uses the
//! location of each fix to show what a release still needs.
//!
//! The branches hold embargoed patches. Serve the file only where nobody else can read it, like
//! the file of unpublished advisories.

use super::plain;
use super::releases::{self, Entry, MAIN, Release, Releases, Set};
use super::undone::{self, Standing, Undoes};
use super::verdict::{self, Evidence, Health, Mark, Stack, Verdict};
use crusti_sdk::model::{Files, Kind, Named};
use crusti_sdk::route;
use crusti_sdk::view::{Cell, Dot, Head, Link, LinkLook, Node, State as Going, Table, TableLook, Tone, View};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// All the branches, in one file.
pub const BRANCHES: Kind = Kind("security/branches");
/// The path of the file under the site's data.
pub const BRANCHES_FILES: Files = Files { at: "security/branches", named: Named::One };

/// The file's schema version. Bump it when the format changes.
pub const SCHEMA: u32 = 2;

/// The maximum number of characters kept from a commit subject or a pull request title.
const SUBJECT: usize = 200;

/// The file the plugin reads. What a branch in it does not say cannot be left out, so that none
/// is taken as up to date because the file does not say that it is behind.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Branches {
    pub schema: u32,
    /// Whether the file has what is under embargo, which it always does.
    pub unpublished: bool,
    /// When the file was made.
    pub generated: String,
    /// The releases it was made from, by their digest (`Releases::digest`).
    pub releases: String,
    pub branches: Vec<Branch>,
    /// The pull requests the releases name, keyed by number.
    pub pulls: BTreeMap<u64, Pull>,
}

/// A set's patch branch for one line.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Branch {
    pub set: String,
    pub line: String,
    pub name: String,
    pub upstream: String,
    /// The branch or upstream that is missing from the forge, if any. If set, the fields below
    /// are left empty.
    pub missing: Option<String>,
    /// `ahead` counts commits on the branch but not on its upstream. `behind` counts the reverse.
    pub ahead: u64,
    pub behind: u64,
    /// Its patches, oldest first. Fewer than `ahead` if the forge did not return all of them.
    pub commits: Vec<Commit>,
    /// Its tip commit, if it is known.
    pub tip: Option<String>,
    /// When the oldest commit on its upstream that it lacks was made, if it is behind and that
    /// was fetched.
    pub since: Option<String>,
    /// How the last complete CI run on it ended, `success` or `failure`, when that ran, and the
    /// commit it ran on, if fetched.
    pub checks: Option<String>,
    pub checked_at: Option<String>,
    pub checked: Option<String>,
    /// What its upstream follows, as `owner/repo:branch`, if its set says so; how many commits
    /// the upstream lacks from it, and when the oldest of those was made, if fetched.
    pub source: Option<String>,
    pub source_behind: Option<u64>,
    pub source_since: Option<String>,
}

impl Branch {
    /// How many of its patches the file does not have, or None if it has others than it counts.
    pub fn unseen(&self) -> Option<u64> {
        let whole = self.ahead != self.commits.len() as u64 || self.tip.is_none() || self.commits.last().is_none_or(|last| self.tip.as_deref().is_some_and(|tip| same_sha(tip, &last.sha)));
        self.ahead.checked_sub(self.commits.len() as u64).filter(|_| whole)
    }
}

/// Whether two shas, either of which may be shortened, are of the same commit.
pub fn same_sha(a: &str, b: &str) -> bool {
    a.len().min(b.len()) >= 7 && (a.starts_with(b) || b.starts_with(a))
}

/// A patch on a branch.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Commit {
    pub sha: String,
    pub subject: String,
    /// The advisories this commit fixes, if it is a fix or backport. One pull request can fix
    /// more than one.
    pub fixes: Vec<Placed>,
    /// Whether it is one of the commits of a pull request that are the fix together.
    pub part: bool,
    /// The advisories it may be the fix of, or a part of it: it is in the pull request of each,
    /// but not all of that pull request's commits are on the branch, or its message names more
    /// than one. So it does not show that the fix is there.
    pub perhaps: Vec<Placed>,
    /// The GHSA and CVE ids that its whole message names, if they were fetched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ids: Option<Vec<String>>,
    /// What its message says of taking another commit out, once the patches are known.
    #[serde(skip)]
    pub undoes: Undoes,
    /// Every GHSA and CVE id that its patch gives away, once the patches are known.
    #[serde(skip)]
    pub reveals: Vec<String>,
    /// Whether a fix's commit names its advisory, once the patches are known (`with_messages`).
    #[serde(skip)]
    pub names: Option<Names>,
    /// Whether its message has a description, once the patches are known.
    #[serde(skip)]
    pub described: Option<bool>,
    /// Whether only its title, which is that of one of the pull request's commits, says that it is
    /// part of the fix, as its patch does not name the advisory. Another of the same title would
    /// pass for it.
    #[serde(skip)]
    pub by_title: bool,
    /// The CVEs of the advisories in `fixes`, if those are known.
    #[serde(skip)]
    pub cves: Vec<String>,
    /// Whether its patch has a file that is not text, which is not read for ids.
    #[serde(skip)]
    pub binary: bool,
}

/// Whether a fix's commit names its advisory, by GHSA id or CVE: in its message, and in the lines
/// it adds to the changelog, if the releases name one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub message: bool,
    pub changelog: Option<bool>,
}

impl Names {
    /// Whether it names its advisory everywhere it must.
    pub fn all(&self) -> bool {
        self.message && self.changelog != Some(false)
    }

    /// Where it does not name its advisory, in words.
    pub fn missing(&self) -> String {
        let mut not = Vec::new();
        if !self.message {
            not.push("its commit message");
        }
        if self.changelog == Some(false) {
            not.push("the changelog");
        }
        format!("The advisory is not named in {}", not.join(" or "))
    }
}

/// The branches with what the patches' text says of each commit's message: whether a fix names
/// its advisory, and whether any patch has a description.
pub fn with_messages(mut branches: Branches, releases: &Releases, patches: &crate::patchset::Patches, advisories: Option<&crate::Advisories>) -> Branches {
    let changelog = &releases.changelog;
    let named: BTreeMap<String, crate::patchset::Mentions> = patches.lines.iter().flat_map(|line| &line.patches).filter_map(|patch| Some((patch.sha()?, patch.named(changelog)))).collect();
    let cve = |ghsa: &str| advisories.and_then(|advisories| advisories.advisories.iter().find(|advisory| advisory.id == ghsa)).and_then(|advisory| advisory.cve.clone());
    for branch in &mut branches.branches {
        let names: Vec<Option<Names>> = branch
            .commits
            .iter()
            .map(|commit| {
                // The commits that are a fix together name its advisory between them.
                let together = branch.commits.iter().filter(|other| *other == commit || (commit.part && other.part && other.fixes == commit.fixes));
                let found: Vec<&crate::patchset::Mentions> = together.map(|commit| named.iter().find(|(sha, _)| same_sha(sha, &commit.sha)).map(|(_, found)| found)).collect::<Option<_>>()?;
                let names = |ids: &dyn Fn(&crate::patchset::Mentions) -> &Vec<String>| commit.fixes.iter().all(|fixes| found.iter().flat_map(|found| ids(found)).any(|id| *id == fixes.ghsa || Some(id) == cve(&fixes.ghsa).as_ref()));
                (!commit.fixes.is_empty()).then(|| Names { message: names(&|found| &found.message), changelog: (!changelog.is_empty()).then(|| names(&|found| &found.file)) })
            })
            .collect();
        for (commit, names) in branch.commits.iter_mut().zip(names) {
            commit.names = names;
            let patch = patches.of(&commit.sha);
            commit.described = patch.map(|patch| patch.described(&commit.subject));
            let its = |id: &String| commit.fixes.iter().any(|fixes| *id == fixes.ghsa || Some(id) == cve(&fixes.ghsa).as_ref());
            commit.by_title = commit.part && patch.is_some_and(|patch| !patch.ids().iter().chain(&patch.named(changelog).file).any(its));
            commit.binary = patch.is_some_and(|patch| patch.binary());
            commit.reveals = patch.map(|patch| patch.reveals()).unwrap_or_default();
            // The two files can say different things of it.
            let more: Vec<String> = commit.ids.iter().flatten().filter(|id| !commit.reveals.contains(id)).cloned().collect();
            commit.reveals.extend(more);
        }
    }
    branches
}

/// An advisory, by its release's slug, its 0-based index in that release, and its GHSA id. The
/// first two are as the releases were when the file was made: `Branches::settled` finds it by its
/// id in the releases as they are.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Placed {
    pub release: String,
    pub at: usize,
    pub ghsa: String,
}

/// The parts of a pull request that are kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pull {
    pub title: String,
    /// `open`, `closed` or `merged`.
    pub state: String,
    /// The branch it targets.
    pub base: String,
    /// The review decision from the forge: `approved`, `changes_requested` or
    /// `review_required`. None if it was not fetched.
    pub review: Option<String>,
    /// The overall check status: `success`, `failure` or `pending`. None if it was not fetched.
    pub checks: Option<String>,
}

/// The data fetched from the forge, as `--wants` requests it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Fetched {
    /// The names of all branches in the repository.
    pub branches: Vec<String>,
    /// A comparison of each wanted branch with its upstream, when both exist.
    pub compares: Vec<Compared>,
    /// Each wanted pull request.
    pub pulls: Vec<FetchedPull>,
    /// The last CI run on each wanted branch, when asked for with `checks`.
    pub checks: Vec<FetchedChecks>,
    /// How each upstream stands against what it follows, when asked for with `source`.
    pub sources: Vec<FetchedSource>,
}

/// The last complete CI run on a branch.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FetchedChecks {
    pub branch: String,
    /// How it ended: `success`, or `failure`, `error`, `cancelled` or `timed_out`. Anything else
    /// leaves it unknown: only a complete run counts.
    pub state: Option<String>,
    /// When it ran.
    pub at: Option<String>,
    /// The commit it ran on. Without it a run that passed may have been on an older one.
    pub sha: Option<String>,
}

/// An upstream branch against the branch of another repository it follows.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FetchedSource {
    pub upstream: String,
    pub repo: String,
    pub branch: String,
    /// The commits on the followed branch that the upstream lacks. It must be given, as must
    /// `Compared::behind`: one left out would pass for none.
    pub behind: u64,
    /// When the oldest of them was made.
    pub since: Option<String>,
}

/// How a branch compares with its upstream.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compared {
    pub base: String,
    pub head: String,
    pub ahead: u64,
    pub behind: u64,
    pub commits: Vec<FetchedCommit>,
    /// The head's tip commit. Without it the last of the commits is, if all are given.
    pub tip: Option<String>,
    /// When the oldest commit on the base that the head lacks was made, if fetched.
    pub since: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FetchedCommit {
    pub sha: String,
    pub subject: String,
    /// The GHSA and CVE ids that its whole message names, in any case. Optional: without it they
    /// are read from the patches, if those are of the same commits.
    pub ids: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FetchedPull {
    pub number: u64,
    pub title: String,
    pub state: String,
    #[serde(default)]
    pub merged: bool,
    #[serde(default)]
    pub base: String,
    /// The merge commit, if it was merged.
    pub merge_sha: Option<String>,
    /// The subjects of its commits. Without them one of its commits could pass for all of it.
    pub subjects: Vec<String>,
    /// The review decision and check status, as in `Pull`.
    pub review: Option<String>,
    pub checks: Option<String>,
}

/// The (set, line) pairs to track: for each set, the lines of its unreleased releases. The main
/// line comes first, then the other lines in the order the releases list them.
pub fn wanted(releases: &Releases) -> Vec<(&str, String)> {
    let mut wanted: Vec<(&str, String)> = Vec::new();
    for set in &releases.sets {
        for release in releases.coming(&set.name) {
            for line in release.lines() {
                if !wanted.iter().any(|(name, known)| *name == set.name && known == line) {
                    wanted.push((set.name.as_str(), line.to_string()));
                }
            }
        }
    }
    wanted
}

/// The pull requests that unreleased releases name.
pub fn pulls_wanted(releases: &Releases) -> BTreeSet<u64> {
    let coming = releases.releases.iter().filter(|release| release.released.is_none());
    coming.flat_map(|release| release.patches.values().copied().chain(release.advisories.iter().flat_map(|entry| entry.fix.into_iter().chain(entry.backports.values().copied())))).collect()
}

/// The fetch list, one item per line: `compare <base> <head>` for each branch and its upstream,
/// and `pull <number>` for each pull request. With `health`, also `checks <branch>` for the last
/// CI run on each branch, and `source <upstream> <repo> <branch>` for each upstream that follows
/// a branch of another repository. For a compare, a fetcher may give `since`: when the oldest
/// commit on the base that the head lacks was made.
pub fn wants(releases: &Releases, health: bool) -> String {
    let mut wants = String::new();
    for (set, line) in wanted(releases) {
        let set = releases.set(set).expect("wanted only names sets there are");
        wants.push_str(&format!("compare {} {}\n", set.upstream(&line), set.branch(&line)));
        if !health {
            continue;
        }
        wants.push_str(&format!("checks {}\n", set.branch(&line)));
        if let Some((repo, branch)) = set.source(&line) {
            wants.push_str(&format!("source {} {repo} {branch}\n", set.upstream(&line)));
        }
    }
    for number in pulls_wanted(releases) {
        wants.push_str(&format!("pull {number}\n"));
    }
    wants
}

/// Normalize a subject for matching. Drop a trailing pull request number like `(#123)` and a
/// trailing full stop, lowercase it, and collapse runs of whitespace.
pub(crate) fn same(subject: &str) -> String {
    let mut subject = subject.trim();
    if let Some((before, number)) = subject.rsplit_once("(#")
        && number.strip_suffix(')').is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
    {
        subject = before.trim_end();
    }
    subject.trim_end_matches('.').split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

impl Branches {
    /// Build the branches from the data fetched per `wants`. Fail if anything wanted is missing,
    /// so that a failed fetch does not look like an empty branch.
    pub fn of_forge(releases: &Releases, fetched: Fetched, now: &str) -> Result<Branches, String> {
        let mut pulls = BTreeMap::new();
        let mut by_number = BTreeMap::new();
        for pull in fetched.pulls {
            by_number.insert(pull.number, pull);
        }
        // What is not there is said by its place in what `wants` lists, as its name is private.
        let wanted_pulls = pulls_wanted(releases);
        let count = wanted_pulls.len();
        for (at, number) in (1..).zip(wanted_pulls) {
            let Some(pull) = by_number.get(&number) else { return Err(format!("pull request {at} of the {count} that --wants lists was not fetched")) };
            let state = if pull.merged { "merged" } else if pull.state == "closed" { "closed" } else { "open" };
            // Map the values that the forge's REST or GraphQL API returns. Keep unknown values
            // unchanged instead of dropping them, so they do not look unfetched. They never
            // show as green.
            let as_said = |value: &Option<String>, known: &[(&str, &str)]| {
                value.as_deref().map(str::to_ascii_lowercase).map(|value| known.iter().find(|(is, _)| *is == value).map_or_else(|| plain(Some(&value), 30), |(_, said)| said.to_string()))
            };
            let review = as_said(&pull.review, &[("approved", "approved"), ("changes_requested", "changes_requested"), ("review_required", "review_required")]);
            let checks = as_said(&pull.checks, &[("success", "success"), ("failure", "failure"), ("error", "failure"), ("pending", "pending"), ("expected", "pending")]);
            pulls.insert(number, Pull { title: plain(Some(&pull.title), SUBJECT), state: state.into(), base: plain(Some(&pull.base), SUBJECT), review, checks });
        }
        let there: BTreeSet<&str> = fetched.branches.iter().map(String::as_str).collect();
        if there.is_empty() {
            return Err("no branches were fetched".into());
        }
        let mut branches = Vec::new();
        let wanted = wanted(releases);
        let count = wanted.len();
        for (at, (set_name, line)) in (1..).zip(wanted) {
            let set = releases.set(set_name).expect("wanted only names sets there are");
            let (name, upstream) = (set.branch(&line), set.upstream(&line));
            let source = set.source(&line);
            let mut branch = Branch { set: set_name.into(), line: line.clone(), name: name.clone(), upstream: upstream.clone(), source: source.as_ref().map(|(repo, branch)| format!("{repo}:{branch}")), ..Branch::default() };
            // The last CI run, and how the upstream stands against what it follows. Either may
            // not have been fetched, which leaves it unknown.
            let time = |time: &Option<String>| time.as_deref().filter(|time| crusti_sdk::model::seconds_of(time).is_some()).map(str::to_string);
            if let Some(checks) = fetched.checks.iter().find(|checks| checks.branch == name) {
                let state = checks.state.as_deref().map(str::to_ascii_lowercase);
                branch.checks = state.and_then(|state| match state.as_str() {
                    "success" => Some("success".to_string()),
                    "failure" | "error" | "cancelled" | "timed_out" => Some("failure".to_string()),
                    _ => None,
                });
                branch.checked_at = time(&checks.at);
                branch.checked = checks.sha.as_ref().filter(|sha| is_sha(sha)).map(|sha| sha.to_ascii_lowercase());
            }
            if let Some((repo, followed)) = &source
                && let Some(standing) = fetched.sources.iter().find(|standing| standing.upstream == upstream && &standing.repo == repo && &standing.branch == followed)
            {
                branch.source_behind = Some(standing.behind);
                branch.source_since = time(&standing.since);
            }
            let gone: Vec<&str> = [name.as_str(), upstream.as_str()].into_iter().filter(|branch| !there.contains(branch)).collect();
            if !gone.is_empty() {
                branch.missing = Some(gone.join(" and "));
                branches.push(branch);
                continue;
            }
            let Some(compared) = fetched.compares.iter().find(|compared| compared.base == upstream && compared.head == name) else {
                return Err(format!("comparison {at} of the {count} that --wants lists was not fetched"));
            };
            branch.ahead = compared.ahead;
            branch.behind = compared.behind;
            branch.since = time(&compared.since).filter(|_| compared.behind > 0);
            if compared.commits.iter().any(|commit| !is_sha(&commit.sha)) {
                return Err(format!("comparison {at} of the {count} that --wants lists has a commit with no sha"));
            }
            let last = compared.commits.last().filter(|_| compared.ahead == compared.commits.len() as u64).map(|commit| &commit.sha);
            branch.tip = compared.tip.as_ref().filter(|sha| is_sha(sha)).or(last).map(|sha| sha.to_ascii_lowercase());
            let placed = placed(releases, set_name, &line, &compared.commits, &by_number);
            for (commit, Found { fixes, part, perhaps }) in compared.commits.iter().zip(placed) {
                branch.commits.push(Commit { sha: commit.sha.to_ascii_lowercase(), subject: plain(Some(&commit.subject), SUBJECT), fixes, part, perhaps, ids: commit.ids.as_ref().map(|ids| ids_of(ids)), ..Commit::default() });
            }
            branches.push(branch);
        }
        Ok(Branches { schema: SCHEMA, unpublished: true, generated: now.into(), releases: releases.digest(), branches, pulls })
    }

    /// The branches with each fix's advisory where the releases have it now, which may have
    /// changed since the branches were read. A fix whose advisory is in no release any more is
    /// one of none.
    pub fn settled(mut self, releases: &Releases) -> Branches {
        for branch in &mut self.branches {
            let of = |placed: Placed| releases.releases.iter().filter(|release| release.set.as_ref() == Some(&branch.set)).find_map(|release| Some(Placed { release: release.slug.clone(), at: release.advisories.iter().position(|entry| entry.ghsa == placed.ghsa)?, ghsa: placed.ghsa.clone() }));
            for commit in &mut branch.commits {
                commit.fixes = std::mem::take(&mut commit.fixes).into_iter().filter_map(of).collect();
                commit.perhaps = std::mem::take(&mut commit.perhaps).into_iter().filter_map(of).collect();
            }
        }
        self
    }

    /// The branches with each commit a fix of the advisory that its message names, by GHSA id, or
    /// by CVE if the advisories say which that is. Whatever its title is now, and before what its
    /// pull request says (`placed`), which is for those that name none of the advisories that the
    /// line's releases have:
    ///
    /// - one that names an advisory is its fix, whatever its pull request is of;
    /// - one that names several may be the fix of each;
    /// - one that takes another of the branch out, or puts it back, can quote what that one named,
    ///   so what it names says nothing. One that takes out anything else can be a fix;
    /// - if only some of the commits of an advisory's pull request are there, a commit that names
    ///   it does not show that the rest of the fix is.
    pub fn by_ids(mut self, releases: &Releases, advisories: Option<&crate::Advisories>, patches: Option<&crate::patchset::Patches>) -> Branches {
        let cve = |ghsa: &str| advisories?.advisories.iter().find(|advisory| advisory.id == ghsa)?.cve.clone();
        for branch in &mut self.branches {
            let wanted: Vec<(Placed, Option<String>)> = releases
                .coming(&branch.set)
                .filter(|release| release.lines().any(|line| line == branch.line))
                .flat_map(|release| release.advisories.iter().enumerate().map(|(at, entry)| (Placed { release: release.slug.clone(), at, ghsa: entry.ghsa.clone() }, cve(&entry.ghsa))))
                .collect();
            let partly: Vec<Placed> = branch.commits.iter().flat_map(|commit| commit.perhaps.clone()).collect();
            for at in 0..branch.commits.len() {
                // Those before it have their fixes and CVEs by now.
                let cves = |commit: &Commit| commit.fixes.iter().filter_map(|fixes| cve(&fixes.ghsa)).collect::<Vec<_>>();
                if at > 0 {
                    branch.commits[at - 1].cves = cves(&branch.commits[at - 1]);
                }
                let patch = patches.and_then(|patches| patches.of(&branch.commits[at].sha));
                branch.commits[at].undoes = patch.map(|patch| patch.undoes()).unwrap_or_default();
                branch.commits[at].cves = cves(&branch.commits[at]);
                if undoes_one(releases, &branch.set, &branch.line, &branch.commits[..=at]) {
                    continue;
                }
                let commit = &mut branch.commits[at];
                let ids = commit.ids.clone().or_else(|| patch.map(|patch| patch.ids())).unwrap_or_default();
                let named: Vec<Placed> = wanted.iter().filter(|(placed, cve)| ids.contains(&placed.ghsa) || cve.as_ref().is_some_and(|cve| ids.contains(cve))).map(|(placed, _)| placed.clone()).collect();
                if named.is_empty() || commit.fixes.iter().any(|fixes| named.contains(fixes)) {
                    continue;
                }
                (commit.fixes, commit.part) = (Vec::new(), false);
                if named.len() == 1 && !partly.contains(&named[0]) {
                    commit.fixes = named;
                } else {
                    let more: Vec<Placed> = named.into_iter().filter(|placed| !commit.perhaps.contains(placed)).collect();
                    commit.perhaps.extend(more);
                }
                commit.cves = cves(commit);
            }
        }
        self
    }

    /// The branch with this name.
    pub fn find(&self, name: &str) -> Option<&Branch> {
        self.branches.iter().find(|branch| branch.name == name)
    }
}

/// Whether this can be a commit's sha, whole or shortened.
fn is_sha(sha: &str) -> bool {
    (7..=64).contains(&sha.len()) && sha.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The ids in a list of them, without anything else that is there.
fn ids_of(ids: &[String]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for id in ids.iter().flat_map(|id| crate::linked::ids_in(id)) {
        if !found.contains(&id) {
            found.push(id);
        }
    }
    found
}

/// The pull requests that a commit is of: the one in its title, as a forge merges it, and those of
/// the advisories that it fixes: on main also its backports.
fn pulls_of(releases: &Releases, set: &str, line: &str, commit: &Commit) -> Vec<u64> {
    let of_title = commit.subject.trim_end().strip_suffix(')').and_then(|title| title.rsplit_once("(#")?.1.parse::<u64>().ok());
    let entries = commit.fixes.iter().filter_map(|fixes| releases.coming(set).find(|release| release.slug == fixes.release)?.advisories.get(fixes.at));
    of_title.into_iter().chain(entries.flat_map(|entry| entry.fix.into_iter().chain(Release::pull_on(entry, line)).chain(entry.backports.values().copied().filter(|_| line == MAIN)))).collect()
}

/// Whether the last of these commits takes one before it out, or puts it back.
fn undoes_one(releases: &Releases, set: &str, line: &str, commits: &[Commit]) -> bool {
    // Most say nothing of it, and need no more reading.
    if commits.last().is_none_or(|last| [&last.undoes, &Undoes::of(&last.subject)].into_iter().all(|undoes| *undoes == Undoes::default())) {
        return false;
    }
    let pulls: Vec<Vec<u64>> = commits.iter().map(|commit| pulls_of(releases, set, line, commit)).collect();
    undone::still(commits, &pulls, &releases.pulls).last().is_some_and(|says| says.names)
}

/// What a commit on a branch fixes, as `Commit` has it.
#[derive(Clone, Default)]
struct Found {
    fixes: Vec<Placed>,
    part: bool,
    perhaps: Vec<Placed>,
}

/// The advisories that each commit on a set's branch for a line fixes by its pull request, and
/// those it may be part of a fix of. Only unreleased releases on the line count. What its message
/// names goes before this (`Branches::by_ids`).
///
/// A commit is a fix if it is its pull request's merge commit, else by the pull request's title:
/// first that for this line, then the one for main. It fixes every advisory that names that pull
/// request.
///
/// A fix that no commit is by those can be found by the subjects of its pull request's commits,
/// as when a branch has them one by one. A pull request can carry commits that are not the fix,
/// so this takes all of its own: those that no other advisory's pull request has. If only some
/// are on the branch, whether the fix is there is not known.
fn placed(releases: &Releases, set: &str, line: &str, commits: &[FetchedCommit], pulls: &BTreeMap<u64, FetchedPull>) -> Vec<Found> {
    let coming: Vec<&Release> = releases.coming(set).filter(|release| release.lines().any(|known| known == line)).collect();
    let entries: Vec<(Placed, &Entry)> = coming.iter().flat_map(|release| release.advisories.iter().enumerate().map(|(at, entry)| (Placed { release: release.slug.clone(), at, ghsa: entry.ghsa.clone() }, entry))).collect();
    let mut placed: Vec<Found> = vec![Found::default(); commits.len()];
    for (commit, found) in commits.iter().zip(&mut placed) {
        let (sha, subject) = (commit.sha.to_ascii_lowercase(), same(&commit.subject));
        let merged = |pull: &FetchedPull| pull.merge_sha.as_deref().is_some_and(|merge| same_sha(&merge.to_ascii_lowercase(), &sha));
        let titled = |pull: &FetchedPull| same(&pull.title) == subject;
        let of = |pull: &dyn Fn(&Entry) -> Option<u64>, is: &dyn Fn(&FetchedPull) -> bool| {
            let number = entries.iter().filter_map(|(_, entry)| pull(entry)).find(|number| pulls.get(number).is_some_and(is))?;
            Some(entries.iter().filter(|(_, entry)| pull(entry) == Some(number)).map(|(placed, _)| placed.clone()).collect::<Vec<_>>())
        };
        let (here, main) = (|entry: &Entry| Release::pull_on(entry, line), |entry: &Entry| entry.fix);
        found.fixes = of(&here, &merged).or_else(|| of(&main, &merged)).or_else(|| of(&here, &titled)).or_else(|| of(&main, &titled)).unwrap_or_default();
    }
    let by_title: Vec<bool> = placed.iter().map(|found| !found.fixes.is_empty()).collect();
    for (of, entry) in &entries {
        if placed.iter().any(|found| found.fixes.contains(of)) {
            continue;
        }
        let numbers: BTreeSet<u64> = entry.fix.into_iter().chain(entry.backports.values().copied()).collect();
        // What another advisory's pull request has too says nothing of which of them is there.
        let others: BTreeSet<String> = entries
            .iter()
            .flat_map(|(_, other)| other.fix.into_iter().chain(other.backports.values().copied()))
            .filter(|number| !numbers.contains(number))
            .filter_map(|number| pulls.get(&number))
            .flat_map(|pull| pull.subjects.iter().chain([&pull.title]).map(|subject| same(subject)))
            .collect();
        let mut some: Vec<usize> = Vec::new();
        for pull in [Release::pull_on(entry, line), entry.fix].into_iter().flatten().filter_map(|number| pulls.get(&number)) {
            let passing = |subject: &str| ["merge ", "fixup! ", "squash! ", "revert \"", "reapply \""].iter().any(|start| subject.starts_with(start));
            let own: BTreeSet<String> = pull.subjects.iter().map(|subject| same(subject)).filter(|subject| !subject.is_empty() && !passing(subject) && !others.contains(subject)).collect();
            let there: Vec<usize> = commits.iter().enumerate().filter(|(at, commit)| !by_title[*at] && own.contains(&same(&commit.subject))).map(|(at, _)| at).collect();
            let found: BTreeSet<String> = there.iter().map(|at| same(&commits[*at].subject)).collect();
            if !own.is_empty() && found == own {
                there.iter().for_each(|at| {
                    placed[*at].part = true;
                    placed[*at].fixes.push(of.clone());
                });
                some.clear();
                break;
            }
            some.extend(there);
        }
        some.sort_unstable();
        some.dedup();
        some.iter().for_each(|at| placed[*at].perhaps.push(of.clone()));
    }
    placed
}

/// The status of a patch on a branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Is {
    /// In the right place.
    Fine,
    /// Before a patch it should follow, or after a patch it should precede.
    OutOfOrder,
    /// Another patch for an advisory that has one earlier on the branch. It is part of that fix,
    /// which is not finished until they are folded into one.
    Fold,
    /// A fix that a later commit on the branch reverts.
    Reverted,
    /// A fix before a commit that is no fix, which may take it out.
    Unsure,
    /// Belongs to no unreleased release.
    Unknown,
    /// Fixes an advisory that this line should not fix.
    NotWanted,
}

/// A branch checked against the releases built from it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Checked<'a> {
    /// Each patch with its status.
    pub patches: Vec<(&'a Commit, Is)>,
    /// Advisories that should be fixed on it but are not, as (release, advisory index).
    pub missing: Vec<(&'a Release, usize)>,
    /// The number of advisories that should be fixed on it.
    pub wanted: usize,
    /// What each patch says of those before it. One that takes out a fix that is then not there,
    /// has `takes`.
    pub says: Vec<Standing>,
    /// For each patch that is `Unsure`, which later one that is by, and what to do.
    pub why: Vec<String>,
}

impl Checked<'_> {
    /// Find the fix for a release's advisory. Return the index of its first patch that is not
    /// reverted and an overall status: `Fold` if there are more, else that one's. `Reverted` if all are, or if one of them is and
    /// did not land again.
    pub fn fix_of(&self, release: &str, at: usize) -> Option<(usize, Is)> {
        let its: Vec<(usize, Is)> = self.patches.iter().enumerate().filter(|(_, (commit, _))| commit.fixes.iter().any(|fixes| fixes.release == release && fixes.at == at)).map(|(place, (_, is))| (place, *is)).collect();
        let there: Vec<(usize, Is)> = its.iter().copied().filter(|(_, is)| *is != Is::Reverted).collect();
        // A fix of several patches is reverted if any of them is, and is not there again: as one with
        // its title, or for a fix that is not a pull request's commits, any after what reverted it.
        let of = |place: usize| self.patches[place].0;
        let gone = |(place, is): &&(usize, Is)| *is == Is::Reverted && !there.iter().any(|(other, _)| same(&of(*other).subject) == same(&of(*place).subject) || (!of(*place).part && self.says[*place].out.is_some_and(|by| *other > by)));
        if let Some(gone) = its.iter().find(gone) {
            return Some(*gone);
        }
        match there.as_slice() {
            [] => its.first().copied(),
            // Its other fix is the one that has another patch.
            [(place, Is::Fold)] => Some((*place, Is::Fine)),
            [one] => Some(*one),
            [(place, _), ..] => Some((*place, Is::Fold)),
        }
    }

    /// The places of the patches that are the fix of a release's advisory, without those that are
    /// reverted.
    pub fn patches_of(&self, release: &str, at: usize) -> Vec<usize> {
        self.patches.iter().enumerate().filter(|(_, (commit, is))| *is != Is::Reverted && commit.fixes.iter().any(|fixes| fixes.release == release && fixes.at == at)).map(|(place, _)| place).collect()
    }

    /// That the fix of a release's advisory has more than one patch, if it does (`Is::Fold`).
    pub fn several(&self, release: &str, at: usize) -> Option<String> {
        let its: Vec<String> = self.patches_of(release, at).iter().map(|place| format!("#{}", place + 1)).collect();
        let (last, others) = its.split_last().filter(|(_, others)| !others.is_empty())?;
        Some(format!("{} patches for this advisory: {} and {last}. Fold them into one", its.len(), others.join(", ")))
    }

    /// For a patch that others are to be folded into, their places and why.
    pub fn folds(&self, at: usize) -> Option<(Vec<usize>, String)> {
        let of = |fixes: &Placed| {
            let its = self.patches_of(&fixes.release, fixes.at);
            let others = its.split_first().filter(|(first, _)| **first == at)?.1.to_vec();
            Some((others, self.several(&fixes.release, fixes.at)?))
        };
        self.patches.get(at)?.0.fixes.iter().find_map(of)
    }

    /// For a patch to be folded into an earlier one, the place of that and why.
    pub fn fold(&self, at: usize) -> Option<(usize, String)> {
        let (commit, is) = self.patches.get(at)?;
        let of = |fixes: &Placed| Some((self.patches_of(&fixes.release, fixes.at).first().copied().filter(|first| *first < at)?, self.several(&fixes.release, fixes.at)?));
        commit.fixes.iter().filter(|_| *is == Is::Fold).find_map(of)
    }

    /// Why it is not known whether the fix of a release's advisory is still there (`Is::Unsure`).
    pub fn unsure(&self, release: &str, at: usize) -> String {
        let its = self.patches.iter().position(|(commit, is)| *is == Is::Unsure && commit.fixes.iter().any(|fixes| fixes.release == release && fixes.at == at));
        its.and_then(|at| self.why.get(at)).cloned().unwrap_or_default()
    }

    /// Those of its patches that someone has to look at, as only their titles say that they are
    /// part of a fix: all, or those of the fix of a release's advisory. It does not keep a
    /// release from being ready.
    pub fn looks(&self, fix: Option<(&str, usize)>) -> Vec<usize> {
        let of = |commit: &Commit| fix.is_none_or(|(release, at)| commit.fixes.iter().any(|fixes| fixes.release == release && fixes.at == at));
        self.patches.iter().enumerate().filter(|(_, (commit, is))| commit.by_title && *is != Is::Reverted && of(commit)).map(|(at, _)| at).collect()
    }

    /// Whether a commit on the branch may be part of the fix of a release's advisory.
    pub fn perhaps(&self, release: &str, at: usize) -> bool {
        self.patches.iter().any(|(commit, _)| commit.perhaps.iter().any(|fixes| fixes.release == release && fixes.at == at))
    }
}

/// Which patches after one, as they are no fixes, leave it not known whether that is still there,
/// and what to do.
fn unsure(commits: &[Commit], known: &[Vec<(usize, usize)>], at: usize) -> String {
    let others: Vec<String> = (at + 1..commits.len()).filter(|after| known[*after].is_empty()).map(|at| format!("{}, “{}”", at + 1, commits[at].subject)).collect();
    match others.as_slice() {
        [one] => format!("Patch {one}, is no fix, and whether it undoes this one cannot be told. Taking it off the branch clears this, or making it part of the fix it belongs to"),
        all => format!("Patches {}, are no fixes, and whether they undo this one cannot be told. Taking them off the branch clears this, or making each part of the fix it belongs to", all.join(", and ")),
    }
}

/// Check a branch. Each advisory of an unreleased release from the branch's set must be fixed on
/// the branch if the release covers the branch's line. The fixes must follow the order of the
/// releases, then the order of the advisories within each release.
pub fn check<'a>(releases: &'a Releases, branch: &'a Branch) -> Checked<'a> {
    let coming: Vec<&Release> = releases.coming(&branch.set).filter(|release| release.lines().any(|line| line == branch.line)).collect();
    let order = |placed: &Placed| coming.iter().position(|release| release.slug == placed.release).filter(|at| placed.at < coming[*at].advisories.len()).map(|at| (at, placed.at));
    let mut checked = Checked::default();
    // The fixes that are there so far.
    let mut seen: BTreeSet<(usize, usize)> = BTreeSet::new();
    let pulls: Vec<Vec<u64>> = branch.commits.iter().map(|commit| pulls_of(releases, &branch.set, &branch.line, commit)).collect();
    let mut says = undone::still(&branch.commits, &pulls, &releases.pulls);
    // Each patch's position in the expected order. None for patches that are not a fix in its place.
    let mut places: Vec<Option<(usize, usize)>> = Vec::new();
    let known: Vec<Vec<(usize, usize)>> = branch.commits.iter().map(|commit| commit.fixes.iter().filter_map(order).collect()).collect();
    // What a commit that is no fix does is not known, whatever it says, so it can undo any before it.
    let other = known.iter().rposition(Vec::is_empty);
    for (at, ((commit, Standing { out, .. }), known)) in branch.commits.iter().zip(&says).zip(&known).enumerate() {
        // A pull request that fixes more than one is wanted where any of them is.
        let wanted: Vec<(usize, usize)> = known.iter().copied().filter(|(release, at)| coming[*release].wants(&coming[*release].advisories[*at], &branch.line)).collect();
        let place = wanted.iter().min().copied();
        let is = if known.is_empty() {
            Is::Unknown
        } else if out.is_some() {
            Is::Reverted
        } else if wanted.is_empty() {
            Is::NotWanted
        } else if wanted.iter().filter(|place| !seen.insert(**place)).count() > 0 {
            Is::Fold
        } else if other.is_some_and(|other| at < other) {
            Is::Unsure
        } else {
            Is::Fine
        };
        places.push(if matches!(is, Is::Fine | Is::Unsure) { place } else { None });
        checked.patches.push((commit, is));
    }
    // Only what takes out a fix is of note.
    for (at, says) in says.iter_mut().enumerate() {
        says.takes &= checked.patches[..at].iter().any(|(_, is)| *is == Is::Reverted);
    }
    checked.why = (0..says.len()).map(|at| if checked.patches[at].1 == Is::Unsure { unsure(&branch.commits, &known, at) } else { String::new() }).collect();
    checked.says = says;
    // Patches outside the longest in-order run are out of order. A fix is where its first patch is.
    let ordered: Vec<(usize, (usize, usize))> = places.iter().enumerate().filter_map(|(at, place)| place.map(|place| (at, place))).collect();
    let mut longest: Vec<usize> = vec![1; ordered.len()];
    let mut before: Vec<Option<usize>> = vec![None; ordered.len()];
    for at in 0..ordered.len() {
        for earlier in 0..at {
            if ordered[earlier].1 < ordered[at].1 && longest[earlier] + 1 > longest[at] {
                longest[at] = longest[earlier] + 1;
                before[at] = Some(earlier);
            }
        }
    }
    let mut kept = BTreeSet::new();
    // Among the longest runs, pick the one that ends at the earliest place. Then a fix moved
    // ahead of its place counts as out of order, not the fixes it jumped over.
    let mut at = longest.iter().enumerate().max_by_key(|(at, length)| (**length, std::cmp::Reverse(ordered[*at].1))).map(|(at, _)| at);
    while let Some(now) = at {
        kept.insert(ordered[now].0);
        at = before[now];
    }
    for (at, _) in &ordered {
        if !kept.contains(at) {
            checked.patches[*at].1 = Is::OutOfOrder;
        }
    }
    for release in &coming {
        for (at, entry) in release.advisories.iter().enumerate() {
            if release.wants(entry, &branch.line) {
                checked.wanted += 1;
                if checked.fix_of(&release.slug, at).is_none_or(|(_, is)| is == Is::Reverted) {
                    checked.missing.push((release, at));
                }
            }
        }
    }
    checked
}

/// The link to the branches overview.
pub fn href() -> String {
    route::with_query(&super::views::CLAIM.href("").unwrap_or_default(), &[("view", "patches".into())])
}

/// The link to a branch's page.
pub fn href_of(name: &str) -> String {
    route::with_query(&super::views::CLAIM.href("").unwrap_or_default(), &[("branch", name.into())])
}

/// A branch's name, linked to its page.
fn linked(branch: &Branch) -> Node {
    Node::Link(Link { href: Some(href_of(&branch.name)), text: branch.name.clone(), ..Link::default() })
}

/// The heading of a branch's column: its line, linking to the branch's page here, coloured by
/// the branch's health, whether the fixes on it are finished, and whether someone has to
/// look at a patch on it, which the stylesheet draws as a square before it. The reasons are said on hover.
fn branch_head(stack: &Stack) -> Head {
    let (Some(branch), Some(health)) = (stack.branch, &stack.health) else {
        return Head { text: stack.line.clone(), name: "health".into(), title: Some(stack.known.sentence()), state: stack.known.is.going(), ..Head::default() };
    };
    let health: Vec<&Mark> = health.said().into_iter().chain(stack.unfinished()).chain(&stack.look).collect();
    let said: Vec<&str> = health.iter().map(|mark| mark.why.as_str()).collect();
    Head { text: stack.line.clone(), name: "health".into(), title: Some(format!("{}: {}", branch.name, said.join("; "))), href: Some(href_of(&branch.name)), state: Mark::worst(health).is.going(), ..Head::default() }
}

/// How far a branch is from its upstream, and that from what it follows, in a word or two.
fn standing(branch: &Branch, health: &Health) -> Node {
    let mark = health.standing();
    let text = match (&branch.missing, branch.behind, branch.source_behind) {
        (Some(_), _, _) => "not there".to_string(),
        (None, behind, _) if behind > 0 => format!("{behind} behind"),
        (None, _, Some(behind)) if behind > 0 && mark.is > verdict::Is::Done => format!("base {behind} behind"),
        _ if mark.is == verdict::Is::Done => "up to date".into(),
        _ => "not known".into(),
    };
    let why: Vec<&str> = [&health.upstream].into_iter().chain(&health.source).map(|mark| mark.why.as_str()).collect();
    Node::Said { text, title: Some(why.join("; ")), state: mark.is.going().unwrap_or_default() }
}

/// That what a branch is on is behind what that follows, though not for long, which is normal.
fn lag(branch: &Branch, health: &Health) -> Option<Node> {
    let behind = branch.source_behind.filter(|behind| *behind > 0)?;
    health.source.as_ref().filter(|mark| mark.is == verdict::Is::Done)?;
    Some(Node::Muted(format!(", base {behind} behind {}", branch.source.as_deref().unwrap_or_default())))
}

/// The problems of a branch's patches, one per line, or a single "nothing" if it has none.
fn problems(releases: &Releases, branch: &Branch, checked: &Checked, inputs: &Evidence) -> View {
    let said: View = verdict::wrong(releases, branch, checked, inputs, None).into_iter().map(|(text, mark)| Node::Line(vec![Node::Said { text, title: Some(mark.why), state: mark.is.going().unwrap_or_default() }])).collect();
    if !said.is_empty() {
        return said;
    }
    let nothing = "Nothing missing, out of order, or unknown";
    let look = verdict::look(branch, checked, None);
    vec![Node::Said { text: "nothing".into(), title: Some(look.as_ref().map_or(nothing.into(), |look| format!("{nothing}, but {}", look.but()))), state: look.map_or(Going::Good, |_| Going::Warn) }]
}

/// How many of the fixes a branch needs are on it.
fn fixes(releases: &Releases, branch: &Branch, checked: &Checked, inputs: &Evidence) -> Node {
    let (count, mark) = verdict::fixes(releases, branch, checked, inputs);
    Node::Said { text: format!("{count} of {}", checked.wanted), title: Some(format!("Fixes on this branch, of those its releases need. {}", mark.sentence())), state: mark.is.going().unwrap_or_default() }
}

/// An error for each upcoming release of a set whose advisories are out of order: then the
/// branches cannot be made so that each line's patches apply in turn.
fn misordered(releases: &Releases, set: &str) -> View {
    releases
        .releases
        .iter()
        .filter(|release| release.released.is_none() && release.set.as_deref() == Some(set))
        .flat_map(|release| release.misordered().into_iter().map(|(_, why)| Node::problem(format!("{}: {why}", release.name))))
        .collect()
}

/// The lines of a set that a release still to come is made from, and that the branches file does
/// not have.
fn unread<'a>(releases: &'a Releases, branches: &Branches, set: &'a Set) -> Vec<&'a str> {
    let mut lines: Vec<&str> = Vec::new();
    for line in releases.coming(&set.name).flat_map(Release::lines) {
        if !lines.contains(&line) && !branches.branches.iter().any(|branch| branch.set == set.name && branch.line == line) {
            lines.push(line);
        }
    }
    lines
}

/// All the branches, grouped by set: how each compares with its upstream, and its problems.
pub fn overview(releases: &Releases, branches: &Branches, inputs: &Evidence) -> View {
    let mut page = Vec::new();
    if releases.sets.is_empty() {
        page.push(Node::note("The releases define no branch sets."));
    }
    for set in &releases.sets {
        // The upcoming release made from the set's branches: their fixes and problems are its,
        // and mean nothing without one.
        // The heading links to the release's page.
        let made: Vec<&Release> = releases.releases.iter().filter(|release| release.released.is_none() && release.set.as_ref() == Some(&set.name)).collect();
        let called = if made.is_empty() { "none".to_string() } else { made.iter().map(|release| release.name.as_str()).collect::<Vec<_>>().join(", ") };
        let href = match made.as_slice() {
            [release] => Some(super::releases::href_of(&release.slug)),
            _ => None,
        };
        // Red if a release's advisories are out of order, which its page says.
        let out: Vec<String> = made.iter().flat_map(|release| release.misordered()).map(|(_, why)| why).collect();
        page.push(Node::Heading { text: format!("Release: {called}"), tone: Tone::Plain, state: (!out.is_empty()).then_some(Going::Bad), why: (!out.is_empty()).then(|| out.join(" ")), href });
        let none = || vec![Node::Muted("–".into())];
        // The pull request that brings the release's patches onto a line's branch, as its icon.
        // A release's patch stack is its pull requests, so one that has none says so.
        let pulls = |line: &str| -> (Vec<u64>, View) {
            let numbers: Vec<u64> = made.iter().filter_map(|release| release.patches.get(line).copied()).collect();
            let shown = if numbers.is_empty() && !made.is_empty() {
                vec![Node::Said { text: "none".into(), title: Some(format!("No patches pull request is written for {line}")), state: Going::Bad }]
            } else {
                numbers
                    .iter()
                    .map(|number| {
                        let link = releases.pull(*number);
                        Node::Link(Link { text: String::new(), title: Some(format!("Patches pull request {}", link.title.as_deref().unwrap_or(&link.text))), look: LinkLook::Beside, ..link })
                    })
                    .collect()
            };
            (numbers, shown)
        };
        let mut rows: Vec<Vec<Cell>> = branches
            .branches
            .iter()
            .filter(|branch| branch.set == set.name)
            .map(|branch| {
                let checked = check(releases, branch);
                let health = verdict::health(releases, branch, inputs);
                let known = branch.missing.is_none() && !made.is_empty();
                let (numbers, pull) = pulls(&branch.line);
                let ci = vec![ci(releases, branch, &health, &numbers)];
                vec![
                    Cell::Of(pull),
                    Cell::Of(ci),
                    Cell::Head(vec![linked(branch)]),
                    Cell::Of(vec![Node::Link(releases.tree(&branch.upstream))]),
                    // What the base follows, if it follows anything.
                    Cell::Of(branch.source.as_deref().and_then(|source| releases.tree_of(source)).map(|link| vec![Node::Link(link)]).unwrap_or_else(none)),
                    Cell::Of(vec![standing(branch, &health)]),
                    Cell::Of(vec![Node::Text(branch.ahead.to_string())]),
                    Cell::Of(if known { vec![fixes(releases, branch, &checked, inputs)] } else { none() }),
                    Cell::Of(if known { problems(releases, branch, &checked, inputs) } else { none() }),
                ]
            })
            .collect();
        // Those that the branches file should have and does not.
        rows.extend(unread(releases, branches, set).into_iter().map(|line| {
            let mark = verdict::unread(line);
            let name = set.branch(line);
            let unknown = || vec![Node::Said { text: mark.is.word().into(), title: Some(mark.sentence()), state: mark.is.going().unwrap_or_default() }];
            vec![
                Cell::Of(pulls(line).1),
                Cell::Of(vec![Node::Dots(vec![Dot { went: mark.is.went(), href: None, title: format!("{name}: {}", mark.why) }])]),
                Cell::Head(vec![Node::Link(Link { href: Some(href_of(&name)), text: name.clone(), ..Link::default() })]),
                Cell::Of(vec![Node::Link(releases.tree(&set.upstream(line)))]),
                Cell::Of(none()),
                Cell::Of(unknown()),
                Cell::Of(none()),
                Cell::Of(unknown()),
                Cell::Of(unknown()),
            ]
        }));
        page.push(Node::Table(Table {
            look: TableLook::Wide,
            name: "branches".into(),
            head: ["PR", "CI", "Branch", "Base", "Upstream", "Status", "Patches", "Fixes", "Problems"].into_iter().map(Head::text).collect(),
            rows,
            empty: Some("No upcoming release uses these branches.".into()),
            ..Table::default()
        }));
    }
    page
}

/// How the last complete CI run on a branch ended, as a square linked to its first patches pull
/// request's checks.
fn ci(releases: &Releases, branch: &Branch, health: &Health, numbers: &[u64]) -> Node {
    let href = numbers.first().and_then(|number| releases.pull(*number).href).map(|href| format!("{href}/checks"));
    Node::Dots(vec![Dot { went: health.ci.is.went(), href, title: format!("{}: {}", branch.name, health.ci.why) }])
}

/// A short label for an advisory of a release: its id or title, linked to the advisory's page,
/// then the release name and the advisory's position in it.
fn short(release: &Release, at: usize) -> View {
    let entry = &release.advisories[at];
    let called = entry.ghsa.clone();
    vec![
        Node::Link(Link { href: Some(super::releases::page_of(entry)), text: called, ..Link::default() }),
        Node::Muted(format!(" {} {}", release.name, at + 1)),
    ]
}

/// The page for one branch: each patch in order with the advisory it fixes, and the fixes
/// missing from it.
pub fn branch(releases: &Releases, branches: &Branches, inputs: &Evidence, name: &str) -> View {
    let Some(branch) = branches.find(name) else {
        // One that a release does have is only not known.
        let line = releases.sets.iter().find_map(|set| unread(releases, branches, set).into_iter().find(|line| set.branch(line) == name));
        let why = line.map_or_else(|| format!("No upcoming release has a branch called {name}."), |line| verdict::unread(line).sentence());
        return vec![Node::problem(why), Node::Link(Link { href: Some(href()), text: "All branches".into(), ..Link::default() })];
    };
    let mut page = misordered(releases, &branch.set);
    if let Some(missing) = &branch.missing {
        page.push(Node::problem(format!("{missing} is not on the forge.")));
        return page;
    }
    let checked = check(releases, branch);
    // Each state below that is by it has only a word.
    let read = verdict::read(branch, &checked, inputs);
    let unlike = verdict::unlike(&branch.name);
    if read.files.why == unlike.why {
        page.push(Node::problem(unlike.sentence()));
    }
    // What is known of the branch, as on the release page: the branch itself, its releases and
    // their patches pull requests, its CI, what it is on and how it stands.
    let made: Vec<&Release> = releases.releases.iter().filter(|release| release.released.is_none() && release.set.as_ref() == Some(&branch.set)).collect();
    let numbers: Vec<u64> = made.iter().filter_map(|release| release.patches.get(&branch.line).copied()).collect();
    let row = |name: &str, view: View| vec![Cell::Head(vec![Node::Text(name.into())]), Cell::Of(view)];
    let none = || vec![Node::Muted("–".into())];
    let joined = |views: Vec<View>| -> View {
        let mut joined = Vec::new();
        for (at, view) in views.into_iter().enumerate() {
            if at > 0 {
                joined.push(Node::Muted(", ".into()));
            }
            joined.extend(view);
        }
        if joined.is_empty() { none() } else { joined }
    };
    let release = joined(made.iter().map(|release| vec![Node::Link(Link { href: Some(super::releases::href_of(&release.slug)), text: release.name.clone(), ..Link::default() })]).collect());
    let pulls = if numbers.is_empty() && !made.is_empty() {
        vec![Node::Said { text: "none".into(), title: Some(format!("No patches pull request is written for {}", branch.line)), state: Going::Bad }]
    } else {
        joined(numbers.iter().map(|number| vec![Node::Link(releases.pull(*number)), state_of(branches, *number)]).collect())
    };
    let health = verdict::health(releases, branch, inputs);
    let mut rows = vec![
        row("Branch", vec![Node::Link(releases.tree(&branch.name))]),
        row("Release", release),
        row("Pull request", pulls),
        row("CI", vec![ci(releases, branch, &health, &numbers), Node::Text(format!(" {}", health.ci.why))]),
        row("Base", vec![Node::Link(releases.tree(&branch.upstream))]),
        row("Upstream", branch.source.as_deref().and_then(|source| releases.tree_of(source)).map(|link| vec![Node::Link(link)]).unwrap_or_else(none)),
        row("Status", [standing(branch, &health)].into_iter().chain(lag(branch, &health)).collect()),
        row("Patches", vec![Node::Text(branch.ahead.to_string())]),
    ];
    if !made.is_empty() {
        rows.push(row("Fixes", vec![fixes(releases, branch, &checked, inputs)]));
    }
    page.push(Node::Table(Table { look: TableLook::Plain, name: "facts".into(), head: vec![Head::text(""), Head::text("")], rows, ..Table::default() }));
    let mut said = Vec::new();
    // That there are none needs no line here, as each patch has its own below.
    // Nor that the files have different commits, which is said above.
    let said_above = |nodes: &View| matches!(&nodes[0], Node::Said { title: Some(title), .. } if *title == unlike.why);
    let lines = problems(releases, branch, &checked, inputs).into_iter().filter_map(|said| if let Node::Line(nodes) = said { Some(nodes) } else { None }).filter(|nodes| !said_above(nodes));
    for (at, nodes) in lines.enumerate() {
        if at > 0 {
            said.push(Node::Muted(" · ".into()));
        }
        said.extend(nodes);
    }
    if !said.is_empty() {
        page.push(Node::Line(said));
    }
    if branch.ahead as usize > branch.commits.len() {
        page.push(Node::problem(format!("The forge returned {} of {} patches.", branch.commits.len(), branch.ahead)));
    }
    // What is right of a patch is only as sure as the files that say so, and as whether the
    // patches can be given out.
    let given = |right: Node, by: &Mark, word: &str| if by.is > verdict::Is::Done { Node::Said { text: word.into(), title: Some(by.sentence()), state: by.is.going().unwrap_or_default() } } else { right };
    let messages = |right: Node| given(right, &inputs.patches.mark, inputs.patches.mark.is.word());
    let find = |placed: &Placed| releases.find(&placed.release).filter(|release| placed.at < release.advisories.len());
    let rows = checked
        .patches
        .iter()
        .enumerate()
        .map(|(at, (commit, is))| {
            let fixes = joined(commit.fixes.iter().filter_map(|placed| find(placed).map(|release| short(release, placed.at))).collect());
            let said = match is {
                Is::Fine => {
                    let fine = Node::Said { text: "fine".into(), title: None, state: Going::Good };
                    match &read.unusable {
                        Some(why) if read.known.is <= verdict::Is::Done => given(fine, why, "cannot be given out"),
                        _ => given(fine, &read.known, read.known.is.word()),
                    }
                }
                Is::Unsure => Node::Said { text: "maybe reverted".into(), title: Some(format!("{}.", checked.why[at])), state: Going::Warn },
                Is::OutOfOrder => Node::Said { text: "out of order".into(), title: Some("Not in release and advisory order".into()), state: Going::Bad },
                Is::Fold => {
                    let (into, why) = checked.fold(at).unwrap_or_default();
                    Node::Said { text: format!("fold into patch {}", into + 1), title: Some(format!("{why}.")), state: Going::Bad }
                }
                Is::NotWanted => Node::Said { text: "not wanted".into(), title: Some("This line does not need this fix".into()), state: Going::Bad },
                Is::Reverted => Node::Said { text: "reverted".into(), title: Some("A later patch reverts this fix".into()), state: Going::Bad },
                Is::Unknown if !commit.perhaps.is_empty() => Node::Said { text: "not known".into(), title: Some(format!("It may be part of the fix of {}: only some of the pull request's commits are here, or it names more than one advisory", commit.perhaps.iter().map(|placed| placed.ghsa.as_str()).collect::<Vec<_>>().join(", "))), state: Going::Warn },
                Is::Unknown => Node::Said { text: "extra".into(), title: Some("Belongs to no upcoming release".into()), state: Going::Bad },
            };
            // Nothing is fine about a patch that keeps a release from being ready or given out,
            // whatever it fixes.
            let against = verdict::against(releases, branch, &checked, at, inputs);
            let other = against.iter().find(|(text, _)| *text == verdict::ANOTHER).map(|(_, mark)| mark.why.clone());
            let against = against.into_iter().map(|(text, mark)| vec![Node::Said { text: text.into(), state: mark.is.going().unwrap_or_default(), title: Some(mark.why) }]);
            // Nor about one that someone has to look at. This is the one place that says why.
            let look = checked.looks(None).contains(&at).then(|| vec![Node::Said { text: "in the fix by its title only".into(), state: Going::Warn, title: Some("It names no advisory, and only its title says that it is part of the fix. Look at whether it is before it is folded into that".into()) }]);
            // Nor about the first of those to be folded into one.
            let folds = checked.folds(at).map(|(others, why)| {
                let others: Vec<String> = others.iter().map(|other| (other + 1).to_string()).collect();
                vec![Node::Said { text: format!("fold patch{} {} into this", if others.len() == 1 { "" } else { "es" }, others.join(" and ")), title: Some(format!("{why}.")), state: Going::Bad }]
            });
            let against: Vec<View> = folds.into_iter().chain(against).chain(look).collect();
            // That a file is not text is normal, so it is only noted.
            let binary = commit.binary.then(|| vec![Node::Muted("has a file that is not text".into())]);
            let said = joined((*is != Is::Fine || against.is_empty()).then(|| vec![said]).into_iter().chain(against).chain(binary).collect());
            // Whether a fix names its advisory, once the patches are known.
            let names = match commit.names {
                _ if commit.fixes.is_empty() => Node::Muted("–".into()),
                None => Node::Muted("unknown".into()),
                Some(names) if names.all() && other.is_some() => Node::Said { text: "and another".into(), title: other, state: Going::Bad },
                Some(names) if names.all() && commit.by_title => messages(Node::Said { text: "by its title only".into(), title: Some("It is part of the fix only by its title, which is that of one of the pull request's commits. Another commit of the fix names the advisory".into()), state: Going::Warn }),
                Some(names) if names.all() => messages(Node::Said { text: "yes".into(), title: Some("The commit message and the changelog name the advisory".into()), state: Going::Good }),
                Some(names) => Node::Said { text: if names.message { "not in changelog" } else if names.changelog == Some(false) { "neither" } else { "not in message" }.into(), title: Some(names.missing()), state: Going::Bad },
            };
            let described = match commit.described {
                None => Node::Muted("unknown".into()),
                Some(true) => messages(Node::Said { text: "yes".into(), title: Some("The commit message has a description".into()), state: Going::Good }),
                Some(false) => Node::Said { text: "no".into(), title: Some("The commit has no description".into()), state: Going::Bad },
            };
            vec![
                Cell::Of(vec![Node::Muted((at + 1).to_string())]),
                Cell::Of(vec![Node::Link(releases.commit(&commit.sha))]),
                Cell::Head(vec![Node::Text(commit.subject.clone())]),
                Cell::Of(fixes),
                Cell::Of(vec![names]),
                Cell::Of(vec![described]),
                Cell::Of(said),
            ]
        })
        .collect();
    page.push(Node::Table(Table {
        look: TableLook::Wide,
        name: "patches".into(),
        head: ["", "Commit", "Patch", "Fixes", "Named", "Described", "Status"].into_iter().map(Head::text).collect(),
        rows,
        empty: Some("No patches.".into()),
        ..Table::default()
    }));
    if !checked.missing.is_empty() {
        page.push(Node::Heading { text: "Missing".into(), tone: Tone::Plain, state: None, why: None, href: None });
        let rows = checked
            .missing
            .iter()
            .map(|(release, at)| {
                let pull = Release::pull_on(&release.advisories[*at], &branch.line);
                vec![
                    Cell::Head(short(release, *at)),
                    Cell::Of(pull.map(|number| vec![Node::Link(releases.pull(number)), state_of(branches, number)]).unwrap_or_else(|| vec![Node::Muted("no pull request".into())])),
                ]
            })
            .collect();
        page.push(Node::Table(Table { look: TableLook::Wide, name: "missing".into(), head: ["Advisory", "Pull request"].into_iter().map(Head::text).collect(), rows, ..Table::default() }));
    }
    page
}

/// A pull request's state as muted text, or empty text if it is unknown.
pub fn state_of(branches: &Branches, number: u64) -> Node {
    match branches.pulls.get(&number) {
        Some(pull) => Node::Muted(format!(" {}", pull.state)),
        None => Node::Muted(String::new()),
    }
}

/// A release's branches: where each advisory's fix sits on each of them, and what else they
/// carry. Each advisory has its number and, if the release's grid has that column, whether it is
/// complete, as the grid does.
pub fn of_release(releases: &Releases, release: &Release, inputs: &Evidence, verdict: &Verdict) -> Table {
    let mut head = vec![
        Head { number: true, name: "order".into(), ..Head::default() },
        Head { text: "Advisory".into(), name: "title".into(), ..Head::default() },
    ];
    let keys = releases::keys(release);
    let complete: Vec<_> = releases::chosen(releases, &keys).into_iter().filter(|(at, _)| keys[*at] == "ghsa").collect();
    let marks: Vec<Vec<&Mark>> = verdict.rows.iter().map(releases::marks).collect();
    head.extend(releases::heads(releases, release, &complete, &marks).into_iter().map(|heading| Head { name: "square".into(), ..heading }));
    // Each line's heading links to its branch's page, with a square for its health.
    head.extend(verdict.stacks.iter().map(branch_head));
    let mut rows: Vec<Vec<Cell>> = release
        .advisories
        .iter()
        .zip(&verdict.rows)
        .enumerate()
        .map(|(at, (entry, row))| {
            // The advisory by the end of its id, then its title, cut to fit by the stylesheet. Its
            // number is green once its fix is in place on every line and nothing of the advisory
            // has failed, even if something is still to come, like a CVE that is requested.
            let placed = !row.lines.is_empty() && row.lines.iter().all(|on| matches!(on.mark.is, verdict::Is::Done | verdict::Is::NotNeeded));
            let number = match row.advisory.whole.is.going() {
                Some(Going::Bad) => releases::number(at, &row.ready),
                _ if placed => Cell::Of(vec![Node::Said { text: (at + 1).to_string(), title: Some(row.ready.why.clone()), state: Going::Good }]),
                _ => releases::number(at, &row.ready),
            };
            let mut cells = vec![number, Cell::Head(releases::title(entry, inputs.advisory(&entry.ghsa).ok()))];
            if !complete.is_empty() {
                cells.push(releases::square(&row.advisory.whole, &format!("{} {}: GHSA", at + 1, entry.ghsa), Some(releases::page_of(entry))));
            }
            cells.extend(row.lines.iter().map(|on| {
                let said = |text: String| Node::Said { text, title: Some(on.mark.sentence()), state: on.mark.is.going().unwrap_or_default() };
                // Each patch of it, linked to its commit on the forge.
                let patches: View = on.at.iter().map(|(place, sha)| Node::Line(vec![said((place + 1).to_string()), Node::Text(" ".into()), Node::Link(releases.commit(sha))])).collect();
                Cell::Of(match on.mark.is {
                    _ if !patches.is_empty() => patches,
                    verdict::Is::NotNeeded => vec![Node::Muted(on.mark.why.clone())],
                    verdict::Is::NotDone => vec![said("missing".into())],
                    _ => vec![said("not known".into())],
                })
            }));
            cells
        })
        .collect();
    // One verdict per branch, last, under what it sums up: "matches" if it holds its base plus
    // the release's fixes in order and nothing else. Otherwise, what is wrong with it.
    let mut last = vec![Cell::Of(Vec::new()), Cell::Head(vec![Node::Text("Release target".into())])];
    if !complete.is_empty() {
        last.push(Cell::Of(Vec::new()));
    }
    last.extend(verdict.stacks.iter().map(|stack| {
        let said = |text: &str, mark: &Mark| Node::Line(vec![Node::Said { text: text.into(), title: Some(mark.sentence()), state: mark.is.going().unwrap_or_default() }]);
        Cell::Of(match stack.branch {
            Some(branch) if stack.wrong.is_empty() => {
                let all = format!("{} and the release's fixes, in order, and nothing else", branch.upstream);
                vec![Node::Said { text: "matches".into(), title: Some(stack.look.as_ref().map_or(all.clone(), |look| format!("{all}, but {}", look.but()))), state: stack.look.as_ref().map_or(Going::Good, |_| Going::Warn) }]
            }
            // All of the release's fixes are there as they should be, but not all are finished.
            Some(_) if stack.wrong.iter().all(|(text, _)| verdict::is_rework(text)) => stack.wrong.iter().map(|(text, mark)| said(&format!("all there, {text}"), mark)).collect(),
            _ => stack.wrong.iter().map(|(text, mark)| said(text, mark)).collect(),
        })
    }));
    rows.push(last);
    Table { look: TableLook::Wide, name: "release-branches".into(), head, rows, ..Table::default() }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::releases::Config;
    use crate::tests::FORGE;
    use crate::verdict::tests::fine;
    use serde_json::json;

    /// Today, in these.
    const TODAY: &str = "2099-01-10";

    #[test]
    fn why_a_fix_may_be_gone_names_each_patch_that_is_none() {
        let commits: Vec<Commit> = ["Fix a", "Other", "Fix b", "Another"].iter().map(|subject| Commit { subject: subject.to_string(), ..Commit::default() }).collect();
        let known = [vec![(0, 0)], vec![], vec![(0, 1)], vec![]];
        assert!(unsure(&commits, &known, 0).starts_with("Patches 2, “Other”, and 4, “Another”, are no fixes"));
        assert!(unsure(&commits, &known, 2).starts_with("Patch 4, “Another”, is no fix"));
    }

    pub const CONFIG: &str = r#"
pulls: acme/widget
sets:
- {name: fixes, branch: "fixes/{line}", upstream: "base/{line}", source: "example/widget:{line}"}
- {name: early, branch: "early/{line}", upstream: "fixes/{line}"}
releases:
- name: Next
  slug: next
  branches: ["1.2"]
  patches: {main: 90}
  advisories:
  - {ghsa: GHSA-aaaa-aaaa-aaaa, fix: 10, backports: {"1.2": 11}}
  - {ghsa: GHSA-2020-2020-2020, fix: 20, backports: {"1.2": 21}}
  - {ghsa: GHSA-3030-3030-3030, fix: 30, unaffected: ["1.2"]}
- name: Old
  slug: old
  released: 2099-01-01
  advisories:
  - {ghsa: GHSA-4040-4040-4040, fix: 40}
"#;

    pub fn releases() -> Releases {
        Releases::of_config(serde_yaml::from_str::<Config>(CONFIG).unwrap(), FORGE, "now").unwrap()
    }

    fn pull(number: u64, title: &str) -> FetchedPull {
        FetchedPull { number, title: title.into(), state: "open".into(), ..FetchedPull::default() }
    }

    fn commit(sha: &str, subject: &str) -> FetchedCommit {
        FetchedCommit { sha: sha.into(), subject: subject.into(), ids: None }
    }

    pub fn fetched() -> Fetched {
        let mut merged = pull(10, "widgets: parse long headers");
        merged.merged = true;
        merged.merge_sha = Some("a1a1a1a".into());
        Fetched {
            branches: ["fixes/main", "base/main", "fixes/1.2", "base/1.2"].map(String::from).to_vec(),
            compares: vec![
                Compared {
                    base: "base/main".into(),
                    head: "fixes/main".into(),
                    ahead: 4,
                    behind: 0,
                    commits: vec![commit("a1a1a1a", "Anything"), commit("c3c3c3c", "Third fix (#30)"), commit("b2b2b2b", "Second fix."), commit("d4d4d4d", "Something else")],
                    since: None,
                    ..Compared::default()
                },
                Compared {
                    base: "base/1.2".into(),
                    head: "fixes/1.2".into(),
                    ahead: 2,
                    behind: 3,
                    commits: vec![commit("e5e5e5e", "widgets: parse long headers"), commit("f6f6f6f", "third fix")],
                    since: Some("2099-01-02T00:00:00Z".into()),
                    ..Compared::default()
                },
            ],
            checks: vec![
                FetchedChecks { branch: "fixes/main".into(), state: Some("SUCCESS".into()), at: Some("2099-01-09T00:00:00Z".into()), sha: Some("d4d4d4d".into()) },
                FetchedChecks { branch: "fixes/1.2".into(), state: Some("success".into()), at: Some("2099-01-09T00:00:00Z".into()), sha: Some("F6F6F6F".into()) },
            ],
            sources: vec![
                FetchedSource { upstream: "base/main".into(), repo: "example/widget".into(), branch: "main".into(), behind: 0, since: None },
                FetchedSource { upstream: "base/1.2".into(), repo: "example/widget".into(), branch: "1.2".into(), behind: 1, since: Some("2099-01-08T00:00:00Z".into()) },
            ],
            pulls: vec![
                merged,
                pull(11, "[1.2] widgets: parse long headers"),
                FetchedPull { subjects: vec!["Second fix".into()], ..pull(20, "A fix") },
                pull(21, "[1.2] A fix"),
                pull(30, "Third fix"),
                pull(90, "Patches"),
            ],
        }
    }

    #[test]
    fn a_fix_is_found_by_its_advisory_when_the_releases_change() {
        let mut releases = releases();
        let branches = Branches::of_forge(&releases, fetched(), "now").unwrap();
        let of = |releases: &Releases| branches.clone().settled(releases).find("fixes/main").unwrap().commits[0].fixes.first().cloned();
        assert_eq!(of(&releases), Some(Placed { release: "next".into(), at: 0, ghsa: "GHSA-aaaa-aaaa-aaaa".into() }));
        // Its place in the release changes, then it is taken out of the release.
        let advisories = &mut releases.releases.iter_mut().find(|release| release.slug == "next").unwrap().advisories;
        advisories.swap(0, 1);
        assert_eq!(of(&releases).unwrap().at, 1);
        releases.releases.iter_mut().find(|release| release.slug == "next").unwrap().advisories.remove(1);
        assert_eq!(of(&releases), None);
    }

    #[test]
    fn a_release_out_of_order_is_flagged_on_the_branches_pages() {
        let mut releases = releases();
        let branches = Branches::default();
        let inputs = fine(TODAY, None, None);
        assert!(!format!("{:?}", overview(&releases, &branches, &inputs)).contains("Order the advisories"));
        let release = releases.releases.iter_mut().find(|release| release.name == "Next").unwrap();
        let fewer = Entry { ghsa: "GHSA-ffff-ffff-ffff".into(), unaffected: release.branches.clone(), backports: Default::default(), ..release.advisories[0].clone() };
        release.advisories.insert(0, fewer);
        let shown = overview(&releases, &branches, &inputs);
        let page = format!("{shown:?}");
        // It is the colour of the heading of the release that it is of, whose page says it.
        assert!(matches!(&shown[0], Node::Heading { text, state: Some(Going::Bad), why: Some(why), .. } if text == "Release: Next" && why.starts_with("Advisory 1 (GHSA-ffff-ffff-ffff)")) && page.matches("Order the advisories").count() == 1, "{page}");
    }

    #[test]
    fn a_line_s_heading_is_its_branch_s_health() {
        let releases = releases();
        let inputs = fine(TODAY, None, Some(Branches::of_forge(&releases, fetched(), "2099-01-10T00:00:00Z").unwrap()));
        let head = of(&releases, &inputs).head;
        // The release's branches table heads each line with a link to its branch's page. Main
        // passes CI, is rebased, and its upstream is up to date with what it follows.
        let main = &head[3];
        assert_eq!((main.text.as_str(), main.href.as_deref(), main.state), ("main", Some(href_of("fixes/main").as_str()), Some(Going::Good)));
        assert_eq!(main.title.as_deref(), Some("fixes/main: CI passed at 2099-01-09T00:00:00Z; rebased on base/main; base/main up to date with example/widget:main"));
        // 1.2 has been behind its upstream for 8 days, which is said first.
        assert_eq!(head[4].state, Some(Going::Bad));
        assert!(head[4].title.as_deref().is_some_and(|title| title.starts_with("fixes/1.2: 3 behind base/1.2, for 8 days; ") && title.contains("base/1.2 is 1 behind example/widget:1.2, for 2 days")), "{:?}", head[4]);
    }

    /// The branches table of the release still to come.
    fn of(releases: &Releases, inputs: &Evidence) -> Table {
        of_release(releases, &releases.releases[0], inputs, &verdict::of(releases, &releases.releases[0], inputs))
    }

    #[test]
    fn what_to_fetch_is_said() {
        assert_eq!(wants(&releases(), false), "compare base/main fixes/main\ncompare base/1.2 fixes/1.2\npull 10\npull 11\npull 20\npull 21\npull 30\npull 90\n");
        // With health, also the last CI run of each branch, and its upstream against its source.
        assert_eq!(wants(&releases(), true), "compare base/main fixes/main\nchecks fixes/main\nsource base/main example/widget main\ncompare base/1.2 fixes/1.2\nchecks fixes/1.2\nsource base/1.2 example/widget 1.2\npull 10\npull 11\npull 20\npull 21\npull 30\npull 90\n");
        assert_eq!(same("  Fix  the Thing. (#123)"), "fix the thing");
        assert_eq!(same("Fix (#12a)"), "fix (#12a)");
    }

    #[test]
    fn each_patch_is_matched_to_what_it_fixes() {
        let releases = releases();
        let branches = Branches::of_forge(&releases, fetched(), "now").unwrap();
        let main = branches.find("fixes/main").unwrap();
        let fixes = |branch: &Branch| branch.commits.iter().map(|commit| commit.fixes.first().map(|placed| placed.at)).collect::<Vec<_>>();
        // Matched by merge commit, by title, and by the subject of one of the pull's commits.
        assert_eq!(fixes(main), [Some(0), Some(2), Some(1), None]);
        // A backport matched by the fix's title, and a fix for an advisory this line skips.
        assert_eq!(fixes(branches.find("fixes/1.2").unwrap()), [Some(0), Some(2)]);
        assert_eq!(branches.pulls[&10].state, "merged");
        // One with more patches is to be folded, even when its first patch is in place.
        let several = Checked { patches: vec![(&main.commits[0], Is::Fine), (&main.commits[0], Is::Fold)], ..Checked::default() };
        let fixes = &main.commits[0].fixes[0];
        assert_eq!(several.fix_of(&fixes.release, fixes.at), Some((0, Is::Fold)));
        // Only unreleased releases are tracked.
        assert_eq!(branches.branches.len(), 2);
    }

    #[test]
    fn what_is_left_out_is_never_good_news() {
        // What was fetched, and what the file has, with one key taken out.
        let fetched = json!({
            "branches": ["fixes/main", "base/main"],
            "compares": [{"base": "base/main", "head": "fixes/main", "ahead": 1, "behind": 0, "commits": [{"sha": "a1a1a1a", "subject": "Fix it"}]}],
            "pulls": [{"number": 10, "title": "Fix it", "state": "open", "subjects": []}],
            "sources": [{"upstream": "base/main", "repo": "example/widget", "branch": "main", "behind": 0}],
            "checks": [{"branch": "fixes/main"}],
        });
        let file = json!(Branches::of_forge(&releases(), super::tests::fetched(), "now").unwrap());
        let reads = |of: &serde_json::Value| serde_json::from_value::<Fetched>(of.clone()).is_ok() || serde_json::from_value::<Branches>(of.clone()).is_ok_and(|read| !read.branches.is_empty());
        let without = |of: &serde_json::Value, place: &str, key: &str| {
            let mut of = of.clone();
            assert!(of.pointer_mut(place).unwrap().as_object_mut().unwrap().remove(key).is_some(), "{place} {key}");
            of
        };
        assert!(reads(&fetched) && reads(&file));
        for (place, keys) in [("/compares/0", &["base", "head", "ahead", "behind", "commits"][..]), ("/compares/0/commits/0", &["sha", "subject"]), ("/pulls/0", &["number", "title", "state", "subjects"]), ("/sources/0", &["upstream", "repo", "branch", "behind"]), ("/checks/0", &["branch"])] {
            for key in keys {
                assert!(!reads(&without(&fetched, place, key)), "{place} {key}");
            }
        }
        for (place, keys) in [("/branches/0", &["set", "line", "name", "upstream", "ahead", "behind", "commits"][..]), ("/branches/0/commits/0", &["sha", "subject", "fixes", "part", "perhaps"]), ("/pulls/10", &["state"])] {
            for key in keys {
                assert!(!reads(&without(&file, place, key)), "{place} {key}");
            }
        }
        // How the base stands can be left out of the file, and is then not known.
        let mut unknown = file.clone();
        unknown["branches"][0].as_object_mut().unwrap().remove("source_behind");
        let read: Branches = serde_json::from_value(unknown).unwrap();
        assert_eq!(verdict::health(&releases(), &read.branches[0], &fine(TODAY, None, Some(read.clone()))).source.unwrap().is, verdict::Is::Unknown);
    }

    #[test]
    fn a_sha_is_compared_by_seven_characters_at_least() {
        assert!(same_sha("a1a1a1a", "a1a1a1a1") && same_sha("a1a1a1a1", "a1a1a1a"));
        assert!(!same_sha("a1a1a1", "a1a1a1a1") && !same_sha("", "a1a1a1a1") && !same_sha("a1a1a1a", "a1a1a1b"));
    }

    #[test]
    fn a_ci_run_is_read_as_the_forge_says_it() {
        let read = |state: &str, sha: &str| {
            let mut fetched = fetched();
            (fetched.checks[0].state, fetched.checks[0].sha) = (Some(state.into()), Some(sha.into()));
            let branch = Branches::of_forge(&releases(), fetched, "now").unwrap().branches.remove(0);
            (branch.checks, branch.checked)
        };
        for (state, is) in [("SUCCESS", Some("success")), ("failure", Some("failure")), ("error", Some("failure")), ("CANCELLED", Some("failure")), ("timed_out", Some("failure")), ("in_progress", None), ("", None)] {
            assert_eq!(read(state, "D4D4D4D"), (is.map(String::from), Some("d4d4d4d".into())), "{state}");
        }
        for sha in ["", "d4d4d4", "not a sha"] {
            assert_eq!(read("success", sha).1, None, "{sha}");
        }
    }

    #[test]
    fn what_was_not_fetched_fails() {
        let releases = releases();
        let mut fetched = fetched();
        fetched.pulls.pop();
        assert_eq!(Branches::of_forge(&releases, fetched, "now").unwrap_err(), "pull request 6 of the 6 that --wants lists was not fetched");
        let mut fetched = super::tests::fetched();
        fetched.compares.pop();
        assert_eq!(Branches::of_forge(&releases, fetched, "now").unwrap_err(), "comparison 2 of the 2 that --wants lists was not fetched");
        assert_eq!(Branches::of_forge(&releases, Fetched { pulls: super::tests::fetched().pulls, ..Fetched::default() }, "now").unwrap_err(), "no branches were fetched");
        // A missing branch is reported as missing.
        let mut fetched = super::tests::fetched();
        fetched.branches.retain(|branch| branch != "base/1.2");
        let branches = Branches::of_forge(&releases, fetched, "now").unwrap();
        assert_eq!(branches.find("fixes/1.2").unwrap().missing.as_deref(), Some("base/1.2"));
    }

    /// A made-up `git format-patch` text: its message, then a diff of each file with its added
    /// lines.
    fn patch(sha: &str, message: &str, files: &[(&str, &str)]) -> crate::patchset::Patch {
        let diffs: String = files.iter().map(|(file, added)| format!("diff --git a/{file} b/{file}\n--- a/{file}\n+++ b/{file}\n@@ -1 +1,2 @@\n-old line naming GHSA-2020-2020-2020\n+{added}\n")).collect();
        let text = format!("From {sha:0<40} Mon Sep 17 00:00:00 2001\nFrom: Someone <someone@example.org>\nSubject: [PATCH] {message}\n---\n 1 file changed\n\n{diffs}--\n2.45.0\n");
        crate::patchset::Patch { name: "0001.patch".into(), text }
    }

    /// What was fetched, with main's first patch there by its title and not as the merge commit.
    fn rebased() -> Fetched {
        let mut fetched = fetched();
        fetched.pulls[0].merge_sha = None;
        fetched.compares[0].commits[0].subject = fetched.pulls[0].title.clone();
        fetched
    }

    /// The releases, and the branches with these commits on main, each with its title and ids: in
    /// place of the one with its sha, or else after the others.
    fn by_ids(commits: &[(&str, &str, &[&str])]) -> (Releases, Branches) {
        let releases = releases();
        let mut fetched = rebased();
        for (sha, subject, ids) in commits {
            let of = &mut fetched.compares[0].commits;
            let at = of.iter().position(|commit| commit.sha == *sha).unwrap_or(of.len());
            if at == of.len() {
                of.push(FetchedCommit::default());
            }
            of[at] = FetchedCommit { ids: Some(ids.iter().map(|id| id.to_string()).collect()), ..commit(sha, subject) };
        }
        let compared = &mut fetched.compares[0];
        (compared.ahead, compared.tip) = (compared.commits.len() as u64, None);
        let branches = Branches::of_forge(&releases, fetched, "now").unwrap();
        // What is kept is what the file has.
        let branches: Branches = serde_json::from_str(&serde_json::to_string(&branches).unwrap()).unwrap();
        (releases, branches)
    }

    #[test]
    fn a_commit_is_the_fix_of_the_advisory_that_its_message_names() {
        const FIRST: &str = "GHSA-aaaa-aaaa-aaaa";
        const SECOND: &str = "GHSA-2020-2020-2020";
        let advisories = crate::Advisories { advisories: vec![crate::Advisory { id: SECOND.into(), cve: Some("CVE-2099-1234".into()), ..crate::Advisory::default() }], ..crate::Advisories::default() };
        // What each commit of main is the fix of, may be of, and how it stands.
        let is = |commits: &[(&str, &str, &[&str])], patches: Option<&crate::patchset::Patches>| {
            let (releases, branches) = by_ids(commits);
            let branches = branches.settled(&releases).by_ids(&releases, Some(&advisories), patches);
            let main = branches.find("fixes/main").unwrap();
            let of = |placed: &[Placed]| placed.iter().map(|placed| placed.ghsa.clone()).collect::<Vec<_>>().join(" ");
            check(&releases, main).patches.iter().map(|(commit, is)| (of(&commit.fixes), of(&commit.perhaps), *is)).collect::<Vec<_>>()
        };
        let row = |fixes: &str, perhaps: &str, is: Is| (fixes.to_string(), perhaps.to_string(), is);
        let before = is(&[], None);
        assert_eq!(before[0], row(FIRST, "", Is::Unsure));
        let first = "a1a1a1a";
        // Under another title: by its id in any case, and by nothing else that is in the list.
        for ids in [&[FIRST][..], &["ghsa-AAAA-aaaa-aaaa", "Some text"], &[FIRST, "GHSA-zzzz-zzzz-zzzz", "CVE-2099-9999"]] {
            assert_eq!(is(&[(first, "Another title", ids)], None), before, "{ids:?}");
        }
        let (_, kept) = by_ids(&[(first, "Another title", &["Some ghsa-AAAA-aaaa-aaaa", FIRST, "CVE-2099-1234"])]);
        assert_eq!(kept.branches[0].commits[0].ids.as_deref().unwrap(), [FIRST, "CVE-2099-1234"]);
        // With no id, or only that of an advisory of no release, it is by its title as before.
        for ids in [&[][..], &["GHSA-zzzz-zzzz-zzzz"]] {
            assert_eq!(is(&[(first, "Another title", ids)], None)[0], row("", "", Is::Unknown));
            assert_eq!(is(&[(first, "widgets: parse long headers", ids)], None)[0], before[0]);
        }
        // By a CVE that the advisories have.
        let second = "b2b2b2b";
        let of_second = before.iter().find(|of| of.0 == SECOND).unwrap().clone();
        assert!(is(&[(second, "Another title", &["cve-2099-1234"])], None).contains(&of_second));
        // It names another than its title is of: it is the fix of what it names.
        assert_eq!(is(&[(first, "widgets: parse long headers", &[SECOND])], None)[0].0, SECOND);
        assert_eq!(is(&[(first, "widgets: parse long headers", &[SECOND, FIRST])], None)[0], before[0]);
        // So it is if it is the merge commit of the pull request of another.
        let mut merged = super::tests::fetched();
        merged.compares[0].commits[0].ids = Some(vec![SECOND.into()]);
        let merged = Branches::of_forge(&super::tests::releases(), merged, "now").unwrap();
        assert_eq!(merged.branches[0].commits[0].fixes[0].ghsa, FIRST);
        assert_eq!(merged.by_ids(&super::tests::releases(), None, None).branches[0].commits[0].fixes[0].ghsa, SECOND);
        // One of a release that is not made for the line says nothing there.
        let mut later = super::tests::releases();
        later.releases.push(Release { name: "Later".into(), slug: "later".into(), set: later.releases[0].set.clone(), advisories: vec![Entry { ghsa: "GHSA-zzzz-zzzz-zzzz".into(), ..Entry::default() }], ..Release::default() });
        let mut on = rebased();
        on.compares[0].commits[0].ids = Some(vec!["GHSA-zzzz-zzzz-zzzz".into()]);
        on.compares[1].commits[0].ids = Some(vec!["GHSA-zzzz-zzzz-zzzz".into()]);
        let on = Branches::of_forge(&later, on, "now").unwrap().by_ids(&later, None, None);
        assert_eq!([0, 1].map(|at| on.branches[at].commits[0].fixes[0].ghsa.as_str()), ["GHSA-zzzz-zzzz-zzzz", FIRST]);
        // Several, and nothing to tell which.
        assert_eq!(is(&[(first, "Another title", &[FIRST, SECOND])], None)[0].2, Is::Unknown);
        assert_eq!(is(&[(first, "Another title", &[SECOND, FIRST])], None)[0].1.split(' ').count(), 2);
        // After the fix: more of it, or it again by its title. A revert quotes it.
        let last = |title: &str| is(&[("e5e5e5e", title, &[FIRST])], None).pop().unwrap();
        assert_eq!(last("More of it"), row(FIRST, "", Is::Fold));
        assert_eq!(last("widgets: parse long headers"), row(FIRST, "", Is::Fold));
        assert_eq!(last("Revert \"widgets: parse long headers\""), row("", "", Is::Unknown));
        // One of something else can be a fix.
        assert_eq!(last("Revert \"An old thing\""), row(FIRST, "", Is::Fold));
        // From the patch, if the ids were not fetched and it is of the same commit.
        let patches = |sha: &str, body: &str| crate::patchset::Patches { lines: vec![crate::patchset::Line { patches: vec![patch(sha, &format!("Another title\n\n{body}"), &[])], ..Default::default() }], ..Default::default() };
        let mut fetched = rebased();
        fetched.compares[0].commits[0].subject = "Another title".into();
        let releases = releases();
        let old = Branches::of_forge(&releases, fetched, "now").unwrap();
        for (patches, fixes) in [(Some(patches(first, "Fixes GHSA-aaaa-aaaa-aaaa")), true), (Some(patches("f0f0f0f", "Fixes GHSA-aaaa-aaaa-aaaa")), false), (Some(patches(first, "This reverts commit 0123456.\n\nFixes GHSA-aaaa-aaaa-aaaa")), true), (None, false)] {
            let known = old.clone().by_ids(&releases, None, patches.as_ref());
            assert_eq!(!known.find("fixes/main").unwrap().commits[0].fixes.is_empty(), fixes, "{patches:?}");
        }
    }

    #[test]
    fn a_commit_that_names_an_advisory_is_not_the_rest_of_its_pull_request() {
        let releases = releases();
        let third = "GHSA-3030-3030-3030";
        // Its pull request has two commits. Neither has its title.
        let of = |commits: &[(&str, &str)]| {
            let mut fetched = fetched();
            fetched.pulls.iter_mut().find(|pull| pull.number == 30).unwrap().subjects = vec!["One".into(), "Two".into()];
            let compared = &mut fetched.compares[0];
            compared.commits = commits.iter().enumerate().map(|(at, (subject, id))| FetchedCommit { ids: Some(vec![id.to_string()]), ..commit(&at.to_string().repeat(40), subject) }).collect();
            (compared.ahead, compared.tip) = (commits.len() as u64, None);
            let branches = Branches::of_forge(&releases, fetched, "now").unwrap().by_ids(&releases, None, None);
            check(&releases, branches.find("fixes/main").unwrap()).patches.iter().map(|(commit, is)| (commit.fixes.len(), commit.perhaps.len(), *is)).collect::<Vec<_>>()
        };
        assert_eq!(of(&[("One", third), ("Two", "")]), [(1, 0, Is::Fine), (1, 0, Is::Fold)]);
        // One of them alone, whatever it names, may not be all of it.
        assert_eq!(of(&[("One", third)]), [(0, 1, Is::Unknown)]);
        assert_eq!(of(&[("Other", third), ("Two", "")]), [(0, 1, Is::Unknown), (0, 1, Is::Unknown)]);
        // All of it, as one under another title.
        assert_eq!(of(&[("Other", third)]), [(1, 0, Is::Fine)]);
        // More that names it is part of its fix too, after or before the others.
        assert_eq!(of(&[("One", third), ("Two", third), ("Other", third)]), [(1, 0, Is::Fine), (1, 0, Is::Fold), (1, 0, Is::Fold)]);
        assert_eq!(of(&[("Other", third), ("One", third), ("Two", third)]), [(1, 0, Is::Fine), (1, 0, Is::Fold), (1, 0, Is::Fold)]);
    }

    #[test]
    fn a_fix_must_name_its_advisory_in_its_message_and_the_changelog() {
        let mut releases = releases();
        releases.changelog = vec!["changelogs/current.yaml".into(), "changelogs/current".into()];
        let branches = Branches::of_forge(&releases, fetched(), "now").unwrap();
        let patches = crate::patchset::Patches {
            lines: vec![crate::patchset::Line {
                patches: vec![
                    // Named in both, the message by a link to the advisory.
                    patch("a1a1a1a", "widgets: parse long headers\n\nFixes https://forge.example/acme/widget/security/advisories/GHSA-aaaa-aaaa-aaaa", &[("changelogs/current.yaml", "- GHSA-aaaa-aaaa-aaaa")]),
                    // Named in the message, but only in another file and a removed changelog line.
                    patch("c3c3c3c", "Third fix\n\nGHSA-3030-3030-3030", &[("source/widget.cc", "// GHSA-3030-3030-3030"), ("changelogs/current.yaml", "- a fix")]),
                    // Named by its CVE, in a file under a changelog directory.
                    patch("b2b2b2b", "Second fix\n\nCVE-2099-1234", &[("changelogs/current/bug_fixes/widget.yaml", "- CVE-2099-1234")]),
                ],
                ..crate::patchset::Line::default()
            }],
            ..crate::patchset::Patches::default()
        };
        let advisories = crate::Advisories { advisories: vec![crate::Advisory { id: "GHSA-2020-2020-2020".into(), cve: Some("CVE-2099-1234".into()), ..crate::Advisory::default() }], ..crate::Advisories::default() };
        let named = with_messages(branches, &releases, &patches, Some(&advisories));
        let main = named.find("fixes/main").unwrap();
        let names: Vec<_> = main.commits.iter().map(|commit| commit.names).collect();
        let both = Names { message: true, changelog: Some(true) };
        assert_eq!(names, [Some(both), Some(Names { message: true, changelog: Some(false) }), Some(both), None]);
        // None of them says anything else. The last has no patch, so that is not known of it.
        assert_eq!(main.commits.iter().map(|commit| commit.described).collect::<Vec<_>>(), [Some(false), Some(false), Some(false), None]);
        // The branch counts it as a problem, and says where on its page and on the release's.
        let checked = check(&releases, main);
        let inputs = fine(TODAY, Some(advisories.clone()), Some(named.clone()));
        assert!(format!("{:?}", problems(&releases, main, &checked, &inputs)).contains("1 unnamed"));
        let page = format!("{:?}", branch(&releases, &named, &inputs, "fixes/main"));
        assert!(page.contains("\"not in changelog\"") && page.contains("The advisory is not named in the changelog"), "{page}");
        assert!(page.contains("3 not described") && page.matches("text: \"no\", title: Some(\"The commit has no description\")").count() == 3 && page.contains("1 not read"), "{page}");
        let shown = format!("{:?}", of(&releases, &inputs));
        assert!(shown.contains("The advisory is not named in the changelog."), "{shown}");
        // Without a changelog, only the message counts.
        releases.changelog = Vec::new();
        let named = with_messages(Branches::of_forge(&releases, fetched(), "now").unwrap(), &releases, &patches, Some(&advisories));
        assert_eq!(named.find("fixes/main").unwrap().commits[1].names, Some(Names { message: true, changelog: None }));
    }

    #[test]
    fn a_commit_that_rides_along_in_a_fix_pull_request_is_not_the_fix() {
        let releases = releases();
        let mut fetched = fetched();
        // The pull request for the third fix also carries a commit that is not the fix. Its
        // title matches a commit on the branch, so its other subjects are not used.
        fetched.pulls.iter_mut().find(|pull| pull.number == 30).unwrap().subjects = vec!["Stray".into(), "Third fix".into()];
        fetched.compares[0].commits.insert(0, commit("0a0a0a0", "Stray"));
        fetched.compares[0].ahead += 1;
        let branches = Branches::of_forge(&releases, fetched, "now").unwrap();
        let main = branches.find("fixes/main").unwrap();
        assert_eq!((main.commits[0].subject.as_str(), main.commits[0].fixes.is_empty(), !main.commits[2].fixes.is_empty()), ("Stray", true, true));
        // A fix that nothing on the branch matches by merge commit or title is still found by
        // the subject of one of its pull request's commits.
        assert!(main.commits.iter().any(|commit| commit.subject == "Second fix." && !commit.fixes.is_empty()));
    }

    #[test]
    fn a_branch_is_checked_for_what_is_missing_out_of_order_or_unknown() {
        let releases = releases();
        let branches = Branches::of_forge(&releases, fetched(), "now").unwrap();
        let main = check(&releases, branches.find("fixes/main").unwrap());
        assert_eq!(main.patches.iter().map(|(_, is)| *is).collect::<Vec<_>>(), [Is::Unsure, Is::OutOfOrder, Is::Unsure, Is::Unknown]);
        assert_eq!((main.wanted, main.missing.len()), (3, 0));
        let older = check(&releases, branches.find("fixes/1.2").unwrap());
        assert_eq!(older.patches.iter().map(|(_, is)| *is).collect::<Vec<_>>(), [Is::Fine, Is::NotWanted]);
        assert_eq!((older.wanted, older.missing.iter().map(|(_, at)| *at).collect::<Vec<_>>()), (2, vec![1]));
    }

    #[test]
    fn the_branches_are_shown() {
        let releases = releases();
        let branches = Branches::of_forge(&releases, fetched(), "now").unwrap();
        let inputs = fine(TODAY, None, Some(branches.clone()));
        let overview = overview(&releases, &branches, &inputs);
        assert!(matches!(&overview[0], Node::Heading { text, href: Some(href), .. } if text == "Release: Next" && href.starts_with("#/security?release=")), "{:?}", overview[0]);
        let shown = format!("{overview:?}");
        assert!(shown.contains("3 behind") && shown.contains("1 missing") && shown.contains("1 out of order") && shown.contains("#/security?branch=fixes/1.2"), "{shown}");
        // What each base follows links to it on the forge.
        assert!(format!("{:?}", overview[1]).contains("/example/widget/tree/main"), "{:?}", overview[1]);
        // Each branch's base links to it on the forge.
        assert!(format!("{:?}", overview[1]).contains("/tree/base/main"), "{:?}", overview[1]);
        // Then its CI state, from the last run on it, linked to the pull request's checks.
        let Node::Table(first) = &overview[1] else { panic!() };
        assert_eq!((first.head[0].text.as_str(), first.head[1].text.as_str()), ("PR", "CI"));
        assert!(format!("{:?}", first.rows[0][1]).contains("went: Passed") && format!("{:?}", first.rows[0][1]).contains("/pull/90/checks"), "{:?}", first.rows[0][1]);
        // A line with no patches pull request written says so.
        assert!(format!("{:?}", first.rows[1][0]).contains("No patches pull request is written for 1.2"), "{:?}", first.rows[1][0]);
        // Each branch opens with an icon linking to its patches pull request.
        let Node::Table(table) = &overview[1] else { panic!("{overview:?}") };
        assert!(format!("{:?}", table.rows[0][0]).contains("/pull/90") && format!("{:?}", table.rows[0][0]).contains("look: Beside"), "{:?}", table.rows[0][0]);
        // Without an upcoming release, the branches' fixes and problems mean nothing.
        let mut done = releases.clone();
        done.releases.iter_mut().for_each(|release| release.released = Some("2099-01-01".into()));
        let shown = super::overview(&done, &branches, &inputs);
        let Node::Table(table) = &shown[1] else { panic!() };
        assert_eq!((&shown[0], format!("{:?}", table.rows[0][7])), (&Node::Heading { text: "Release: none".into(), tone: Tone::Plain, state: None, why: None, href: None }, "Of([Muted(\"–\")])".to_string()));
        let page = branch(&releases, &branches, &inputs, "fixes/main");
        // What is known of it is a table, as on a release page, from the branch to its fixes.
        let Node::Table(facts) = &page[0] else { panic!("{:?}", page[0]) };
        let names: Vec<String> = facts.rows.iter().map(|row| format!("{:?}", row[0])).collect();
        assert_eq!(names.len(), 9, "{names:?}");
        let facts = format!("{:?}", facts.rows);
        assert!(facts.contains("/tree/fixes/main") && facts.contains("/pull/90") && facts.contains("1 of 3") && facts.contains("CI passed at 2099-01-09"), "{facts}");
        let missing = format!("{:?}", branch(&releases, &branches, &inputs, "fixes/1.2"));
        assert!(missing.contains("Missing") && missing.contains("pull/21"), "{missing}");
        assert_eq!(branch(&releases, &branches, &inputs, "nope")[0], Node::problem("No upcoming release has a branch called nope."));
        let table = of(&releases, &inputs);
        // Rows: each advisory, then the release target, which counts the extras.
        assert_eq!(table.rows.len(), 4);
        assert!(format!("{:?}", table.rows.last()).contains("Release target"));
        let rows = format!("{:?}", table.rows);
        assert!(rows.contains("1 out of order") && rows.contains("1 extra") && rows.contains("not affected") && rows.contains("missing"), "{rows}");
        assert!(!rows.contains("not a fix this line wants"), "{rows}");
        // A fix after a patch the line does not want is red, with why.
        let mut placeholder = fetched();
        placeholder.compares[0].commits.insert(0, commit("0f0f0f0", "Placeholder"));
        placeholder.compares[0].ahead += 1;
        let shifted = Branches::of_forge(&releases, placeholder, "now").unwrap();
        let table = of(&releases, &fine(TODAY, None, Some(shifted)));
        let first = format!("{:?}", table.rows[0]);
        assert!(first.contains("patch 2 of fixes/main, after 1 patch that is not a fix this line wants") && first.contains("state: Bad"), "{first}");
    }
}
