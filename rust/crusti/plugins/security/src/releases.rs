//! Security releases. Each release is a patch release with a name, a slug for its URL, and a
//! target date. It lists the advisories it fixes, the pull requests that fix each one on the main
//! branch and backport it to each released branch, the progress of each fix, and the advisories
//! dropped from it with the reasons.
//!
//! People write releases by hand in YAML (`Config`). `security releases` checks them and writes
//! the file the plugin reads (`Releases`). The plugin lists the releases and gives each one its
//! own page. The page joins the release with the advisories and shows what each advisory still
//! needs before it can be released.
//!
//! A release names unpublished advisories, so the releases file is under embargo, like a file of
//! unpublished advisories. Serve it only where nobody else can read it.
//!
//! The pull request numbers are kept so their state can be fetched from the forge. Whether a fix
//! was merged or is on a branch comes from the branches. Only a release with no branch set goes by
//! the dates written by hand. `verdict` says whether a release is done, and this shows it.

use super::branches;
use super::inputs::Input;
use super::linked::Linked;
use super::verdict::{self, Evidence, Is, Mark, Row, Verdict};
use super::{Advisory, Check, State, is_ghsa, is_repo, plain, views};
use crusti_sdk::model::{Files, Kind, Named};
use crusti_sdk::route;
use crusti_sdk::view::{Cell, Dot, Head, Link, Marked, Node, State as Going, Table, TableLook, Tone, View, Went};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The kind for the releases. They are all in one file.
pub const RELEASES: Kind = Kind("security/releases");
/// Where the releases file is in the site's data.
pub const RELEASES_FILES: Files = Files { at: "security/releases", named: Named::One };

/// The schema version of the file. It changes when the file's format changes.
pub const SCHEMA: u32 = 2;

/// The maximum length, in characters, of a release name, a slug, or a branch name.
const NAME: usize = 60;
/// The maximum length, in characters, of a title, an impact, a note, or a reason for dropping.
const TEXT: usize = 300;
/// The name of the main branch. It is also the main branch's key in `Release::patches`.
pub const MAIN: &str = "main";

/// The longest an embargo can be, in days.
pub const MAX_EMBARGO: u32 = 365;

/// The most `fresh_days` can be.
const MAX_FRESH: u32 = 30;

/// The releases as written by hand.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// The repository the pull requests belong to, as `<owner>/<name>`.
    pub pulls: String,
    /// The branch sets that releases are made from. For each released line, a set has a patch
    /// branch on top of an upstream branch.
    pub sets: Vec<Set>,
    pub releases: Vec<Release>,
    /// Advisories that will not be in any release, each with the reason.
    pub not_included: Vec<NotIncluded>,
    /// The checks for each advisory in a release, in order. Each check is a column of the
    /// release's grid. If empty, `Column::defaults` is used.
    pub checks: Vec<Written>,
    /// How many days before a release the embargo starts, unless the release sets its own.
    /// If unset, only releases that set their own have an embargo.
    pub embargo_days: Option<u32>,
    /// The embargo email's recipients and templates (`email::Settings`).
    pub email: Option<crate::email::Settings>,
    /// The patch set's name and READMEs (`patchset::Settings`).
    pub patch_set: Option<crate::patchset::Settings>,
    /// Labels that pass every check of an accepted advisory, whatever it still lacks.
    #[serde(rename = "override")]
    pub overrides: Vec<String>,
    /// Labels that say a review found issues in a fix, even one that has landed.
    pub review_issues: Vec<String>,
    /// The changelog: files or directories, from the top of the repository. When it is set,
    /// each fix's commit must name its advisory in the lines it adds to a file that is one of
    /// these or under one, as well as in its message.
    pub changelog: Vec<String>,
    /// After how many days a file is too old, so that nothing is done by it. Two if unset.
    pub fresh_days: Option<u32>,
}

/// A check as written: either just its name, or a full column.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Written {
    Name(String),
    Column(Column),
}

/// A column of a release's grid: the check, its heading, and the labels that sign it off when
/// it needs signing off after it passes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Column {
    /// One of `Column::KNOWN`. `lines` gives one column per line the release is made for.
    pub check: String,
    /// The heading, if different from the check name.
    pub title: Option<String>,
    /// Labels on the advisory (`security/advisory`). Any one of them signs the check off. Until
    /// one is present, a passing check shows as in progress. If empty, the check is done as soon
    /// as it passes.
    pub signed: Vec<String>,
}

impl Column {
    /// The checks: on the advisory, on its fix, and on each line's branch.
    pub const KNOWN: [&'static str; 11] = ["ghsa", "severity", "cve", "score", "description", "weakness", "versions", "credits", "fix", "review", "lines"];
    /// The checks that can be signed off: the advisory fields people write by hand.
    pub const SIGNABLE: [&'static str; 6] = ["severity", "score", "description", "weakness", "versions", "credits"];

    fn named(check: &str, signed: &[&str]) -> Column {
        Column { check: check.into(), title: None, signed: signed.iter().map(|label| label.to_string()).collect() }
    }

    /// The columns when none are written: the advisory's own checks, then its pipeline: the
    /// advisory complete with its CVE, the fix, its review, then each line, with the backports
    /// between main and the branches.
    pub fn defaults() -> Vec<Column> {
        ["score", "description", "weakness", "versions", "credits", "cve", "ghsa", "fix", "review", "lines"].iter().map(|check| Column::named(check, &[])).collect()
    }

    /// Checks the written columns. Each check must be known and appear once. Only signable
    /// checks may have labels, and each label must be a valid label name.
    pub fn checked(written: Vec<Written>) -> Result<Vec<Column>, String> {
        if written.is_empty() {
            return Ok(Column::defaults());
        }
        let mut columns: Vec<Column> = Vec::new();
        for (at, written) in (1..).zip(written) {
            let column = match written {
                Written::Name(check) => Column { check, ..Column::default() },
                Written::Column(column) => column,
            };
            if !Column::KNOWN.contains(&column.check.as_str()) {
                return Err(format!("check {at} is not known: use one of {}", Column::KNOWN.join(", ")));
            }
            if columns.iter().any(|other| other.check == column.check) {
                return Err(format!("check {at} is the same as one before it"));
            }
            if !column.signed.is_empty() && !Column::SIGNABLE.contains(&column.check.as_str()) {
                return Err(format!("check {at} cannot be signed off; only {} can", Column::SIGNABLE.join(", ")));
            }
            if column.signed.iter().any(|label| !crusti_sdk::labels::is_name(label)) {
                return Err(format!("check {at} has a label that is not lower case letters, digits, - and :"));
            }
            columns.push(Column { title: text(column.title), ..column });
        }
        Ok(columns)
    }
}

/// An advisory that will not be in any release.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NotIncluded {
    pub ghsa: String,
    pub note: Option<String>,
}

/// A set of patch branches. For each released line (`main` or a release branch), it names the
/// branch the patches are on and the upstream branch under it. Both are templates with `{line}`
/// where the line goes, such as `fixes/{line}` on `base/{line}`. One set's upstream can be
/// another set's branches, so patches can stack.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Set {
    pub name: String,
    pub branch: String,
    pub upstream: String,
    /// Where the upstream itself comes from, as `owner/repo:branch` with `{line}` in the branch,
    /// if it follows a branch of another repository. A patch branch is healthy only while its
    /// upstream is up to date with this.
    pub source: Option<String>,
    /// The branch of the source repository for lines that do not follow its template, by line,
    /// such as `{main: main}` when the template is `release/v{line}`.
    pub sources: BTreeMap<String, String>,
}

impl Set {
    /// Its patch branch for a line.
    pub fn branch(&self, line: &str) -> String {
        self.branch.replace(LINE, line)
    }

    /// The upstream branch under its patch branch for a line.
    pub fn upstream(&self, line: &str) -> String {
        self.upstream.replace(LINE, line)
    }

    /// The repository and branch its upstream follows for a line, if any.
    pub fn source(&self, line: &str) -> Option<(String, String)> {
        let (repo, branch) = self.source.as_deref()?.split_once(':')?;
        Some((repo.to_string(), self.sources.get(line).cloned().unwrap_or_else(|| branch.replace(LINE, line))))
    }

    fn checked(self, what: &str) -> Result<Set, String> {
        if !is_slug(&self.name) {
            return Err(format!("{what}: the name must use only lower case letters, digits and -"));
        }
        for (called, template) in [("branch", &self.branch), ("upstream", &self.upstream)] {
            if template.matches(LINE).count() != 1 || !is_branch(&template.replace(LINE, "1.0")) {
                return Err(format!("{what}: {called} must be a branch name with {LINE} in it exactly once"));
            }
        }
        if self.branch == self.upstream {
            return Err(format!("{what} is its own upstream"));
        }
        if let Some(source) = &self.source {
            let fine = source.split_once(':').is_some_and(|(repo, branch)| is_repo(repo) && branch.matches(LINE).count() == 1 && is_branch(&branch.replace(LINE, "1.0")));
            if !fine {
                return Err(format!("{what}: source must be owner/repo:branch with {LINE} in the branch exactly once"));
            }
        }
        if !self.sources.is_empty() && self.source.is_none() {
            return Err(format!("{what}: sources names branches of a source it does not have"));
        }
        if self.sources.values().any(|branch| !is_branch(branch)) {
            return Err(format!("{what}: sources has what is not a branch name"));
        }
        Ok(self)
    }
}

/// The placeholder for the line in a set's branch templates.
pub const LINE: &str = "{line}";

/// A security release.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Release {
    pub name: String,
    /// The branch set it is made from. Defaults to the first set.
    pub set: Option<String>,
    /// Its name in the page URL: lower case letters, digits and `-`.
    pub slug: String,
    /// The expected release date, as `YYYY-MM-DD`.
    pub target: Option<String>,
    /// The date it was released, as `YYYY-MM-DD`. Released ones are listed after the rest.
    pub released: Option<String>,
    /// The branches it is released on, besides main. Each fix is backported to every one of
    /// them unless the entry marks the branch unaffected.
    pub branches: Vec<String>,
    /// The pull request that collects the release's patches, per branch. Main is `main`.
    pub patches: BTreeMap<String, u64>,
    pub note: Option<String>,
    pub advisories: Vec<Entry>,
    /// Advisories that were planned for it and then removed.
    pub dropped: Vec<Dropped>,
    /// Advisories that may yet join it, each with a note.
    pub candidates: Vec<Dropped>,
    /// Other dates for the calendar, such as when distributors are told or when the patches
    /// freeze.
    pub dates: Vec<Dated>,
    /// How many days before the target its embargo starts, overriding the site default. 0 means
    /// no embargo.
    pub embargo_days: Option<u32>,
    /// Each notice of it sent under embargo, first to last: the first, and any revised. Left out of
    /// the file when there is none, so a site that does not know of it can still read the file.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notified: Vec<Notice>,
    /// Who leads the fixes, by their forge login.
    pub fix_lead: Option<String>,
    /// Who manages the release, by their forge login.
    pub release_manager: Option<String>,
    /// What is wrong in the release as written that leaves an entry out, such as a fix listed
    /// with no advisory. The release is still shown, with these flagged. Written by the
    /// command: any written in the config are replaced.
    pub problems: Vec<String>,
}

/// A day in words, with its year, as the releases that are out stay listed for years.
pub fn day(day: &str) -> String {
    let year = day.get(..4).filter(|_| crusti_sdk::model::is_day(day));
    [Some(crusti_sdk::model::short_day(day).as_str()), year].into_iter().flatten().collect::<Vec<_>>().join(" ")
}

/// Who leads the fixes and manages the release, when its embargo starts, and when it is
/// released, as a small table of two columns.
pub fn facts(releases: &Releases, release: &Release, today: &str) -> Table {
    let who = |login: &Option<String>| match login.as_deref().map(str::trim).filter(|login| super::is_login(login)) {
        Some(login) => vec![Node::Person(login.to_string())],
        None => vec![Node::Muted("–".into())],
    };
    // When the embargo starts, and when the release is, or was.
    let embargo = match (release.embargo(releases), &release.released) {
        (Some((from, _)), _) => vec![Node::Text(day(&from))],
        (None, Some(_)) => vec![Node::Muted("Lifted".into())],
        (None, None) if release.target.is_some() => vec![Node::Muted("None".into())],
        (None, None) => vec![Node::Muted("No date set".into())],
    };
    let date = match (&release.released, &release.target) {
        (Some(released), _) => vec![Node::Text(format!("Released {}", day(released)))],
        (None, Some(target)) if verdict::late(release, today) => vec![Node::Said { text: format!("Late: {}", day(target)), title: Some(format!("It was expected on {target}, and is not released")), state: Going::Bad }],
        (None, Some(target)) => vec![Node::Text(day(target))],
        (None, None) => vec![Node::Muted("No date set".into())],
    };
    let row = |name: &str, view: View| vec![Cell::Head(vec![Node::Text(name.into())]), Cell::Of(view)];
    let mut rows = vec![row("Fix lead", who(&release.fix_lead)), row("Release manager", who(&release.release_manager)), row("Embargo", embargo)];
    // When those under embargo were told, and each time they were told again.
    if let Some((first, again)) = release.notified.split_first() {
        // A file not written by the command may have a time that is not one: it is shown as written.
        let when = |sent: &str| match (crusti_sdk::model::seconds_of(sent), sent.get(..10), sent.get(11..16)) {
            (Some(_), Some(on), Some(at)) => format!("{} {at} UTC", day(on)),
            _ => sent.to_string(),
        };
        let with = |notice: &Notice| notice.archive.as_ref().map(|archive| [Some(format!("With {archive}")), notice.sha256.as_ref().map(|sha| format!("SHA-256 {sha}"))].into_iter().flatten().collect::<Vec<_>>().join(", "));
        let sent = |notice: &Notice| Node::Said { text: when(&notice.sent), title: with(notice), state: Going::Quiet };
        let mut told = vec![sent(first)];
        for notice in again {
            told.extend([Node::Muted(", revised ".into()), sent(notice)]);
        }
        rows.push(row("Notified", told));
    }
    rows.push(row("Release", date));
    // The release's note, if it has one, with the rest of what is known about it.
    if let Some(note) = &release.note {
        rows.push(row("Note", vec![Node::Text(note.clone())]));
    }
    Table { look: TableLook::Plain, name: "facts".into(), head: vec![Head::text(""), Head::text("")], rows, ..Table::default() }
}

/// A notice of a release sent under embargo, and the patch set that went with it, if one did.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Notice {
    /// When it was sent, in UTC, as `YYYY-MM-DDTHH:MM:SSZ`.
    pub sent: String,
    /// The file name of the patch set's archive that went with it.
    pub archive: Option<String>,
    /// The archive's SHA-256, as 64 lower case hex digits.
    pub sha256: Option<String>,
}

/// The longest name of an archive in a notice.
const ARCHIVE: usize = 128;

/// A named date or date range of a release, as written.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Dated {
    /// What happens on it.
    pub name: String,
    /// The day, or the first day of the range, as `YYYY-MM-DD`.
    pub from: String,
    /// The last day of the range, if it spans more than one day.
    pub to: Option<String>,
}

/// An advisory in a release, and the progress of its fix.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Entry {
    /// Its GHSA id on the forge. A fix is in a release only once it has an advisory.
    pub ghsa: String,
    /// A name for a fix with no advisory yet. Such a fix is not in the release: it is flagged
    /// as a problem, and the title is not kept.
    #[serde(skip_serializing)]
    pub title: Option<String>,
    /// The pull request that fixes it on the main branch.
    pub fix: Option<u64>,
    /// Whether the fix is rebased on the release base, reviewed, and passing CI.
    pub reviewed: bool,
    /// When a CVE was requested for its advisory, as `YYYY-MM-DD`. Used until the CVE is issued.
    pub cve_requested: Option<String>,
    /// When the fix was merged into the release base on the main branch, as `YYYY-MM-DD`.
    pub landed: Option<String>,
    /// The backport pull request for each branch.
    pub backports: BTreeMap<String, u64>,
    /// When the backports were merged into the release base on every branch.
    pub backported: Option<String>,
    /// Release branches that need no backport because the issue does not affect them.
    pub unaffected: Vec<String>,
    /// Who is affected.
    pub impact: Option<String>,
    pub note: Option<String>,
}

/// An advisory dropped from a release, or one that may yet join it. Its issues and pull requests
/// are those that name it, and for a dropped advisory the fix written for it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Dropped {
    pub ghsa: String,
    /// The pull request that was meant to fix a dropped advisory. A candidate has none.
    pub fix: Option<u64>,
    /// Why it was dropped, for example because it went public before the release, or anything
    /// to say about a candidate.
    #[serde(alias = "why")]
    pub note: Option<String>,
}

/// The file the plugin reads. All of it must be there, or a file without what a release is asked
/// for would pass for one that asks for nothing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Releases {
    pub schema: u32,
    /// Whether the file has what is under embargo, which it always does.
    pub unpublished: bool,
    /// When the file was generated.
    pub generated: String,
    /// The forge that hosts the pull requests, as `https://<host>`.
    pub forge: String,
    /// The repository the pull requests belong to.
    pub pulls: String,
    pub sets: Vec<Set>,
    pub releases: Vec<Release>,
    pub not_included: Vec<NotIncluded>,
    /// The columns of each release's grid: `Config::checks`, after checking.
    pub checks: Vec<Column>,
    /// The default embargo in days, for releases that set none. From `Config::embargo_days`.
    pub embargo_days: Option<u32>,
    pub email: Option<crate::email::Settings>,
    pub patch_set: Option<crate::patchset::Settings>,
    /// Labels that pass every check of an accepted advisory, whatever it still lacks. From
    /// `Config::overrides`.
    pub overrides: Vec<String>,
    /// Labels that say a review found issues in a fix, even one that has landed. From
    /// `Config::review_issues`.
    pub review_issues: Vec<String>,
    /// The changelog's files or directories. From `Config::changelog`.
    pub changelog: Vec<String>,
    /// After how many days a file is too old. From `Config::fresh_days`.
    pub fresh_days: Option<u32>,
}

/// An advisory's place in the releases: not decided yet, excluded from all releases, included
/// in one, or dropped from one and not in any other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lifecycle<'a> {
    Pending,
    NotIncluded(&'a NotIncluded),
    Included(&'a Release, usize, &'a Entry),
    Dropped(&'a Release, &'a Dropped),
}

impl Lifecycle<'_> {
    /// Its display name.
    pub fn name(&self) -> &'static str {
        match self {
            Lifecycle::Pending => "pending",
            Lifecycle::NotIncluded(_) => "not included",
            Lifecycle::Included(..) => "included",
            Lifecycle::Dropped(..) => "dropped",
        }
    }

    /// The note recorded for it.
    pub fn note(&self) -> Option<&str> {
        match self {
            Lifecycle::Pending => None,
            Lifecycle::NotIncluded(not) => not.note.as_deref(),
            Lifecycle::Included(_, _, entry) => entry.note.as_deref(),
            Lifecycle::Dropped(_, dropped) => dropped.note.as_deref(),
        }
    }
}

impl Releases {
    /// Finds where an advisory is, by its GHSA id.
    pub fn lifecycle(&self, ghsa: &str) -> Lifecycle<'_> {
        for release in &self.releases {
            if let Some(at) = release.advisories.iter().position(|entry| entry.ghsa == ghsa) {
                return Lifecycle::Included(release, at, &release.advisories[at]);
            }
        }
        if let Some(not) = self.not_included.iter().find(|not| not.ghsa == ghsa) {
            return Lifecycle::NotIncluded(not);
        }
        self.releases.iter().find_map(|release| release.dropped.iter().find(|dropped| dropped.ghsa == ghsa).map(|dropped| Lifecycle::Dropped(release, dropped))).unwrap_or(Lifecycle::Pending)
    }

    /// Checks the written releases and builds the file. Text is made plain and truncated. Any
    /// other problem is an error that says where it is, so the person editing the YAML can fix it.
    pub fn of_config(config: Config, forge: &str, now: &str) -> Result<Releases, String> {
        if !is_repo(&config.pulls) {
            return Err("pulls is not a repository, as <owner>/<name>".into());
        }
        let mut sets: Vec<Set> = Vec::new();
        for (at, set) in config.sets.into_iter().enumerate() {
            let what = format!("set {}", at + 1);
            let set = set.checked(&what)?;
            if sets.iter().any(|other| other.name == set.name) {
                return Err(format!("{what} has the name of a set before it"));
            }
            if sets.iter().any(|other| other.branch == set.branch) {
                return Err(format!("{what} uses the same branches as a set before it"));
            }
            sets.push(set);
        }
        let (mut names, mut slugs) = (BTreeSet::new(), BTreeSet::new());
        let mut releases: Vec<Release> = Vec::new();
        for (at, release) in config.releases.into_iter().enumerate() {
            let what = format!("release {}", at + 1);
            let mut release = Release::checked(release, &what)?;
            // A release that is out is asked for nothing on its branches, so it must be out.
            if let Some(today) = now.get(..10).filter(|today| is_date(today) && release.released.as_deref().is_some_and(|released| released > *today)) {
                return Err(format!("{what}: released is a day still to come, as it is {today} in UTC. The day it is expected is its target"));
            }
            release.set = match release.set.take() {
                Some(set) if !sets.iter().any(|known| known.name == set) => return Err(format!("{what}: its set is not one of the sets")),
                Some(set) => Some(set),
                None => sets.first().map(|set| set.name.clone()),
            };
            if !names.insert(release.name.clone()) {
                return Err(format!("{what} has the name of a release before it"));
            }
            if !slugs.insert(release.slug.clone()) {
                return Err(format!("{what} has the slug of a release before it"));
            }
            // An advisory is fixed in only one release. It may be dropped from one release and
            // then appear in another.
            for ghsa in release.advisories.iter().map(|entry| entry.ghsa.as_str()) {
                if let Some(other) = releases.iter().position(|other| other.advisories.iter().any(|entry| entry.ghsa == ghsa)) {
                    return Err(format!("{what} has an advisory that is already in release {}", other + 1));
                }
            }
            releases.push(release);
        }
        // Unreleased releases first, in written order, then released ones, newest first.
        releases.sort_by(|a, b| match (&a.released, &b.released) {
            (None, None) => std::cmp::Ordering::Equal,
            (None, Some(_)) => std::cmp::Ordering::Less,
            (Some(_), None) => std::cmp::Ordering::Greater,
            (Some(a), Some(b)) => b.cmp(a),
        });
        // Advisories excluded from all releases: each listed once, and in no release.
        let mut not_included: Vec<NotIncluded> = Vec::new();
        for (at, not) in config.not_included.into_iter().enumerate() {
            let what = format!("not included advisory {}", at + 1);
            if !is_ghsa(&not.ghsa) {
                return Err(format!("{what} has no GHSA id"));
            }
            if not_included.iter().any(|other| other.ghsa == not.ghsa) {
                return Err(format!("{what} is the same as one before it"));
            }
            if releases.iter().any(|release| release.advisories.iter().any(|entry| entry.ghsa == not.ghsa)) {
                return Err(format!("{what} is in a release"));
            }
            not_included.push(NotIncluded { ghsa: not.ghsa, note: text(not.note) });
        }
        let checks = Column::checked(config.checks)?;
        for (called, labels) in [("override", &config.overrides), ("review_issues", &config.review_issues)] {
            if labels.iter().any(|label| !crusti_sdk::labels::is_name(label)) {
                return Err(format!("{called} has a label that is not lower case letters, digits, - and :"));
            }
        }
        if config.embargo_days.is_some_and(|days| days > MAX_EMBARGO) || releases.iter().any(|release| release.embargo_days.is_some_and(|days| days > MAX_EMBARGO)) {
            return Err(format!("an embargo is longer than {MAX_EMBARGO} days"));
        }
        if config.fresh_days.is_some_and(|days| !(1..=MAX_FRESH).contains(&days)) {
            return Err(format!("fresh_days is not from 1 to {MAX_FRESH}"));
        }
        // A recipient goes in a header of the email, so it must be one line.
        if config.email.as_ref().is_some_and(|email| email.to.iter().any(|to| !crate::email::is_recipient(to))) {
            return Err("an email recipient is not an address, or has a control character".into());
        }
        let changelog: Vec<String> = config.changelog.iter().map(|path| path.trim().trim_matches('/').to_string()).filter(|path| !path.is_empty()).collect();
        if let Some(at) = changelog.iter().position(|path| path.split('/').any(|part| part.is_empty() || part == "." || part == "..") || path.chars().any(char::is_whitespace)) {
            return Err(format!("changelog {} is not a path in the repository", at + 1));
        }
        Ok(Releases { schema: SCHEMA, unpublished: true, generated: now.into(), forge: forge.into(), pulls: config.pulls, sets, releases, not_included, checks, embargo_days: config.embargo_days, email: config.email, patch_set: config.patch_set, overrides: config.overrides, review_issues: config.review_issues, changelog, fresh_days: config.fresh_days })
    }

    /// A digest of everything that decides what is read of the branches and how it is matched:
    /// the sets, and each release's branches, advisories and pull requests. The files made from
    /// the releases have it, so that one made from others can be told. It is the same for what
    /// `security releases` writes as for what the other commands read from the same config.
    pub fn digest(&self) -> String {
        let releases: Vec<_> = self
            .releases
            .iter()
            .map(|release| {
                let advisories: Vec<_> = release.advisories.iter().map(|entry| (&entry.ghsa, entry.fix, &entry.backports, &entry.unaffected)).collect();
                (&release.slug, &release.set, release.released.is_some(), &release.branches, &release.patches, advisories)
            })
            .collect();
        let sets: Vec<_> = self.sets.iter().map(|set| (&set.name, &set.branch, &set.upstream, &set.source, &set.sources)).collect();
        let text = serde_json::to_string(&(&self.pulls, sets, releases)).unwrap_or_default();
        // FNV-1a: it tells files apart, and keeps nothing secret.
        let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
        format!("{hash:016x}")
    }

    /// The columns of a release's grid: the written ones, or every check if none are written.
    pub fn columns(&self) -> Vec<Column> {
        if self.checks.is_empty() { Column::defaults() } else { self.checks.clone() }
    }

    /// The column for a check, if that check is shown.
    pub fn column(&self, check: &str) -> Option<Column> {
        self.columns().into_iter().find(|column| column.check == check)
    }

    /// A link to a pull request. Which repository it is in is said on hover.
    pub fn pull(&self, number: u64) -> Link {
        Link { href: Some(format!("{}/{}/pull/{number}", self.forge, self.pulls)), text: format!("#{number}"), title: Some(format!("{}#{number}", self.pulls)), mark: Some(Marked::Pull), ..Link::default() }
    }

    /// A link to a branch on the forge, with the branch icon.
    pub fn tree(&self, branch: &str) -> Link {
        Link { href: Some(format!("{}/{}/tree/{branch}", self.forge, self.pulls)), text: branch.to_string(), icon: Some(views::branch_icon()), ..Link::default() }
    }

    /// A link to a branch of another repository on the forge, written `owner/repo:branch`.
    pub fn tree_of(&self, source: &str) -> Option<Link> {
        let (repo, branch) = source.split_once(':')?;
        Some(Link { href: Some(format!("{}/{repo}/tree/{branch}", self.forge)), text: source.to_string(), icon: Some(views::branch_icon()), ..Link::default() })
    }

    /// A link to a commit.
    pub fn commit(&self, sha: &str) -> Link {
        Link { href: Some(format!("{}/{}/commit/{sha}", self.forge, self.pulls)), text: sha.chars().take(7).collect(), icon: Some(views::commit_icon()), ..Link::default() }
    }

    /// The branch set with this name.
    pub fn set(&self, name: &str) -> Option<&Set> {
        self.sets.iter().find(|set| set.name == name)
    }

    /// The unreleased releases made from this set.
    pub fn coming<'a>(&'a self, set: &'a str) -> impl Iterator<Item = &'a Release> {
        self.releases.iter().filter(move |release| release.released.is_none() && release.set.as_deref() == Some(set))
    }

    /// The release with this slug.
    pub fn find(&self, slug: &str) -> Option<&Release> {
        self.releases.iter().find(|release| release.slug == slug)
    }
}

impl Release {
    fn checked(release: Release, what: &str) -> Result<Release, String> {
        let name = plain(Some(&release.name), NAME);
        if name.is_empty() {
            return Err(format!("{what} has no name"));
        }
        if !is_slug(&release.slug) {
            return Err(format!("{what}: the slug must use only lower case letters, digits and -"));
        }
        let date = |date: &Option<String>, called: &str, of: &str| match date.as_deref() {
            Some(date) if !is_date(date) => Err(format!("{of}: {called} is not a YYYY-MM-DD date")),
            _ => Ok(()),
        };
        date(&release.target, "target", what)?;
        date(&release.released, "released", what)?;
        let mut dates = Vec::new();
        for (at, dated) in (1..).zip(release.dates) {
            let name = plain(Some(&dated.name), NAME);
            if name.is_empty() {
                return Err(format!("date {at} of {what} has no name"));
            }
            let of = format!("date {at} of {what}");
            date(&Some(dated.from.clone()), "from", &of)?;
            date(&dated.to, "to", &of)?;
            if dated.to.as_deref().is_some_and(|to| to < dated.from.as_str()) {
                return Err(format!("{of} ends before it starts"));
            }
            dates.push(Dated { name, ..dated });
        }
        let release = Release { dates, ..release };
        for (at, notice) in (1..).zip(&release.notified) {
            let of = format!("notice {at} of {what}");
            if crusti_sdk::model::seconds_of(&notice.sent).is_none() {
                return Err(format!("{of}: sent is not a YYYY-MM-DDTHH:MM:SSZ time"));
            }
            if notice.archive.as_deref().is_some_and(|archive| archive.is_empty() || archive.len() > ARCHIVE || archive.starts_with(['.', '-']) || !archive.chars().all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c))) {
                return Err(format!("{of}: the archive must be a file name of letters, digits and ._-+"));
            }
            if notice.sha256.is_some() && notice.archive.is_none() {
                return Err(format!("{of} has a sha256 and no archive"));
            }
            if notice.sha256.as_deref().is_some_and(|sha| sha.len() != 64 || !sha.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))) {
                return Err(format!("{of}: sha256 must be 64 lower case hex digits"));
            }
        }
        if release.notified.windows(2).any(|pair| pair[1].sent < pair[0].sent) {
            return Err(format!("the notices of {what} are not in the order they were sent"));
        }
        let mut branches = BTreeSet::new();
        for branch in &release.branches {
            if !is_branch(branch) || branch == MAIN {
                return Err(format!("{what} has a branch that is not a valid release branch"));
            }
            if !branches.insert(branch.as_str()) {
                return Err(format!("{what} lists a branch twice"));
            }
        }
        let pull = |number: Option<u64>, of: &str| match number {
            Some(0) => Err(format!("{of}: pull request number 0 is not valid")),
            _ => Ok(number),
        };
        for (branch, number) in &release.patches {
            if branch != MAIN && !branches.contains(branch.as_str()) {
                return Err(format!("{what} has patches for a branch that it is not released on"));
            }
            pull(Some(*number), what)?;
        }
        let mut ghsas = BTreeSet::new();
        // A fix is in a release only once it has an advisory, so each entry needs its id.
        let mut once = |ghsa: &str, of: &str| -> Result<(), String> {
            match ghsa {
                "" => Err(format!("{of} needs a ghsa")),
                ghsa if !is_ghsa(ghsa) => Err(format!("{of} has no GHSA id")),
                ghsa if !ghsas.insert(ghsa.to_string()) => Err(format!("{of} is the same as one before it")),
                _ => Ok(()),
            }
        };
        let mut advisories = Vec::new();
        let mut problems = Vec::new();
        for (at, entry) in release.advisories.into_iter().enumerate() {
            let of = format!("advisory {} of {what}", at + 1);
            // A fix with no advisory, or one that is not right, is left out and flagged, so the
            // rest of the release is still shown.
            if let Err(problem) = once(&entry.ghsa, &of) {
                let fix = entry.fix.map(|fix| format!(" (fix #{fix})")).unwrap_or_default();
                problems.push(match entry.ghsa.as_str() {
                    "" => format!("Entry {}{fix} has no advisory, so it is left out: a fix is in a release only once it has one.", at + 1),
                    _ => format!("Entry {}{fix} is left out: {problem}.", at + 1),
                });
                continue;
            }
            date(&entry.landed, "landed", &of)?;
            date(&entry.cve_requested, "cve_requested", &of)?;
            date(&entry.backported, "backported", &of)?;
            for (branch, number) in &entry.backports {
                if !branches.contains(branch.as_str()) {
                    return Err(format!("{of} has a backport to a branch that the release is not on"));
                }
                pull(Some(*number), &of)?;
            }
            for (at, branch) in entry.unaffected.iter().enumerate() {
                if entry.unaffected[..at].contains(branch) {
                    return Err(format!("{of} lists a branch as unaffected twice"));
                }
                if !branches.contains(branch.as_str()) {
                    return Err(format!("{of} lists a branch as unaffected that the release is not on"));
                }
                if entry.backports.contains_key(branch) {
                    return Err(format!("{of} has a backport to a branch that it lists as unaffected"));
                }
            }
            advisories.push(Entry {
                ghsa: entry.ghsa,
                title: None,
                fix: pull(entry.fix, &of)?,
                reviewed: entry.reviewed,
                cve_requested: entry.cve_requested,
                landed: entry.landed,
                backports: entry.backports,
                backported: entry.backported,
                unaffected: entry.unaffected,
                impact: text(entry.impact),
                note: text(entry.note),
            });
        }
        let mut dropped = Vec::new();
        for (at, entry) in release.dropped.into_iter().enumerate() {
            let of = format!("dropped advisory {} of {what}", at + 1);
            once(&entry.ghsa, &of)?;
            dropped.push(Dropped { ghsa: entry.ghsa, fix: pull(entry.fix, &of)?, note: text(entry.note) });
        }
        let mut candidates = Vec::new();
        for (at, entry) in release.candidates.into_iter().enumerate() {
            let of = format!("candidate {} of {what}", at + 1);
            once(&entry.ghsa, &of)?;
            if entry.fix.is_some() {
                return Err(format!("{of} has a fix: a candidate's pull requests are those that name it"));
            }
            candidates.push(Dropped { ghsa: entry.ghsa, fix: None, note: text(entry.note) });
        }
        for (role, login) in [("fix_lead", &release.fix_lead), ("release_manager", &release.release_manager)] {
            if login.as_deref().is_some_and(|login| !super::is_login(login)) {
                return Err(format!("the {role} of {what} is not a forge login"));
            }
        }
        Ok(Release {
            name,
            set: release.set,
            slug: release.slug,
            target: release.target,
            released: release.released,
            branches: release.branches,
            patches: release.patches,
            note: text(release.note),
            advisories,
            dropped,
            candidates,
            dates: release.dates,
            embargo_days: release.embargo_days,
            notified: release.notified,
            fix_lead: release.fix_lead,
            release_manager: release.release_manager,
            problems,
        })
    }

    /// How many lines an advisory's fix goes on: main and each branch it affects.
    pub fn on(&self, entry: &Entry) -> usize {
        1 + self.branches.len() - entry.unaffected.iter().filter(|branch| self.branches.contains(branch)).count()
    }

    /// The advisories out of order, by place, each with why. Each line's patches apply in the
    /// release's order, so a fix on every line comes first, and a fix on fewer lines after
    /// those on more: then each line's patches are the same series with some left out, and
    /// `git am` applies each on the one before it. An advisory is out of order when one after
    /// it is on more lines. Any other order is an error in the release.
    pub fn misordered(&self) -> Vec<(usize, String)> {
        let entries = &self.advisories;
        (0..entries.len())
            .filter_map(|at| {
                let later = (at + 1..entries.len()).max_by_key(|later| (self.on(&entries[*later]), std::cmp::Reverse(*later)))?;
                (self.on(&entries[later]) > self.on(&entries[at])).then(|| {
                    (at, format!(
                        "Advisory {} ({}) is on {} lines, fewer than the {} of advisory {} ({}) after it. Order the advisories from those on the most lines to those on the fewest, so that the patches apply in turn.",
                        at + 1, entries[at].ghsa, self.on(&entries[at]), self.on(&entries[later]), later + 1, entries[later].ghsa
                    ))
                })
            })
            .collect()
    }

    /// Whether its page lists advisories that are not in it: those dropped from it, and its
    /// candidates while it is still to come.
    pub fn lists_others(&self) -> bool {
        !self.dropped.is_empty() || (self.released.is_none() && !self.candidates.is_empty())
    }

    /// Whether what is on its branches is asked for: it has some, and is still to come.
    pub fn tracked(&self) -> bool {
        self.released.is_none() && self.set.is_some()
    }

    /// The lines it is released on: main first, then its branches.
    pub fn lines(&self) -> impl Iterator<Item = &str> {
        std::iter::once(MAIN).chain(self.branches.iter().map(String::as_str))
    }

    /// Whether an advisory in it must be fixed on a line: always on main, and on each release
    /// branch it affects.
    pub fn wants(&self, entry: &Entry, line: &str) -> bool {
        line == MAIN || (self.branches.iter().any(|branch| branch == line) && !entry.unaffected.iter().any(|branch| branch == line))
    }

    /// The pull request that fixes an advisory on a line.
    pub fn pull_on(entry: &Entry, line: &str) -> Option<u64> {
        if line == MAIN { entry.fix } else { entry.backports.get(line).copied() }
    }

    /// Its embargo, while it is unreleased and has a target: the first day and the last day.
    /// The last day is the day before the target. None if it has no embargo.
    pub fn embargo(&self, releases: &Releases) -> Option<(String, String)> {
        let days = self.embargo_days.or(releases.embargo_days).filter(|days| *days > 0)?;
        let target = self.target.as_deref().filter(|_| self.released.is_none())?;
        Some((crusti_sdk::model::day_step_by(target, -i64::from(days)), crusti_sdk::model::day_step_by(target, -1)))
    }

    /// Its expected or actual release date, in words.
    pub fn when(&self) -> String {
        match (&self.released, &self.target) {
            (Some(released), _) => format!("Released {released}"),
            (None, Some(target)) => format!("Expected {target}"),
            (None, None) => "No date set".into(),
        }
    }
}

/// The text made plain and truncated, or None if nothing is left.
fn text(text: Option<String>) -> Option<String> {
    Some(plain(text.as_deref(), TEXT)).filter(|text| !text.is_empty())
}

/// Whether this is a real calendar date in `YYYY-MM-DD` form.
fn is_date(date: &str) -> bool {
    let shape = date.len() == 10 && date.bytes().enumerate().all(|(at, b)| if at == 4 || at == 7 { b == b'-' } else { b.is_ascii_digit() });
    let number = |at: std::ops::Range<usize>| date.get(at).and_then(|part| part.parse::<u32>().ok()).unwrap_or_default();
    let (year, month, day) = (number(0..4), number(5..7), number(8..10));
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    shape && (1..=days).contains(&day)
}

/// Whether this is a valid branch name: letters, digits, `.`, `_`, `-` and `/`, with no `..`
/// and not starting with `-`, `.` or `/`.
fn is_branch(branch: &str) -> bool {
    !branch.is_empty() && branch.len() <= NAME && !branch.starts_with(['-', '.', '/']) && !branch.contains("..") && branch.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))
}

/// Whether this is a valid slug: lower case letters, digits and `-`, not starting with `-`.
fn is_slug(slug: &str) -> bool {
    !slug.is_empty() && slug.len() <= NAME && !slug.starts_with('-') && slug.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A square for something of an advisory or a branch, saying what it is and why it is so.
pub fn square(mark: &Mark, what: &str, href: Option<String>) -> Cell {
    Cell::Of(vec![Node::Dots(vec![dot(mark, what, href)])])
}

fn dot(mark: &Mark, what: &str, href: Option<String>) -> Dot {
    Dot { went: mark.is.went(), href, title: format!("{what}: {}", mark.why) }
}

/// What a verdict's notes say, at the top of a page.
pub fn notes(verdict: &Verdict) -> View {
    verdict.notes.iter().map(|note| Node::problem(note.clone())).collect()
}

/// A dot in the colour of a state, with why on hover.
fn coloured(mark: &Mark) -> Node {
    Node::Mark { state: mark.is.going().unwrap_or_default(), why: mark.sentence() }
}

/// One line per release branch, with a square per advisory, then the line linked to its branch,
/// after a dot for how that branch is.
/// A square links to the patch's commit if there is one, else to the branch.
fn on_branches(releases: &Releases, release: &Release, verdict: &Verdict) -> View {
    release
        .lines()
        .enumerate()
        .map(|(column, line)| {
            let branch = verdict.stacks.iter().find(|stack| stack.line == line).and_then(|stack| stack.branch);
            let dots = release
                .advisories
                .iter()
                .zip(&verdict.rows)
                .enumerate()
                .map(|(at, (entry, row))| {
                    let on = &row.lines[column];
                    let href = on.at.first().and_then(|(_, sha)| releases.commit(sha).href).or_else(|| branch.map(|branch| branches::href_of(&branch.name)));
                    dot(&on.mark, &format!("{line}: {} {}", at + 1, entry.ghsa), href)
                })
                .collect();
            // The line, linked to its branch's page when the branch is known.
            let name = match branch {
                Some(branch) => Node::Link(Link { href: Some(branches::href_of(&branch.name)), text: line.to_string(), title: Some(branch.name.clone()), ..Link::default() }),
                None => Node::Muted(line.to_string()),
            };
            let state = verdict.stacks.iter().find(|stack| stack.line == line).map(|stack| coloured(&stack.whole()));
            Node::Line([Node::Dots(dots), Node::Text(" ".into())].into_iter().chain(state).chain([name]).collect())
        })
        .collect()
}

/// A square per advisory of a release, coloured as its number is in the release's grid, with
/// why on hover, then a grey one per advisory dropped from it. Each links to the advisory's page.
fn vulnerabilities(release: &Release, verdict: &Verdict, inputs: &Evidence) -> View {
    let dots: Vec<Dot> = release
        .advisories
        .iter()
        .zip(&verdict.rows)
        .enumerate()
        .map(|(at, (entry, row))| {
            let called = inputs.advisory(&entry.ghsa).map(|advisory| advisory.summary.trim()).ok().filter(|summary| !summary.is_empty()).unwrap_or(&entry.ghsa);
            dot(&row.ready, &format!("{} {called}", at + 1), Some(page_of(entry)))
        })
        .collect();
    // Then those dropped from it, greyed out, on a line of their own.
    let dropped: Vec<Dot> = release
        .dropped
        .iter()
        .map(|dropped| Dot { went: Went::Other, href: Some(crate::advisory::href(&dropped.ghsa)), title: format!("Dropped {}: {}", dropped.ghsa, dropped.note.as_deref().unwrap_or("no reason given")) })
        .collect();
    let mut view = if dots.is_empty() { vec![Node::Line(vec![Node::Muted("–".into())])] } else { vec![Node::Line(vec![Node::Dots(dots)])] };
    if !dropped.is_empty() {
        view.push(Node::Line(vec![Node::Dots(dropped)]));
    }
    view
}

/// The list of releases, each linked to its page.
pub fn list(releases: &Releases, inputs: &Evidence) -> View {
    // What a file lacks is said once, above them all.
    let mut page: View = Vec::new();
    let rows = releases
        .releases
        .iter()
        .map(|release| {
            let verdict = verdict::of(releases, release, inputs);
            for note in verdict.files.iter().map(|mark| Node::problem(mark.sentence())) {
                if !page.contains(&note) {
                    page.push(note);
                }
            }
            // How it is, as both headings on its page say, and no word of it.
            let whole = Mark::worst([&verdict.vulnerabilities].into_iter().chain(&verdict.patches));
            let why = match &verdict.patches {
                // Both can only say that there are no advisories.
                patches if release.advisories.is_empty() && patches.as_ref().is_none_or(|patches| *patches == verdict.vulnerabilities) => verdict.vulnerabilities.sentence(),
                patches => [("Vulnerabilities", Some(&verdict.vulnerabilities)), ("Patches", patches.as_ref())].into_iter().filter_map(|(what, mark)| Some(format!("{what}: {}", mark?.sentence()))).collect::<Vec<_>>().join(" "),
            };
            let name = vec![coloured(&Mark::new(whole.is, why)), Node::Link(Link { href: Some(href_of(&release.slug)), text: release.name.clone(), ..Link::default() })];
            // What the release page's details say: who leads the fixes and manages it, its
            // embargo and release days, and its note.
            let detail = |called: &str| {
                facts(releases, release, &inputs.today).rows.into_iter().find(|row| matches!(row.first(), Some(Cell::Head(view)) if view == &vec![Node::Text(called.into())])).and_then(|row| row.into_iter().nth(1)).unwrap_or(Cell::Of(Vec::new()))
            };
            vec![
                Cell::Head(name),
                detail("Fix lead"),
                detail("Release manager"),
                detail("Embargo"),
                detail("Release"),
                Cell::Of(vulnerabilities(release, &verdict, inputs)),
                Cell::Of(on_branches(releases, release, &verdict)),
                detail("Note"),
            ]
        })
        .collect();
    page.push(Node::Table(Table {
        look: TableLook::Wide,
        name: "releases".into(),
        head: ["Release", "Fix lead", "Release manager", "Embargo", "Release day", "Vulnerabilities", "Patches", "Note"]
            .into_iter()
            .map(|text| Head { text: text.into(), name: text.to_lowercase().replace(' ', "-"), ..Head::default() })
            .collect(),
        rows,
        empty: Some("No releases yet.".into()),
        ..Table::default()
    }));
    page
}

/// An advisory's number in its release, coloured by whether it is ready, with why on hover.
pub fn number(at: usize, ready: &Mark) -> Cell {
    Cell::Of(vec![Node::Said { text: (at + 1).to_string(), title: Some(ready.why.clone()), state: ready.is.going().unwrap_or_default() }])
}

/// The progress grid of a release: a row per advisory and a square per check.
fn progress(releases: &Releases, release: &Release, inputs: &Evidence, verdict: &Verdict) -> Table {
    let keys = keys(release);
    // The CVE has a column of its own, which shows its id once it is issued, so it has no
    // square. It still counts towards whether the advisory is ready, if it is a chosen check.
    let cve = crate::signoff::key(Check::Cve);
    let chosen: Vec<_> = chosen(releases, &keys).into_iter().filter(|(at, _)| keys[*at] != cve).collect();
    // The advisory's place in the release, the advisory, its CVE, the squares, then its labels.
    // The labels show when something passes that would not without them, as with an override.
    let mut head = vec![
        Head { number: true, name: "order".into(), ..Head::default() },
        Head { text: "Advisory".into(), name: "title".into(), ..Head::default() },
        Head { text: "CVE".into(), name: "cve".into(), ..Head::default() },
    ];
    let marks: Vec<Vec<&Mark>> = verdict.rows.iter().map(marks).collect();
    head.extend(heads(releases, release, &chosen, &marks));
    head.push(Head { text: "Labels".into(), name: "labels".into(), ..Head::default() });
    let set = release.set.as_deref().and_then(|name| releases.set(name));
    let rows = release
        .advisories
        .iter()
        .zip(&verdict.rows)
        .zip(&marks)
        .enumerate()
        .map(|(at, ((entry, row), marks))| {
            let advisory = inputs.advisory(&entry.ghsa).ok();
            let mut cells = vec![number(at, &row.ready), Cell::Head(title(entry, advisory)), Cell::Of(cve_of(entry, advisory, &row.advisory.check(Check::Cve)))];
            // Each square links to where its subject can be seen: the advisory page, the fix's
            // pull request, or the branch.
            let fix = entry.fix.and_then(|number| releases.pull(number).href);
            cells.extend(chosen.iter().map(|(key, _)| {
                let href = match keys[*key].as_str() {
                    "fix" | "review" => fix.clone(),
                    "backports" => entry.backports.values().next().and_then(|number| releases.pull(*number).href).or_else(|| Some(page_of(entry))),
                    "ghsa" => Some(page_of(entry)),
                    key => match key.strip_prefix("line:") {
                        Some(line) => set.map(|set| branches::href_of(&set.branch(line))),
                        // An advisory check links to the advisory on the forge, where it is
                        // written, once its address is known.
                        None => Some(advisory.map(|advisory| advisory.url.clone()).filter(|url| !url.is_empty()).unwrap_or_else(|| page_of(entry))),
                    },
                };
                square(marks[*key], &format!("{} {}: {}", at + 1, entry.ghsa, called(&keys[*key])), href)
            }));
            cells.push(Cell::Of(inputs.labels.file.as_deref().map(|labels| crate::advisory::tags(labels, &entry.ghsa)).unwrap_or_default()));
            cells
        })
        .collect();
    Table { look: TableLook::Wide, name: "progress".into(), head, rows, ..Table::default() }
}

/// What a column of the grid is called in its squares.
pub fn called(key: &str) -> &str {
    match key {
        "ghsa" => "GHSA",
        "cve" => "CVE",
        key => key.strip_prefix("line:").unwrap_or(key),
    }
}

/// The marks of a row of a release's grid, one per key (`keys`).
pub fn marks(row: &Row) -> Vec<&Mark> {
    let mut marks = marks_of(&row.advisory);
    marks.extend([&row.fix, &row.review]);
    for (at, on) in row.lines.iter().enumerate() {
        marks.push(&on.mark);
        if at == 0 && row.lines.len() > 1 {
            marks.push(&row.backports);
        }
    }
    marks
}

/// The marks of an advisory alone: the first of the keys.
pub fn marks_of(advisory: &verdict::Complete) -> Vec<&Mark> {
    std::iter::once(&advisory.whole).chain(advisory.checks.iter().map(|(_, mark)| mark)).collect()
}

/// The headings of a grid's chosen columns, each coloured by the worst of its squares. The
/// GHSA column is whether the advisory is complete, headed CVE unless it has a title of its
/// own. With the fix, its review and the lines it is the advisory's pipeline, named `branch`.
pub fn heads(releases: &Releases, release: &Release, chosen: &[(usize, Option<String>)], marks: &[Vec<&Mark>]) -> Vec<Head> {
    let set = release.set.as_deref().and_then(|name| releases.set(name));
    let keys = keys(release);
    chosen
        .iter()
        .map(|(at, title)| {
            let key = keys[*at].as_str();
            let (text, name, about) = match key {
                "ghsa" => ("CVE", "branch", "The advisory is complete".to_string()),
                "fix" => ("fix", "branch", "Has a pull request that fixes it".into()),
                "review" => ("review", "branch", "Fix rebased, reviewed and passing CI".into()),
                // The backports come after the fix lands on main, and before the branches.
                "backports" => ("bps", "branch", "Backported to every branch that needs it".into()),
                key => match key.strip_prefix("line:") {
                    Some(line) => (short(line), "branch", format!("Fixed on {line}")),
                    None => {
                        let check = Check::ALL.into_iter().find(|check| crate::signoff::key(*check) == key).expect("every other key is a check");
                        (check.heading(), "advisory", format!("Its {} {} done", check.name(), if check.name().ends_with('s') && !check.name().ends_with("ss") { "are" } else { "is" }))
                    }
                },
            };
            let column: Vec<&Mark> = marks.iter().filter_map(|row| row.get(*at).copied()).collect();
            let needed = column.iter().filter(|mark| mark.is != Is::NotNeeded).count();
            let done = column.iter().filter(|mark| matches!(mark.is, Is::Done | Is::Look)).count();
            let worst = Mark::worst(column);
            let look = if worst.is == Is::Look { format!(", but {}", worst.but()) } else { String::new() };
            Head {
                text: title.clone().unwrap_or_else(|| text.to_string()),
                name: name.into(),
                title: Some(format!("{about}: {done} of {needed}{look}")),
                // Each line heading links to the page of the release's branch for that line.
                href: key.strip_prefix("line:").and_then(|line| set.map(|set| branches::href_of(&set.branch(line)))),
                state: worst.is.going(),
                ..Head::default()
            }
        })
        .collect()
}

/// An advisory of a release as the advisories list calls it (`views::name`), or by its id if it is
/// not known.
pub fn title(entry: &Entry, advisory: Option<&Advisory>) -> View {
    match advisory {
        Some(advisory) => views::name(advisory),
        None => vec![Node::Link(Link { href: Some(page_of(entry)), text: entry.ghsa.clone(), ..Link::default() })],
    }
}

/// An advisory's CVE: its id once issued, or whether one was requested, coloured as it counts.
fn cve_of(entry: &Entry, advisory: Option<&Advisory>, mark: &Mark) -> View {
    let text = match advisory {
        None => "unknown",
        Some(Advisory { cve: Some(cve), .. }) => cve,
        Some(_) if entry.cve_requested.is_some() => "requested",
        Some(_) => "none",
    };
    vec![Node::Said { text: text.into(), title: Some(mark.why.clone()), state: mark.is.going().unwrap_or_default() }]
}

/// The key of each column of a release's grid, in build order: the advisory, each advisory
/// check, the fix and review, and each line as `line:<line>`, with `backports` after main when
/// the release has branches.
pub fn keys(release: &Release) -> Vec<String> {
    let mut keys = vec!["ghsa".to_string()];
    keys.extend(Check::ALL.iter().map(|check| crate::signoff::key(*check)));
    keys.extend(["fix".to_string(), "review".to_string()]);
    for line in release.lines() {
        keys.push(format!("line:{line}"));
        if line == MAIN && !release.branches.is_empty() {
            keys.push("backports".into());
        }
    }
    keys
}

/// The columns to show, in the order of the releases' checks. Each item is the column's index
/// in `keys` and its custom title, if any.
pub fn chosen(releases: &Releases, keys: &[String]) -> Vec<(usize, Option<String>)> {
    let mut chosen = Vec::new();
    for column in releases.columns() {
        if column.check == "lines" {
            chosen.extend(keys.iter().enumerate().filter(|(_, key)| key.starts_with("line:") || *key == "backports").map(|(at, _)| (at, None)));
        } else if let Some(at) = keys.iter().position(|key| *key == column.check) {
            chosen.push((at, column.title.clone()));
        }
    }
    chosen
}

/// The page for an advisory in a release.
pub fn page_of(entry: &Entry) -> String {
    crate::advisory::href(&entry.ghsa)
}

/// The column heading for a line: its version, such as `1.4` for `release/v1.4`.
pub fn short(line: &str) -> &str {
    let last = line.rsplit('/').next().unwrap_or(line);
    last.strip_prefix('v').filter(|version| version.starts_with(|c: char| c.is_ascii_digit())).unwrap_or(last)
}

/// A release's own page: its progress grid, its branches, and its dropped advisories.
/// `links` are the issues and pull requests that name each advisory's GHSA or CVE id, which are
/// those of a dropped advisory or a candidate.
/// `tools` goes under the headline: the plugin puts the release's dialogs there.
pub fn release(releases: &Releases, slug: &str, inputs: &Evidence, links: &Input<Linked>, tools: View) -> View {
    let Some(release) = releases.find(slug) else {
        return vec![Node::problem(format!("No release has the slug {slug}.")), Node::Link(Link { href: Some(href()), text: "All releases".into(), ..Link::default() })];
    };
    let verdict = verdict::of(releases, release, inputs);
    let mut page = notes(&verdict);
    page.extend(tools);
    page.push(Node::Table(facts(releases, release, &inputs.today)));
    let head = |text: &str, mark: &Mark| Node::Heading { text: text.into(), tone: Tone::Plain, state: mark.is.going(), why: Some(mark.sentence()), href: None };
    if !verdict.rows.is_empty() || !verdict.written.is_empty() {
        page.push(head("Vulnerabilities", &verdict.vulnerabilities));
        page.push(Node::Table(progress(releases, release, inputs, &verdict)));
    }
    // Whether each branch matches what the release should be made from: its base, then the
    // release's fixes in order, and nothing else.
    match &verdict.patches {
        Some(patches) => {
            page.push(head("Patches", patches));
            page.push(Node::Table(branches::of_release(releases, release, inputs, &verdict)));
        }
        None => {
            page.push(Node::Heading { text: "Patches".into(), tone: Tone::Plain, state: None, why: None, href: None });
            page.push(Node::note(if release.released.is_some() { "Branches are not tracked after release." } else { "The release has no branch set." }));
        }
    }
    let find = |ghsa: &str| inputs.advisory(ghsa).ok();
    // The advisories written as candidates for a release still to come.
    if release.released.is_none() && !release.candidates.is_empty() {
        page.push(Node::Heading { text: "Candidates".into(), tone: Tone::Aside, state: None, why: None, href: None });
        page.push(Node::Table(aside(releases, release, "candidates", &release.candidates, &find, links)));
    }
    // Last, the advisories dropped from it.
    if !release.dropped.is_empty() {
        page.push(Node::Heading { text: "Dropped".into(), tone: Tone::Aside, state: None, why: None, href: None });
        page.push(Node::Table(aside(releases, release, "dropped", &release.dropped, &find, links)));
    }
    page
}

/// The pull requests related to an advisory that a release lists beside its own: those that name
/// its GHSA id or its CVE id, newest first, each with its state, or that they are not known, and
/// the fix written for it if none of those is it. An issue can track every advisory, and the pull
/// requests that collect the release's patches name all of its own, so neither says anything here.
fn related(releases: &Releases, release: &Release, links: &Input<Linked>, ghsa: &str, cve: Option<&str>, written: Option<u64>) -> View {
    // The same number in another repository is another pull request.
    let same = links.as_ref().is_ok_and(|links| (&links.forge, &links.repo) == (&releases.forge, &releases.pulls));
    let collects = |number: u64| same && release.patches.values().any(|of| *of == number);
    let mut about = links.as_ref().map(|links| links.about(ghsa, cve)).unwrap_or_default();
    about.retain(|item| item.pull && !collects(item.number));
    let mut linked: Vec<Node> = match links {
        Ok(links) => about
            .iter()
            .map(|item| {
                let (text, state) = item.said();
                Node::Line(vec![Node::Link(links.link(item)), Node::Text(" ".into()), Node::Said { text: text.into(), title: None, state }])
            })
            .collect(),
        Err(_) => vec![Node::Line(vec![Node::Muted("not known".into())])],
    };
    if let Some(number) = written.filter(|number| !(same && about.iter().any(|item| item.number == *number))) {
        linked.push(Node::Line(vec![Node::Link(releases.pull(number))]));
    }
    if linked.is_empty() { vec![Node::Muted("none".into())] } else { linked }
}

/// How far an advisory has got on the forge, in a word.
fn advisory_state(advisory: Option<&Advisory>) -> View {
    let (text, title, state) = match advisory.map(|advisory| advisory.state) {
        None => ("unknown", "The advisory is not known", Going::Quiet),
        Some(State::Triage) => ("triage", "Reported, not yet accepted", Going::Warn),
        Some(State::Draft) => ("accepted", "Accepted, as a draft", Going::Good),
        Some(State::Published) => ("published", "Made public", Going::Bad),
        Some(State::Closed) => ("closed", "Closed", Going::Quiet),
        Some(State::Withdrawn) => ("withdrawn", "Withdrawn", Going::Quiet),
    };
    vec![Node::Said { text: text.into(), title: Some(title.into()), state }]
}

/// The columns of the lists of advisories under a release, the same in each so they line up:
/// an empty column the width of the grid's numbers, each advisory by the end of its id and its
/// title, what is related to it, how far it has got, and why it is listed.
fn aside_head() -> Vec<Head> {
    vec![
        Head { number: true, name: "order".into(), ..Head::default() },
        Head { text: "Advisory".into(), name: "title".into(), ..Head::default() },
        Head { text: "Related".into(), name: "related".into(), ..Head::default() },
        Head { text: "Advisory state".into(), name: "state".into(), ..Head::default() },
        Head { text: "Why".into(), name: "why".into(), ..Head::default() },
    ]
}

/// The advisories dropped from a release, or its candidates, each with what relates to it, its
/// state and the note written for it.
fn aside<'a>(releases: &Releases, release: &Release, name: &str, dropped: &[Dropped], find: &impl Fn(&str) -> Option<&'a Advisory>, links: &Input<Linked>) -> Table {
    let rows = dropped
        .iter()
        .map(|dropped| {
            let entry = Entry { ghsa: dropped.ghsa.clone(), ..Entry::default() };
            let advisory = find(&dropped.ghsa);
            vec![
                Cell::Of(Vec::new()),
                Cell::Head(title(&entry, advisory)),
                Cell::Of(related(releases, release, links, &dropped.ghsa, advisory.and_then(|advisory| advisory.cve.as_deref()), dropped.fix)),
                Cell::Of(advisory_state(advisory)),
                Cell::Of(vec![Node::Text(dropped.note.clone().unwrap_or_default())]),
            ]
        })
        .collect();
    Table { look: TableLook::Wide, name: name.into(), head: aside_head(), rows, ..Table::default() }
}

/// The link to the list of releases.
pub fn href() -> String {
    route::with_query(&views::CLAIM.href("").unwrap_or_default(), &[("view", "releases".into())])
}

/// The link to a release's page.
pub fn href_of(slug: &str) -> String {
    route::with_query(&views::CLAIM.href("").unwrap_or_default(), &[("release", slug.into())])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Advisories;
    use crate::tests::FORGE;
    use crate::verdict::tests::fine;

    /// That nothing names any advisory, as is known.
    fn none() -> Input<Linked> {
        Ok(std::rc::Rc::default())
    }

    /// Today, in these.
    const TODAY: &str = "2099-01-10";

    pub const CONFIG: &str = r#"
pulls: acme/widget-fixes
releases:
- name: 2099 January
  slug: 2099-01
  target: 2099-01-20
  branches: ["1.2", "1.1"]
  patches: {main: 1, "1.2": 2}
  advisories:
  - ghsa: GHSA-abcd-1234-wxyz
    fix: 10
    reviewed: true
    landed: 2099-01-02
    backports: {"1.2": 11, "1.1": 12}
    backported: 2099-01-03
    impact: "Widgets parse \u202Elong headers"
  - ghsa: GHSA-cccc-cccc-cccc
    fix: 20
    backports: {"1.2": 21}
  dropped:
  - ghsa: GHSA-zzzz-zzzz-zzzz
    fix: 30
    why: "The fix is too large, see #31"
"#;

    fn config(yaml: &str) -> Config {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn the_checks_written_choose_the_columns_and_what_signs_them_off() {
        let written = |yaml: &str| Column::checked(serde_yaml::from_str(yaml).unwrap());
        // With none written, the default checks are shown and none needs signing off: every
        // known check but severity, which the score covers.
        let all = written("[]").unwrap();
        assert_eq!((all.len(), all.iter().all(|column| column.signed.is_empty())), (Column::KNOWN.len() - 1, true));
        assert!(!all.iter().any(|column| column.check == "severity") && all.iter().any(|column| column.check == "description"));
        let some = written("- cve\n- {check: weakness, title: CWE, signed: [review:cwe]}\n- lines\n").unwrap();
        assert_eq!(some.iter().map(|column| column.check.as_str()).collect::<Vec<_>>(), ["cve", "weakness", "lines"]);
        assert_eq!((some[1].title.as_deref(), some[1].signed.as_slice()), (Some("CWE"), ["review:cwe".to_string()].as_slice()));
        // Each check must be known and appear once. Only signable checks take labels, and
        // each must be a valid label.
        assert!(written("- nope\n").unwrap_err().contains("check 1 is not known"));
        assert!(written("- cve\n- cve\n").unwrap_err().contains("check 2 is the same as one before it"));
        assert!(written("- {check: fix, signed: [ok]}\n").unwrap_err().contains("cannot be signed off"));
        assert!(written("- {check: score, signed: [Not A Label]}\n").unwrap_err().contains("check 1 has a label that is not"));
        // The chosen columns keep their order and titles. `lines` expands to one per line, with
        // the backports after main.
        let releases = Releases { checks: some, ..releases() };
        let release = &releases.releases[0];
        let keys = keys(release);
        let chosen = chosen(&releases, &keys);
        let named: Vec<&str> = chosen.iter().map(|(at, _)| keys[*at].as_str()).collect();
        assert_eq!(named[..2], ["cve", "weakness"]);
        assert_eq!(named[2..4], ["line:main", "backports"]);
        assert!(named[4..].iter().all(|key| key.starts_with("line:")) && named.len() == 3 + release.lines().count());
        let heads = heads(&releases, release, &chosen, &[]);
        assert_eq!((heads[3].text.as_str(), heads[1].text.as_str()), ("bps", "CWE"));
    }

    #[test]
    fn a_heading_is_the_worst_of_its_squares() {
        let releases = releases();
        let release = &releases.releases[0];
        let mark = |is: Is| Mark::new(is, "why");
        let marks = [[Is::Done, Is::NotNeeded], [Is::Unknown, Is::NotNeeded]].map(|row| row.map(mark));
        let marks: Vec<Vec<&Mark>> = marks.iter().map(|row| row.iter().collect()).collect();
        let heads = heads(&releases, release, &[(0, None), (1, None)], &marks);
        // One that is not known is never green, and what nothing needs has no colour.
        assert_eq!(heads.iter().map(|head| head.state).collect::<Vec<_>>(), [Some(Going::Warn), None]);
        assert!(heads[0].title.as_deref().is_some_and(|title| title.ends_with(": 1 of 2")), "{heads:?}");
    }

    #[test]
    fn a_cve_requested_is_said_until_one_is_issued() {
        let yaml = CONFIG.replace("    reviewed: true\n", "    reviewed: true\n    cve_requested: 2099-01-04\n");
        let releases = Releases::of_config(config(&yaml), FORGE, "now").unwrap();
        assert_eq!(releases.releases[0].advisories[0].cve_requested.as_deref(), Some("2099-01-04"));
        let shown = |cve: Option<&str>, releases: &Releases| {
            let mut advisories = advisories();
            advisories.advisories[0].cve = cve.map(String::from);
            let Node::Table(grid) = release(releases, "2099-01", &fine(TODAY, Some(advisories), None), &none(), Vec::new()).swap_remove(2) else { panic!() };
            (format!("{:?}", grid.rows[0][2]), format!("{:?}", grid.rows[1][2]))
        };
        let (first, second) = shown(None, &releases);
        assert!(first.contains("text: \"requested\"") && first.contains("not yet issued") && first.contains("Warn"), "{first}");
        // The second is not collected, so its CVE is not known, which is not that it has none.
        assert!(second.contains("text: \"unknown\"") && second.contains("not in the collected advisories") && second.contains("Warn"), "{second}");
        assert!(shown(Some("CVE-2099-1"), &releases).0.contains("text: \"CVE-2099-1\"") && shown(None, &self::releases()).0.contains("text: \"none\""));
        let bad = CONFIG.replace("    reviewed: true\n", "    reviewed: true\n    cve_requested: soon\n");
        assert!(Releases::of_config(config(&bad), FORGE, "now").unwrap_err().contains("cve_requested"));
    }

    #[test]
    fn an_advisory_is_pending_not_included_included_or_dropped() {
        let yaml = format!("{CONFIG}not_included:\n- ghsa: GHSA-nnnn-nnnn-nnnn\n  note: Not a vulnerability\n");
        let releases = Releases::of_config(config(&yaml), FORGE, "now").unwrap();
        let is = |ghsa: &str| releases.lifecycle(ghsa).name();
        assert_eq!(is("GHSA-abcd-1234-wxyz"), "included");
        assert_eq!(is("GHSA-zzzz-zzzz-zzzz"), "dropped");
        assert_eq!(is("GHSA-nnnn-nnnn-nnnn"), "not included");
        assert_eq!(is("GHSA-pppp-pppp-pppp"), "pending");
        // The note says why it was dropped (written here as `why`), or why it is not included.
        assert_eq!(releases.lifecycle("GHSA-zzzz-zzzz-zzzz").note(), Some("The fix is too large, see #31"));
        assert_eq!(releases.lifecycle("GHSA-nnnn-nnnn-nnnn").note(), Some("Not a vulnerability"));
        // A not-included advisory must be in no release, be listed once, and have a GHSA id.
        for (bad, says) in [
            ("not_included:\n- ghsa: GHSA-abcd-1234-wxyz\n", "not included advisory 1 is in a release"),
            ("not_included:\n- ghsa: GHSA-nnnn-nnnn-nnnn\n- ghsa: GHSA-nnnn-nnnn-nnnn\n", "advisory 2 is the same as one before it"),
            ("not_included:\n- ghsa: nope\n", "advisory 1 has no GHSA id"),
        ] {
            let problem = Releases::of_config(config(&format!("{CONFIG}{bad}")), FORGE, "now").unwrap_err();
            assert!(problem.contains(says), "{problem}");
        }
    }

    #[test]
    fn each_notice_of_a_release_is_recorded_with_its_patch_set() {
        let sha = "0123456789abcdef".repeat(4);
        let notices = format!("  notified:\n  - sent: 2099-01-05T17:03:09Z\n    archive: widget-patches-2099-01.4070908800.zip\n    sha256: {sha}\n  - sent: 2099-01-08T09:00:00Z\n");
        let written = |notices: &str| Releases::of_config(config(&CONFIG.replace("  dropped:\n", &format!("{notices}  dropped:\n"))), FORGE, "2099-01-10T00:00:00Z");
        let releases = written(&notices).unwrap();
        let release = &releases.releases[0];
        assert_eq!(release.notified.len(), 2);
        assert_eq!(release.notified[0].archive.as_deref(), Some("widget-patches-2099-01.4070908800.zip"));
        // The release's facts say when, the first and each revised, with the archive that went.
        let shown = format!("{:?}", facts(&releases, release, "2099-01-10"));
        assert!(shown.contains("Notified") && shown.contains("Mon 5 Jan 2099 17:03 UTC") && shown.contains("With widget-patches-2099-01.4070908800.zip") && shown.contains(", revised ") && shown.contains("Thu 8 Jan 2099 09:00 UTC"), "{shown}");
        assert!(shown.contains(&format!("SHA-256 {sha}")), "{shown}");
        let none = super::tests::releases();
        assert!(!format!("{:?}", facts(&none, &none.releases[0], "2099-01-10")).contains("Notified"));
        // A release with none writes none, so a site that does not know of notices reads it.
        assert!(!serde_json::to_string(&none.releases[0]).unwrap().contains("notified"));
        let json = serde_json::to_string(release).unwrap();
        assert_eq!(&serde_json::from_str::<Release>(&json).unwrap(), release);
        // A file the command did not write is shown, and not checked here.
        let odd = Release { notified: vec![Notice { sent: "soon".into(), ..Notice::default() }, Notice { sent: "2099-é".into(), ..Notice::default() }], ..release.clone() };
        let shown = format!("{:?}", facts(&releases, &odd, "2099-01-10"));
        assert!(shown.contains("\"soon\"") && shown.contains("2099-é"), "{shown}");
        for (bad, says) in [
            ("  notified:\n  - sent: 2099-01-05\n", "notice 1 of release 1: sent is not"),
            ("  notified:\n  - sent: 2099-01-05T25:00:00Z\n", "sent is not"),
            ("  notified:\n  - sent: 2099-01-05T00:00:00Z\n    archive: ../x.zip\n", "the archive must be a file name"),
            ("  notified:\n  - sent: 2099-01-05T00:00:00Z\n    archive: a b.zip\n", "the archive must be a file name"),
            ("  notified:\n  - sent: 2099-01-05T00:00:00Z\n    archive: -a.zip\n", "the archive must be a file name"),
            ("  notified:\n  - sent: 2099-01-05T00:00:00Z\n    archive: .a.zip\n", "the archive must be a file name"),
            (&format!("  notified:\n  - sent: 2099-01-05T00:00:00Z\n    archive: {}.zip\n", "a".repeat(125)), "the archive must be a file name"),
            (&format!("  notified:\n  - sent: 2099-01-05T00:00:00Z\n    sha256: {sha}\n"), "has a sha256 and no archive"),
            ("  notified:\n  - sent: 2099-01-05T00:00:00Z\n    archive: a.zip\n    sha256: ABC\n", "sha256 must be"),
            ("  notified:\n  - sent: 2099-01-08T00:00:00Z\n  - sent: 2099-01-05T00:00:00Z\n", "not in the order they were sent"),
        ] {
            let problem = written(bad).map(|_| ()).unwrap_err();
            assert!(problem.contains(says), "{bad}: {problem}");
        }
        // Nothing else can be written in one.
        let unknown = CONFIG.replace("  dropped:\n", "  notified:\n  - sent: 2099-01-05T00:00:00Z\n    by: someone\n  dropped:\n");
        assert!(serde_yaml::from_str::<Config>(&unknown).unwrap_err().to_string().contains("unknown field `by`"));
    }

    fn releases() -> Releases {
        Releases::of_config(config(CONFIG), FORGE, "2099-01-10T00:00:00Z").unwrap()
    }

    #[test]
    fn releases_are_read_and_checked() {
        let releases = releases();
        assert_eq!((releases.schema, releases.pulls.as_str(), releases.releases.len()), (SCHEMA, "acme/widget-fixes", 1));
        let release = releases.find("2099-01").unwrap();
        assert_eq!(release.advisories[0].impact.as_deref(), Some("Widgets parse long headers"));
        assert_eq!(release.advisories[1].ghsa, "GHSA-cccc-cccc-cccc");
        assert_eq!(release.dropped[0].note.as_deref(), Some("The fix is too large, see #31"));
        assert_eq!(releases.pull(10).href.as_deref(), Some("https://forge.example/acme/widget-fixes/pull/10"));
        assert!(releases.find("2099-02").is_none());
    }

    #[test]
    fn a_release_cannot_be_out_on_a_day_to_come() {
        let of = |released: &str, now: &str| Releases::of_config(config(&CONFIG.replacen("target: 2099-01-20", &format!("released: {released}"), 1)), FORGE, now).map(|releases| releases.releases[0].released.clone().unwrap());
        assert_eq!(of("2099-01-10", "2099-01-10T00:00:00Z").unwrap(), "2099-01-10");
        assert_eq!(of("2099-01-11", "2099-01-10T23:59:59Z").unwrap_err(), "release 1: released is a day still to come, as it is 2099-01-10 in UTC. The day it is expected is its target");
    }

    #[test]
    fn the_file_says_all_that_a_release_is_asked_for() {
        let file = serde_json::json!(releases());
        assert!(serde_json::from_value::<Releases>(file.clone()).is_ok());
        for key in ["sets", "releases", "checks", "review_issues", "overrides", "changelog"] {
            let mut without = file.clone();
            without.as_object_mut().unwrap().remove(key);
            assert!(serde_json::from_value::<Releases>(without).is_err(), "{key}");
        }
    }

    #[test]
    fn days_have_their_year() {
        assert_eq!((day("2099-01-20").as_str(), day("2098-12-30").as_str(), day("soon").as_str()), ("Tue 20 Jan 2099", "Tue 30 Dec 2098", "soon"));
        let of = |release: Release| format!("{:?}", facts(&releases(), &release, TODAY));
        assert!(of(releases().releases[0].clone()).contains("20 Jan 2099"));
        assert!(of(Release { target: Some("2099-01-02".into()), ..Release::default() }).contains("Late: Fri 2 Jan 2099"));
        assert!(of(Release { released: Some("2098-10-15".into()), ..Release::default() }).contains("Released Wed 15 Oct 2098"));
    }

    #[test]
    fn a_fix_with_no_advisory_is_left_out_and_flagged_not_fatal() {
        let flagged = |change: &str, to: &str| {
            assert!(CONFIG.contains(change), "{change}");
            let releases = Releases::of_config(config(&CONFIG.replacen(change, to, 1)), FORGE, "now").unwrap();
            let release = releases.releases[0].clone();
            (release.advisories.iter().map(|entry| entry.ghsa.clone()).collect::<Vec<_>>(), release.problems)
        };
        let (kept, problems) = flagged("  - ghsa: GHSA-cccc-cccc-cccc\n", "  - title: Some fix\n");
        assert_eq!(kept, ["GHSA-abcd-1234-wxyz"]);
        assert_eq!(problems, ["Entry 2 (fix #20) has no advisory, so it is left out: a fix is in a release only once it has one."]);
        let (kept, problems) = flagged("ghsa: GHSA-abcd-1234-wxyz", "ghsa: CVE-1");
        assert_eq!(kept, ["GHSA-cccc-cccc-cccc"]);
        assert_eq!(problems, ["Entry 1 (fix #10) is left out: advisory 1 of release 1 has no GHSA id."]);
        // The title is never written out, and problems written in the config are replaced.
        let written = CONFIG.replacen("  - ghsa: GHSA-cccc-cccc-cccc\n", "  - title: Secret name\n", 1).replacen("  slug: 2099-01\n", "  slug: 2099-01\n  problems: [made up]\n", 1);
        let releases = Releases::of_config(config(&written), FORGE, "now").unwrap();
        let json = serde_json::to_string(&releases).unwrap();
        assert!(!json.contains("Secret name") && !json.contains("made up"), "{json}");
        let slug = releases.releases[0].slug.clone();
        assert!(format!("{:?}", super::release(&releases, &slug, &fine(TODAY, None, None), &none(), Vec::new())).contains("has no advisory, so it is left out"));
        // The list has only the colour, with why on hover.
        assert!(format!("{:?}", list(&releases, &fine(TODAY, Some(Advisories::default()), None))).contains("state: Bad"));
    }

    #[test]
    fn what_is_written_wrong_fails_and_says_where() {
        let wrong = |change: &str, to: &str| {
            assert!(CONFIG.contains(change), "{change}");
            Releases::of_config(config(&CONFIG.replacen(change, to, 1)), FORGE, "now").unwrap_err()
        };
        for repo in ["widget", "acme/.."] {
            assert_eq!(wrong("pulls: acme/widget-fixes", &format!("pulls: {repo}")), "pulls is not a repository, as <owner>/<name>");
        }
        assert_eq!(wrong("slug: 2099-01", "slug: 2099 January"), "release 1: the slug must use only lower case letters, digits and -");
        assert_eq!(wrong("  slug: 2099-01\n", ""), "release 1: the slug must use only lower case letters, digits and -");
        assert_eq!(wrong("target: 2099-01-20", "target: soon"), "release 1: target is not a YYYY-MM-DD date");
        assert_eq!(wrong("target: 2099-01-20", "target: 2099-02-29"), "release 1: target is not a YYYY-MM-DD date");
        assert!(is_date("2096-02-29") && is_date("2000-02-29") && !is_date("2100-02-29") && !is_date("2099-04-31") && !is_date("2099-13-01"));
        assert_eq!(wrong("target: 2099-01-20", "released: 2099-1-2"), "release 1: released is not a YYYY-MM-DD date");
        assert_eq!(wrong("landed: 2099-01-02", "landed: yesterday"), "advisory 1 of release 1: landed is not a YYYY-MM-DD date");
        assert_eq!(wrong("backported: 2099-01-03", "backported: 3rd"), "advisory 1 of release 1: backported is not a YYYY-MM-DD date");
        assert_eq!(wrong(r#"{main: 1, "1.2": 2}"#, r#"{main: 1, "1.3": 2}"#), "release 1 has patches for a branch that it is not released on");
        assert_eq!(wrong(r#"{main: 1, "1.2": 2}"#, r#"{main: 0}"#), "release 1: pull request number 0 is not valid");
        assert_eq!(wrong(r#"{"1.2": 21}"#, "{}\n    unaffected: [\"1.1\", \"1.1\"]"), "advisory 2 of release 1 lists a branch as unaffected twice");
        assert_eq!(wrong(r#"{"1.2": 21}"#, "{\"1.2\": 21}\n    unaffected: [\"1.3\"]"), "advisory 2 of release 1 lists a branch as unaffected that the release is not on");
        assert_eq!(wrong(r#"{"1.2": 21}"#, "{\"1.2\": 21}\n    unaffected: [\"1.2\"]"), "advisory 2 of release 1 has a backport to a branch that it lists as unaffected");
        assert_eq!(wrong(r#"["1.2", "1.1"]"#, r#"["1.2", "1.2"]"#), "release 1 lists a branch twice");
        for branch in ["-x", "main", "a..b", "../x", "/x", ".x", ""] {
            assert_eq!(wrong(r#"["1.2", "1.1"]"#, &format!(r#"["1.2", "{branch}"]"#)), "release 1 has a branch that is not a valid release branch");
        }
        assert_eq!(wrong("ghsa: GHSA-zzzz-zzzz-zzzz", "ghsa: GHSA-abcd-1234-wxyz"), "dropped advisory 1 of release 1 is the same as one before it");
        assert_eq!(wrong(r#"{"1.2": 21}"#, r#"{"1.3": 21}"#), "advisory 2 of release 1 has a backport to a branch that the release is not on");
        assert_eq!(wrong("fix: 20", "fix: 0"), "advisory 2 of release 1: pull request number 0 is not valid");
        assert_eq!(wrong("name: 2099 January", "name: ' '"), "release 1 has no name");
        let more = |yaml: &str| Releases::of_config(config(&format!("{CONFIG}{yaml}")), FORGE, "now");
        assert_eq!(more("- name: 2099 January\n  slug: other\n").unwrap_err(), "release 2 has the name of a release before it");
        assert_eq!(more("- name: Other\n  slug: 2099-01\n").unwrap_err(), "release 2 has the slug of a release before it");
        assert_eq!(more("- name: Other\n  slug: other\n  set: SECRET\n").unwrap_err(), "release 2: its set is not one of the sets");
        assert_eq!(more("- name: Other\n  slug: other\n  fix_lead: \"not a login\"\n").unwrap_err(), "the fix_lead of release 2 is not a forge login");
        assert_eq!(more("- name: Other\n  slug: other\n  dates: [{name: SECRET, from: SECRET}]\n").unwrap_err(), "date 1 of release 2: from is not a YYYY-MM-DD date");
        // An advisory can be fixed in only one release, but it can be dropped from one release
        // and then appear in another.
        assert_eq!(more("- name: 2099 February\n  slug: 2099-02\n  advisories:\n  - ghsa: GHSA-abcd-1234-wxyz\n").unwrap_err(), "release 2 has an advisory that is already in release 1");
        assert!(more("- name: 2099 February\n  slug: 2099-02\n  advisories:\n  - ghsa: GHSA-zzzz-zzzz-zzzz\n").is_ok());
        // An unknown key is an error, not something to ignore.
        assert!(serde_yaml::from_str::<Config>(&CONFIG.replace("    impact:", "    impacts:")).is_err());
    }

    #[test]
    fn the_labels_and_the_age_of_a_file_are_checked() {
        let with = |line: &str| Releases::of_config(config(&format!("{CONFIG}{line}\n")), FORGE, "now");
        assert_eq!(with("override: [advisory:override]").unwrap().overrides, ["advisory:override"]);
        assert!(with("override: [Not A Label]").unwrap_err().contains("override has a label"));
        assert!(with("review_issues: [Bad Label]").unwrap_err().contains("review_issues has a label"));
        assert_eq!(with("fresh_days: 3").unwrap().fresh_days, Some(3));
        for days in [0, 31] {
            assert_eq!(with(&format!("fresh_days: {days}")).unwrap_err(), "fresh_days is not from 1 to 30");
        }
    }

    #[test]
    fn the_digest_is_of_what_the_other_files_are_made_from() {
        let releases = releases();
        let digest = releases.digest();
        assert_eq!(digest.len(), 16);
        // It is the same for the file as for the config, whenever and for whatever forge each
        // was read, and whatever is said of a release.
        let read: Releases = serde_json::from_str(&serde_json::to_string(&releases).unwrap()).unwrap();
        assert_eq!(read.digest(), digest);
        let said = CONFIG.replace("target: 2099-01-20", "target: 2099-01-21").replace("    reviewed: true\n", "");
        assert_eq!(Releases::of_config(config(&said), "https://other.example", "later").unwrap().digest(), digest);
        type Change = fn(&mut Releases);
        let changes: [(&str, Change); 9] = [
            ("repository", |releases| releases.pulls = "acme/other".into()),
            ("set", |releases| releases.sets.push(Set { name: "other".into(), ..Set::default() })),
            ("released", |releases| releases.releases[0].released = Some("2099-01-20".into())),
            ("line", |releases| releases.releases[0].branches.truncate(1)),
            ("patches", |releases| releases.releases[0].patches.clear()),
            ("order", |releases| releases.releases[0].advisories.swap(0, 1)),
            ("fix", |releases| releases.releases[0].advisories[0].fix = Some(99)),
            ("backport", |releases| releases.releases[0].advisories[0].backports.clear()),
            ("unaffected", |releases| releases.releases[0].advisories[1].unaffected = vec!["1.1".into()]),
        ];
        for (what, change) in changes {
            let mut other = releases.clone();
            change(&mut other);
            assert_ne!(other.digest(), digest, "{what}");
        }
    }

    #[test]
    fn advisories_on_fewer_lines_come_after_those_on_more() {
        let mut releases = releases();
        let release = &mut releases.releases[0];
        let all = release.advisories[0].clone();
        let fewer = Entry { ghsa: "GHSA-ffff-ffff-ffff".into(), unaffected: release.branches.clone(), backports: BTreeMap::new(), ..all.clone() };
        release.advisories = vec![all.clone(), fewer.clone()];
        assert!(release.misordered().is_empty());
        release.advisories = vec![fewer, all];
        let misordered = release.misordered();
        assert_eq!(misordered.len(), 1);
        let (at, why) = &misordered[0];
        assert_eq!(*at, 0);
        assert!(why.starts_with("Advisory 1 (GHSA-ffff-ffff-ffff) is on 1 lines, fewer than the ") && why.contains("of advisory 2 ("), "{why}");
        let slug = releases.releases[0].slug.clone();
        let page = format!("{:?}", super::release(&releases, &slug, &fine(TODAY, None, None), &none(), Vec::new()));
        assert!(page.contains("Order the advisories from those on the most lines"), "{page}");
    }

    #[test]
    fn a_title_can_lead_with_the_end_of_its_id() {
        let entry = Entry { ghsa: "GHSA-abcd-1234-wxyz".into(), ..Entry::default() };
        let advisory = Advisory { id: entry.ghsa.clone(), summary: "Security invariant bypass".into(), ..Advisory::default() };
        assert!(matches!(&title(&entry, Some(&advisory))[..], [Node::Link(id), _, Node::Link(link)] if id.text == "wxyz" && id.href.is_none() && link.text == "Security invariant bypass" && link.href == Some(page_of(&entry))));
        // The id links to the advisory on the forge, once its address is known.
        let on_forge = Advisory { url: "https://forge.example/acme/widget/security/advisories/GHSA-abcd-1234-wxyz".into(), ..advisory.clone() };
        assert!(matches!(&title(&entry, Some(&on_forge))[..], [Node::Link(id), _, _] if id.href.as_deref() == Some(on_forge.url.as_str()) && id.icon.is_some()));
        assert!(matches!(&title(&entry, None)[..], [Node::Link(link)] if link.text == "GHSA-abcd-1234-wxyz"));
    }

    #[test]
    fn a_line_can_follow_a_source_branch_other_than_its_template() {
        let set = |extra: &str| serde_yaml::from_str::<Set>(&format!("{{name: fixes, branch: \"fixes/{{line}}\", upstream: \"base/{{line}}\"{extra}}}")).unwrap().checked("set fixes");
        let sourced = set(", source: \"acme/widget:release/v{line}\", sources: {main: trunk}").unwrap();
        assert_eq!(sourced.source("1.2"), Some(("acme/widget".into(), "release/v1.2".into())));
        assert_eq!(sourced.source("main"), Some(("acme/widget".into(), "trunk".into())));
        assert!(set(", sources: {main: trunk}").unwrap_err().contains("a source it does not have"));
        assert!(set(", source: \"acme/widget:release/v{line}\", sources: {main: \"a b\"}").unwrap_err().contains("sources has what is not a branch name"));
    }

    #[test]
    fn releases_still_to_come_are_first() {
        let yaml = "pulls: a/b\nreleases:\n- {name: Old, slug: old, released: 2099-01-01}\n- {name: Next, slug: next}\n- {name: Older, slug: older, released: 2098-01-01}\n- {name: After, slug: after}\n";
        let releases = Releases::of_config(config(yaml), FORGE, "now").unwrap();
        assert_eq!(releases.releases.iter().map(|release| release.name.as_str()).collect::<Vec<_>>(), ["Next", "After", "Old", "Older"]);
        assert_eq!(releases.releases[0].when(), "No date set");
        assert_eq!(releases.releases[2].when(), "Released 2099-01-01");
    }

    fn advisories() -> Advisories {
        let mut dropped = Advisory::of_forge(&crate::tests::given(), FORGE, "acme/widget").unwrap();
        dropped.id = "GHSA-zzzz-zzzz-zzzz".into();
        Advisories { unpublished: true, advisories: vec![Advisory::of_forge(&crate::tests::given(), FORGE, "acme/widget").unwrap(), dropped], ..Advisories::default() }
    }

    #[test]
    fn candidates_and_dropped_advisories_take_their_pull_requests_from_what_links_to_them() {
        use crate::linked::{Item, State as Was};
        let mut releases = releases();
        // The candidates are those written for the release: an advisory in no release is not
        // one unless it is written.
        releases.releases[0].candidates = vec![Dropped { ghsa: "GHSA-qqqq-qqqq-qqqq".into(), fix: None, note: Some("Could make it".into()) }];
        let mut advisories = advisories();
        let mut candidate = advisories.advisories[0].clone();
        candidate.id = "GHSA-qqqq-qqqq-qqqq".into();
        candidate.summary = "A fix not yet in a release".into();
        let mut other = candidate.clone();
        other.id = "GHSA-pppp-pppp-pppp".into();
        other.summary = "Not written as a candidate".into();
        advisories.advisories.extend([candidate, other]);
        let item = |number: u64, state: Was| Item { number, title: "Made-up fix".into(), pull: true, state, draft: false };
        let links = Linked {
            forge: FORGE.into(),
            repo: "acme/widget".into(),
            links: [("GHSA-qqqq-qqqq-qqqq".to_string(), vec![item(41, Was::Open), Item { pull: false, ..item(40, Was::Open) }]), ("GHSA-zzzz-zzzz-zzzz".to_string(), vec![item(32, Was::Merged)])].into(),
            ..Linked::default()
        };
        let page = release(&releases, "2099-01", &fine(TODAY, Some(advisories.clone()), None), &Ok(links.clone().into()), Vec::new());
        let at = |name: &str| page.iter().position(|node| matches!(node, Node::Heading { text, .. } if text == name)).unwrap_or_else(|| panic!("{name}: {page:?}"));
        // The candidate, with the pull request that links to it, and not the issue.
        let Node::Table(candidates) = &page[at("Candidates") + 1] else { panic!("{page:?}") };
        let row = format!("{:?}", candidates.rows);
        assert_eq!(candidates.rows.len(), 1);
        assert!(row.contains("A fix not yet in a release") && row.contains("pull/41") && !row.contains("issues/40") && row.contains("accepted") && row.contains("Could make it"), "{row}");
        assert!(!format!("{page:?}").contains("Not written as a candidate"));
        // A candidate is written once in a release, and not also as one of its advisories.
        let twice = CONFIG.replace("  dropped:\n", "  candidates:\n  - ghsa: GHSA-cccc-cccc-cccc\n  dropped:\n");
        assert_eq!(Releases::of_config(config(&twice), FORGE, "now").unwrap_err(), "candidate 1 of release 1 is the same as one before it");
        // A dropped advisory's pull requests are those that name it, and the fix written for it.
        let Node::Table(dropped) = &page[at("Dropped") + 1] else { panic!("{page:?}") };
        let row = format!("{:?}", dropped.rows);
        assert!(row.contains("pull/32") && row.contains("text: \"merged\"") && row.contains("pull/30"), "{row}");
        // The written fix is shown once, if something names it too.
        let named = Linked { links: [("GHSA-zzzz-zzzz-zzzz".to_string(), vec![item(30, Was::Closed)])].into(), repo: "acme/widget-fixes".into(), ..links.clone() };
        // The same number in another repository is another pull request, and which it is of is said
        // on hover.
        let elsewhere = Linked { repo: "acme/other".into(), ..named.clone() };
        let known = Advisories { repo: "acme/widget".into(), ..advisories.clone() };
        let page = format!("{:?}", release(&releases, "2099-01", &fine(TODAY, Some(known), None), &Ok(elsewhere.into()), Vec::new()));
        assert!(page.contains("acme/other/pull/30") && page.contains("title: Some(\"acme/other#30\")") && page.contains("acme/widget-fixes/pull/30") && page.contains("title: Some(\"acme/widget-fixes#30\")") && !page.contains("text: \"acme/"), "{page}");
        let page = release(&releases, "2099-01", &fine(TODAY, Some(advisories), None), &Ok(named.into()), Vec::new());
        assert_eq!(format!("{page:?}").matches("pull/30").count(), 1, "{page:?}");
        // An issue that names it says nothing, as one can track every advisory. Nor does a pull
        // request that collects the release's patches, unless it has that number elsewhere.
        let related = |repo: &str| {
            let of = vec![Item { pull: false, ..item(31, Was::Open) }, item(33, Was::Open), item(1, Was::Open), item(2, Was::Open)];
            let links = Linked { links: [("GHSA-zzzz-zzzz-zzzz".to_string(), of)].into(), repo: repo.into(), ..links.clone() };
            let page = release(&releases, "2099-01", &fine(TODAY, Some(self::advisories()), None), &Ok(links.into()), Vec::new());
            let Some(Node::Table(dropped)) = page.last() else { panic!("{page:?}") };
            let row = format!("{:?}", dropped.rows);
            [31, 33, 1, 2].map(|number| row.contains(&format!("text: \"#{number}\"")))
        };
        assert_eq!((related("acme/widget-fixes"), related("acme/other")), ([false, true, false, false], [false, true, true, true]));
        // A candidate's pull requests are only those that name it: one with a `fix` is refused.
        let fix = CONFIG.replace("  dropped:\n", "  candidates:\n  - {ghsa: GHSA-qqqq-qqqq-qqqq, fix: 40}\n  dropped:\n");
        assert_eq!(Releases::of_config(config(&fix), FORGE, "now").unwrap_err(), "candidate 1 of release 1 has a fix: a candidate's pull requests are those that name it");
    }

    #[test]
    fn the_releases_are_listed_each_linked_to() {
        let releases = releases();
        let list = list(&releases, &fine(TODAY, Some(advisories()), None));
        let Node::Table(table) = &list[0] else { panic!("{:?}", list[0]) };
        assert_eq!(table.rows.len(), 1);
        let row = format!("{:?}", table.rows[0]);
        // What the release page's details say: who leads it, its embargo and release days, and
        // its note.
        assert!(row.contains("#/security?release=2099-01") && row.contains("Tue 20 Jan"), "{row}");
        assert_eq!(table.head.iter().map(|head| head.text.as_str()).collect::<Vec<_>>(), ["Release", "Fix lead", "Release manager", "Embargo", "Release day", "Vulnerabilities", "Patches", "Note"]);
        // A square per advisory, coloured by whether it is ready, and a line of squares per
        // branch for the patches.
        assert!(row.contains("title: \"1 ") && row.contains("went: Failed"), "{row}");
        assert!(row.contains("Muted(\"main\")") && row.contains("1.1: 2 GHSA-cccc-cccc-cccc: not marked landed"), "{row}");
        assert!(row.contains("Dropped GHSA-zzzz-zzzz-zzzz") && row.contains("went: Other"), "{row}");
        // What a file lacks is said once, however many releases need it.
        let mut two = releases.clone();
        two.releases.push(Release { slug: "2099-02".into(), name: "2099 February".into(), ..releases.releases[0].clone() });
        let without = super::list(&two, &fine(TODAY, None, None));
        assert_eq!(without[0], Node::problem("No advisories."));
        assert!(matches!(&without[1], Node::Table(table) if table.rows.len() == 2), "{without:?}");
        // One whose day has passed is said to be late.
        let late = super::list(&releases, &fine("2099-01-21", Some(advisories()), None));
        assert!(format!("{late:?}").contains("Late: Tue 20 Jan") && !row.contains("Late"), "{late:?}");
        assert!(matches!(&super::list(&Releases::default(), &fine(TODAY, None, None))[0], Node::Table(table) if table.rows.is_empty()));
        assert_eq!((href(), href_of("2099-01")), ("#/security?view=releases".to_string(), "#/security?release=2099-01".to_string()));
    }

    #[test]
    fn a_release_has_a_page_of_its_own() {
        let releases = releases();
        let page = release(&releases, "2099-01", &fine(TODAY, Some(advisories()), None), &none(), Vec::new());
        let Node::Table(facts) = &page[0] else { panic!("{:?}", page[0]) };
        assert_eq!(facts.name, "facts");
        assert_eq!(facts.rows.len(), 4);
        assert_eq!(facts.rows[0][1], Cell::Of(vec![Node::Muted("–".into())]));
        // The progress grid, headed by the worst of its required squares: a row per advisory and
        // a square per check.
        assert!(matches!(&page[1], Node::Heading { text, state: Some(Going::Bad), .. } if text == "Vulnerabilities"), "{:?}", page[1]);
        let Node::Table(progress) = &page[2] else { panic!("{:?}", page[2]) };
        // By default, every check: the advisory's, the fix's, one per line (3 lines) and the
        // backports, between the order, advisory and CVE and the labels.
        assert_eq!((progress.rows.len(), progress.head.len(), progress.rows[0].len()), (2, 16, 16));
        // The pipeline: CVE, fix, review, main, backports, then the branches.
        let heads: Vec<&str> = progress.head.iter().map(|head| head.text.as_str()).collect();
        assert_eq!(heads[8..15], ["CVE", "fix", "review", "main", "bps", "1.2", "1.1"]);
        let squares = format!("{:?}", progress.rows);
        assert!(squares.contains("1 GHSA-abcd-1234-wxyz: backports: marked merged") && squares.contains("2 GHSA-cccc-cccc-cccc: backports: no backport for 1.1"), "{squares}");
        assert!(squares.contains("1 GHSA-abcd-1234-wxyz: main: marked landed") && squares.contains("2 GHSA-cccc-cccc-cccc: GHSA: It is not in the collected advisories"), "{squares}");
        assert!(squares.contains("went: Passed") && squares.contains("went: Failed"), "{squares}");
        // Each square links to where its subject can be seen. The advisory's checks link to it on
        // the forge, and whether it is complete to its page here.
        assert!(squares.contains("href: Some(\"#/security?advisory=GHSA-abcd-1234-wxyz\")"), "{squares}");
        assert!(squares.contains("href: Some(\"https://forge.example/acme/widget/security/advisories/GHSA-abcd-1234-wxyz\")"), "{squares}");
        // Each branch column links to the branch page when the release has a set.
        assert!(progress.head.iter().all(|head| head.href.is_none()));
        let made = crate::branches::tests::releases();
        let keys = keys(&made.releases[0]);
        let heads = format!("{:?}", super::heads(&made, &made.releases[0], &chosen(&made, &keys), &[]));
        assert!(heads.contains("href: Some(\"#/security?branch=fixes/main\")"), "{heads}");
        assert_eq!([short("main"), short("release/v1.40"), short("v2"), short("release/vintage")], ["main", "1.40", "2", "vintage"]);
        // Then the branches, and the dropped advisories.
        assert_eq!(page[3], Node::Heading { text: "Patches".into(), tone: Tone::Plain, state: None, why: None, href: None });
        assert_eq!(page[4], Node::note("The release has no branch set."));
        assert_eq!(page[5], Node::Heading { text: "Dropped".into(), tone: Tone::Aside, state: None, why: None, href: None });
        let Node::Table(dropped) = &page[6] else { panic!("{:?}", page[6]) };
        assert_eq!(dropped.rows.len(), 1);
        assert_eq!(page.len(), 7);
        // Nothing about advisories outside the release, and no generation time.
        assert!(!format!("{page:?}").contains("no release") && !format!("{page:?}").contains("UTC"));
        // An unknown slug gives an error and a link to the release list.
        let none = release(&releases, "nope", &fine(TODAY, None, None), &none(), Vec::new());
        assert_eq!(none[0], Node::problem("No release has the slug nope."));
    }

    #[test]
    fn the_changelog_is_a_path_in_the_repository() {
        let with = |path: &str| Releases::of_config(config(&format!("changelog: [\"{path}\", notes/]\n{CONFIG}")), FORGE, "now").map(|releases| releases.changelog);
        assert_eq!(with("/changelogs/current.yaml"), Ok(vec!["changelogs/current.yaml".to_string(), "notes".to_string()]));
        assert_eq!(with(" "), Ok(vec!["notes".to_string()]));
        for path in ["../elsewhere", "a//b", "a b"] {
            assert_eq!(with(path).unwrap_err(), "changelog 1 is not a path in the repository");
        }
    }
}
