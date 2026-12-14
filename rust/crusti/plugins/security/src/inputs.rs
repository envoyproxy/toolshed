//! The files the pages read, and what is known from each, by one rule: a file is loaded, or
//! there is a note of why what it has is not known, as it is on its way, missing, or cannot be
//! read. So that nothing is said to be "none" that is only not known.
//!
//! One that is loaded can still be wrong: an old copy, too old, or made from other releases than
//! those that are shown. The pages warn of that, and nothing is done by such a file
//! (`Inputs::relied`).

use super::branches::{self, BRANCHES, Branches};
use super::linked::{self, LINKED, Linked};
use super::patchset::{self, PATCHES, Patches};
use super::releases::{self, RELEASES, Release, Releases};
use super::verdict::{Is, Mark};
use super::{ADVISORIES, ADVISORIES_FILES, Advisories, SCHEMA};
use crusti_sdk::core::{self, LABELS};
use crusti_sdk::data::{self, Fetched};
use crusti_sdk::labels::{Labels, READS};
use crusti_sdk::model::seconds_of;
use crusti_sdk::view::{Node, View};
use serde::{Deserialize, de::DeserializeOwned};
use std::rc::Rc;

/// What a file has, or a note of why that is not known.
pub type Input<T> = Result<Rc<T>, Box<Node>>;

/// What to do about a file that a site is to have, and that is not right.
const CHECK: &str = "Check the job that builds the site";
/// What to do about files that were made apart.
pub const REBUILD: &str = "The next rebuild of the site may fix it. If not, the job that builds the site has to make both again, from the same commits";

/// After how many days a file is said to be old, unless the releases say
/// (`Releases::fresh_days`). Each is to be made at least daily, but for the labels.
pub const OLD: u32 = 2;

/// How many seconds a reader's clock can be behind the one of what collected a file.
const AHEAD: i64 = 5 * 60;

/// A file that the pages read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    Advisories,
    Linked,
    Labels,
    Releases,
    Branches,
    Patches,
}

impl File {
    const ALL: [File; 6] = [File::Advisories, File::Linked, File::Labels, File::Releases, File::Branches, File::Patches];

    /// What it is of, as the pages call it.
    fn called(self) -> &'static str {
        match self {
            File::Advisories => "advisories",
            File::Linked => "issues and pull requests",
            File::Labels => "labels",
            File::Releases => "releases",
            File::Branches => "branches",
            File::Patches => "patches",
        }
    }

    /// Where it is, on the site.
    pub fn path(self) -> String {
        let at = match self {
            File::Advisories => ADVISORIES_FILES.at,
            File::Linked => linked::LINKED_FILES.at,
            File::Labels => "labels",
            File::Releases => releases::RELEASES_FILES.at,
            File::Branches => branches::BRANCHES_FILES.at,
            File::Patches => patchset::PATCHES_FILES.at,
        };
        format!("{at}.json")
    }

    /// What it has a list of.
    fn lists(self) -> &'static str {
        match self {
            File::Branches => "commits on the patch branches",
            of => of.called(),
        }
    }

    /// What a page lacks without it.
    fn without(self) -> &'static str {
        match self {
            File::Advisories => "The advisories are missing from this page",
            File::Linked => "The issues and pull requests of each advisory are missing from this page",
            File::Labels => "The labels are missing from this page, so what they sign off is not counted",
            File::Releases => "The releases are missing from this page",
            File::Branches => "What is on the patch branches is missing from this page, so whether a release is ready cannot be told",
            File::Patches => "What the patches say is missing from this page, so whether a release is ready cannot be told",
        }
    }

    /// What of a page may not be right if it is not.
    fn shows(self) -> &'static str {
        match self {
            File::Advisories => "The advisories",
            File::Linked => "The issues and pull requests of each advisory",
            File::Labels => "The labels",
            File::Releases => "The releases",
            File::Branches => "What this page says of the patch branches",
            File::Patches => "What this page says of the patches",
        }
    }

    fn kind(self) -> &'static str {
        match self {
            File::Advisories => ADVISORIES.0,
            File::Linked => LINKED.0,
            File::Labels => LABELS,
            File::Releases => RELEASES.0,
            File::Branches => BRANCHES.0,
            File::Patches => PATCHES.0,
        }
    }
}

/// All the files, as they are now.
pub struct Inputs {
    pub advisories: Input<Advisories>,
    pub linked: Input<Linked>,
    pub labels: Input<Labels>,
    pub releases: Input<Releases>,
    pub branches: Input<Branches>,
    pub patches: Input<Patches>,
    /// Now, to the minute, in seconds from 1970, once the core has said.
    pub now: Option<i64>,
}

impl Inputs {
    pub fn read() -> Inputs {
        let advisories = advisories();
        Inputs {
            advisories,
            linked: read(File::Linked, |linked: &Linked| linked.schema, &[linked::SCHEMA]),
            labels: read(File::Labels, |labels: &Given| labels.0.schema, &READS).map(|labels| labels.0.clone()),
            releases: releases(),
            branches: read(File::Branches, |branches: &Branches| branches.schema, &[branches::SCHEMA]),
            patches: read(File::Patches, |patches: &Patches| patches.schema, &[patchset::SCHEMA]),
            now: now(),
        }
    }

    /// The files as a button is pressed at this time, which the core says to the millisecond
    /// (`slot::Message`).
    pub fn at(now: &str) -> Inputs {
        Inputs { now: pressed(now), ..Inputs::read() }
    }

    /// The repository of the advisories. Empty if it is not known.
    pub fn repo(&self) -> &str {
        self.advisories.as_ref().map_or("", |advisories| &advisories.repo)
    }

    /// The files that a site is to have. The branches and their patches are asked only for
    /// a release that is made from some and is still to come.
    fn files(&self) -> impl Iterator<Item = File> {
        let tracked = self.releases.as_ref().is_ok_and(|releases| releases.releases.iter().any(Release::tracked));
        File::ALL.into_iter().filter(move |file| !matches!(file, File::Branches | File::Patches) || tracked)
    }

    /// Why what a file has is not known, if it is not.
    pub fn note(&self, file: File) -> Option<&Node> {
        let note = match file {
            File::Advisories => self.advisories.as_ref().err(),
            File::Linked => self.linked.as_ref().err(),
            File::Labels => self.labels.as_ref().err(),
            File::Releases => self.releases.as_ref().err(),
            File::Branches => self.branches.as_ref().err(),
            File::Patches => self.patches.as_ref().err(),
        };
        note.map(|note| &**note)
    }

    /// When a file was made, if it is loaded.
    fn time(&self, file: File) -> Option<&str> {
        match file {
            File::Advisories => self.advisories.as_ref().ok().map(|of| of.generated.as_str()),
            File::Linked => self.linked.as_ref().ok().map(|of| of.generated.as_str()),
            File::Labels => self.labels.as_ref().ok().map(|of| of.generated.as_str()),
            File::Releases => self.releases.as_ref().ok().map(|of| of.generated.as_str()),
            File::Branches => self.branches.as_ref().ok().map(|of| of.generated.as_str()),
            File::Patches => self.patches.as_ref().ok().map(|of| of.generated.as_str()),
        }
    }

    /// What is wrong with a file that is loaded, if anything: it changed and could not be fetched
    /// again, it was made too long ago, or at no time that can be right, or it was made from
    /// other releases. The labels are written only as they change, so they are never too old.
    fn doubts(&self, file: File) -> Vec<Mark> {
        let Some(time) = self.time(file) else { return Vec::new() };
        let of = match file {
            File::Branches => self.branches.as_ref().ok().map(|of| &of.releases),
            File::Patches => self.patches.as_ref().ok().map(|of| &of.releases),
            _ => None,
        };
        let made = of.zip(self.releases.as_ref().ok()).and_then(|(of, releases)| made_from(file, of, &releases.digest()));
        let aged = if file == File::Labels { None } else { aged(file, time, days(&self.releases), self.now) };
        [changed(file), aged, made].into_iter().flatten().collect()
    }

    /// Whether what a file has can be relied on: it is loaded, and nothing is wrong with it. If
    /// not, why.
    pub fn relied(&self, file: File) -> Mark {
        match self.note(file) {
            None => {}
            Some(Node::Fetching(what)) => return Mark::new(Is::Unknown, format!("Still fetching {what}")),
            Some(Node::Note { text, .. }) => return Mark::new(Is::Unknown, text.as_str()),
            Some(_) => return Mark::new(Is::Unknown, file.without()),
        }
        let mut doubts = self.doubts(file);
        if file != File::Labels && self.now.is_none() {
            doubts.push(Mark::new(Is::Unknown, format!("{} may be out of date: this page does not know what time it is, so it cannot tell how old {} is. Reload the page", file.shows(), file.path())));
        }
        Mark::worst(std::iter::once(&Mark::new(Is::Done, "")).chain(&doubts))
    }

    /// Whether a file is still on its way.
    pub fn loading(&self, file: File) -> bool {
        matches!(self.note(file), Some(Node::Fetching(_)))
    }

    /// What is wrong with a file that is loaded, if anything: the worst, as one line is enough.
    fn doubt(&self, file: File) -> Option<Mark> {
        Some(Mark::worst(&self.doubts(file))).filter(|doubt| doubt.is > Is::Done)
    }

    /// What there is to say of one file above what is shown of it: why it is not there, or what
    /// is wrong with it.
    pub fn said(&self, file: File) -> View {
        match self.note(file) {
            Some(note) => vec![note.clone()],
            None => self.doubt(file).iter().map(|doubt| Node::problem(doubt.sentence())).collect(),
        }
    }

    /// What is wrong with each file that is loaded, a line each. `branches` is whether the page
    /// shows anything of what is on them.
    pub fn warnings(&self, branches: bool) -> View {
        self.files().filter(|file| branches || !matches!(file, File::Branches | File::Patches)).filter_map(|file| self.doubt(file)).map(|doubt| Node::problem(doubt.sentence())).collect()
    }

    /// Why what each file has is not known, for those of which it is not. Those of `but` are left
    /// out, as the page says it of them itself (`absent`).
    pub fn unknown(&self, but: &[&str]) -> View {
        self.files().filter(|file| !but.contains(&file.called())).filter_map(|file| self.note(file)).cloned().collect()
    }

    /// Which of the files but the advisories there are none of, as on a site of only what is
    /// published.
    pub fn absent(&self) -> Vec<&'static str> {
        self.files().filter(|file| *file != File::Advisories && self.note(*file) == Some(&no_file(*file))).map(File::called).collect()
    }

    /// Whether the site is to have releases. One of only what is published has none if there is no
    /// file of them, of their branches or of their patches, as all of those have what is not
    /// published. On any other site a file that is not there is one that should be.
    pub fn releasing(&self) -> bool {
        let none = |file: File| self.loading(file) || self.note(file) == Some(&no_file(file));
        !(self.advisories.as_ref().is_ok_and(|advisories| !advisories.unpublished) && [File::Releases, File::Branches, File::Patches].into_iter().all(none))
    }

    /// When each file was collected, in words.
    pub fn collected(&self) -> String {
        let said: Vec<String> = self.files().map(|file| format!("{} {}", file.called(), self.time(file).map_or("not known".into(), at))).collect();
        said.join(", ")
    }
}

/// The advisories alone, which are what the header needs.
pub fn advisories() -> Input<Advisories> {
    read(File::Advisories, |advisories: &Advisories| advisories.schema, &[SCHEMA])
}

/// The releases alone.
pub fn releases() -> Input<Releases> {
    read(File::Releases, |releases: &Releases| releases.schema, &[releases::SCHEMA])
}

/// The second of a press, whose time can have a part of one: `2099-01-02T03:04:05.678Z`.
fn pressed(now: &str) -> Option<i64> {
    match now.strip_suffix('Z').and_then(|time| time.split_once('.')) {
        Some((time, part)) if !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()) => seconds_of(&format!("{time}Z")),
        _ => seconds_of(now),
    }
}

/// Now, to the minute, once the core has said.
pub fn now() -> Option<i64> {
    seconds_of(&format!("{}:00Z", core::minute()?))
}

/// What there is to warn of the advisories in the header, which is what the pages do. A site of
/// only what is published has no releases to say how old they can be.
pub fn warned(advisories: &Advisories) -> Vec<String> {
    let days = if advisories.unpublished { days(&releases()) } else { OLD };
    [changed(File::Advisories), aged(File::Advisories, &advisories.generated, days, now())].into_iter().flatten().map(|doubt| doubt.sentence()).take(1).collect()
}

/// After how many days a file is old.
fn days(releases: &Input<Releases>) -> u32 {
    releases.as_ref().ok().and_then(|releases| releases.fresh_days).unwrap_or(OLD)
}

/// That a file is an old copy, if it is.
fn changed(file: File) -> Option<Mark> {
    data::old(file.kind(), "").then(|| Mark::new(Is::Stale, format!("{} may be out of date: a newer {} could not be fetched, so this is from the one before it. Reload the page. If this stays, check the site", file.shows(), file.path())))
}

/// That a file was made too long ago, or that when is not known, if so.
fn aged(file: File, time: &str, days: u32, now: Option<i64>) -> Option<Mark> {
    let what = format!("{} may be out of date: {}", file.shows(), file.path());
    let Some(then) = seconds_of(time) else { return Some(Mark::new(Is::Unknown, format!("{what} does not say when it was collected. {CHECK}"))) };
    match now? - then {
        old if old >= i64::from(days) * 86_400 => Some(Mark::new(Is::Stale, format!("{what} was last collected {} ago, at {}. {CHECK}", match old / 86_400 { 1 => "1 day".to_string(), days => format!("{days} days") }, at(time)))),
        old if old < -AHEAD => Some(Mark::new(Is::Unknown, format!("{what} says that it was collected at {}, which is still to come. Check the clock of the job that builds the site", at(time)))),
        _ => None,
    }
}

/// That a file was made from other releases than those there are, or does not say from which, if
/// so. Both are said by their digest (`Releases::digest`).
fn made_from(file: File, of: &str, now: &str) -> Option<Mark> {
    let what = format!("{} may be wrong: {}", file.shows(), file.path());
    let releases = File::Releases.path();
    let again = format!("The next rebuild of the site may fix it. If not, the job that builds the site has to make {} after {releases}", file.path());
    match of {
        "" => Some(Mark::new(Is::Unknown, format!("{what} does not say which releases it was made for. {again}"))),
        of if of != now => Some(Mark::new(Is::Inconsistent, format!("{what} was made for other releases than those in {releases}. {again}"))),
        _ => None,
    }
}

/// That a page lacks what a file would have, as there is none.
fn no_file(file: File) -> Node {
    Node::note(format!("{}: this site has no list of {} ({}). The job that builds the site has to collect it.", file.without(), file.lists(), file.path()))
}

/// A file the core has fetched, if it is of a schema that is read.
fn read<T: DeserializeOwned + 'static>(file: File, schema: fn(&T) -> u32, reads: &[u32]) -> Input<T> {
    let lacks = |why: String| Node::problem(format!("{}: {} {why}.", file.without(), file.path()));
    Err(Box::new(match data::fetched::<T>(file.kind(), "") {
        Fetched::Loaded(of) if reads.contains(&schema(&of)) => return Ok(of),
        Fetched::Loaded(of) => lacks(format!("has version {} of its format, which this page cannot read. The site and the job that makes the file have to use the same version of the security plugin", schema(&of))),
        Fetched::Loading => Node::Fetching(format!("the {}", file.called())),
        Fetched::Missing => no_file(file),
        Fetched::Unreadable | Fetched::Failed => lacks(format!("could not be fetched or read. Reload the page. If this stays, the next rebuild of the site may fix it. If not, {}", CHECK.replacen('C', "c", 1))),
    }))
}

/// The labels, if the file says what has which. One that does not say it would read as if nothing
/// had any, and no label that a review found issues would be known of.
struct Given(Rc<Labels>);

impl<'de> Deserialize<'de> for Given {
    fn deserialize<D: serde::Deserializer<'de>>(file: D) -> Result<Given, D::Error> {
        use serde::de::Error;
        let file = serde_json::Value::deserialize(file)?;
        let reads = file.get("schema").is_some_and(|schema| READS.iter().any(|read| schema == read));
        if reads && !file.get("given").is_some_and(serde_json::Value::is_array) {
            return Err(D::Error::missing_field("given"));
        }
        serde_json::from_value(file).map(|labels| Given(Rc::new(labels))).map_err(D::Error::custom)
    }
}

/// A time to the minute, or that it is not known.
pub fn at(time: &str) -> String {
    if seconds_of(time).is_some() { format!("{} UTC", crusti_sdk::model::when(time)) } else { "at a time that is not known".into() }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crusti_sdk::data::{Given, give, give_as};

    /// The files as they are when those of the advisories are loaded, collected at the same time,
    /// today, with no release yet.
    pub fn inputs(advisories: Advisories, linked: Linked) -> Inputs {
        Inputs { advisories: Ok(Rc::new(advisories)), linked: Ok(Rc::new(linked)), labels: Ok(Rc::default()), releases: Ok(Rc::new(Releases { generated: "2099-02-02T10:20:30Z".into(), ..Releases::default() })), branches: Err(Box::new(no_file(File::Branches))), patches: Err(Box::new(no_file(File::Patches))), now: seconds_of("2099-02-02T10:20:00Z") }
    }

    #[test]
    fn labels_that_do_not_say_what_has_them_are_not_known() {
        for (file, known) in [(r#"{"schema": 1, "given": []}"#, true), (r#"{"schema": 1}"#, false), (r#"{"schema": 1, "given": null}"#, false), (r#"{"schema": 1, "labels": []}"#, false), ("[]", false)] {
            give(LABELS, "", Given::Loaded(file.into()));
            assert_eq!(Inputs::read().labels.is_ok(), known, "{file}");
        }
    }

    #[test]
    fn a_press_has_a_time_with_or_without_a_part_of_a_second() {
        let at = seconds_of("2099-01-02T03:04:05Z");
        assert!(at.is_some());
        assert_eq!((pressed("2099-01-02T03:04:05.678Z"), pressed("2099-01-02T03:04:05Z")), (at, at));
        for no in ["", "2099-01-02T03:04:05.Z", "2099-01-02T03:04:05.6x8Z", "2099-01-02T03:04:05.678", "2099-01-02.678Z"] {
            assert_eq!(pressed(no), None, "{no}");
        }
    }

    /// Gives the core's time, to the minute.
    pub fn at_minute(minute: &str) {
        give(core::MINUTE, "", Given::Loaded(format!("{minute:?}")));
    }

    /// The kinds of the files, and what each is called.
    const KINDS: [(&str, &str); 6] = [(ADVISORIES.0, "advisories"), (LINKED.0, "issues and pull requests"), (LABELS, "labels"), (RELEASES.0, "releases"), (BRANCHES.0, "branches"), (PATCHES.0, "patches")];

    /// What a file says, if it is good. The releases have one that is still to come.
    fn good(kind: &str) -> String {
        let mut releases = Releases { schema: releases::SCHEMA, generated: "2099-02-02T10:20:30Z".into(), ..Releases::default() };
        releases.releases.push(Release { set: Some("fixes".into()), ..Release::default() });
        match kind {
            kind if kind == RELEASES.0 => serde_json::to_string(&releases).unwrap(),
            kind if kind == BRANCHES.0 => serde_json::to_string(&Branches { schema: branches::SCHEMA, generated: releases.generated.clone(), releases: releases.digest(), ..Branches::default() }).unwrap(),
            kind if kind == PATCHES.0 => serde_json::to_string(&Patches { schema: patchset::SCHEMA, generated: releases.generated.clone(), releases: releases.digest(), ..Patches::default() }).unwrap(),
            // They are written only as they change.
            kind if kind == LABELS => r#"{"schema": 1, "generated": "2098-02-02T10:20:30Z", "given": []}"#.into(),
            _ => r#"{"schema": 1, "generated": "2099-02-02T10:20:30Z"}"#.into(),
        }
    }

    /// Gives the core's copies of the files, all good, but for the one that is said.
    fn given(but: Option<(&str, Given)>) {
        for (kind, _) in KINDS {
            let text = good(kind);
            let given = but.as_ref().filter(|(of, _)| *of == kind).map(|(_, given)| given.clone());
            give_as(kind, "", given.unwrap_or(Given::Loaded(text)), false);
        }
    }

    #[test]
    fn each_file_is_loaded_or_there_is_why_it_is_not() {
        at_minute("2099-02-03T00:00");
        given(None);
        let all = Inputs::read();
        assert!(all.unknown(&[]).is_empty() && all.warnings(true).is_empty(), "{:?}", all.warnings(true));
        assert_eq!(all.collected(), "advisories 2099-02-02 10:20 UTC, issues and pull requests 2099-02-02 10:20 UTC, labels 2098-02-02 10:20 UTC, releases 2099-02-02 10:20 UTC, branches 2099-02-02 10:20 UTC, patches 2099-02-02 10:20 UTC");
        // One that is good but for its schema.
        let other = |kind: &str| {
            let mut of: serde_json::Value = serde_json::from_str(&good(kind)).unwrap();
            of["schema"] = 99.into();
            of.to_string()
        };
        for (kind, what) in KINDS {
            let file = File::ALL.into_iter().find(|file| file.called() == what).unwrap();
            let (lacks, path) = (file.without(), file.path());
            let unread = format!("{lacks}: {path} could not be fetched or read. Reload the page. If this stays, the next rebuild of the site may fix it. If not, check the job that builds the site.");
            for (state, says) in [
                (Given::Loading, Node::Fetching(format!("the {what}"))),
                (Given::Missing, Node::note(format!("{lacks}: this site has no list of {} ({path}). The job that builds the site has to collect it.", if kind == BRANCHES.0 { "commits on the patch branches" } else { what }))),
                (Given::Unreadable, Node::problem(unread.clone())),
                (Given::Failed, Node::problem(unread.clone())),
                (Given::Loaded(other(kind)), Node::problem(format!("{lacks}: {path} has version 99 of its format, which this page cannot read. The site and the job that makes the file have to use the same version of the security plugin."))),
            ] {
                given(Some((kind, state)));
                let all = Inputs::read();
                assert_eq!(all.unknown(&[]), std::slice::from_ref(&says));
                // What is not known is said of the file alone too, and nothing is done by it.
                assert_eq!((all.said(file), all.relied(file).is, all.loading(file)), (vec![says.clone()], Is::Unknown, matches!(says, Node::Fetching(_))));
                // Without the releases nothing is asked of the branches and patches.
                let collected = all.collected();
                assert!(collected.contains(&format!("{what} not known")) && collected.contains("branches") == (kind != RELEASES.0), "{collected}");
            }
        }
        // The issues and pull requests can be of another repository than the advisories.
        given(Some((LINKED.0, Given::Loaded(r#"{"schema": 1, "generated": "2099-02-02T10:20:30Z", "repo": "acme/other"}"#.into()))));
        let all = Inputs::read();
        assert!(all.unknown(&[]).is_empty() && all.warnings(true).is_empty() && all.linked.unwrap().repo == "acme/other");
    }

    #[test]
    fn a_site_of_only_what_is_published_has_releases_only_if_there_is_a_file_of_them() {
        use crate::plugin;
        use crusti_sdk::slot::Page;
        at_minute("2099-02-03T00:00");
        let advisories = |unpublished: bool| Given::Loaded(serde_json::json!({"schema": 1, "generated": "2099-02-02T10:20:30Z", "unpublished": unpublished}).to_string());
        // Whether the pages have the tabs, the column and the filter for releases.
        let shown = |unpublished: bool, files: [Given; 3]| {
            given(Some((ADVISORIES.0, advisories(unpublished))));
            for (kind, file) in [RELEASES.0, BRANCHES.0, PATCHES.0].into_iter().zip(files) {
                give(kind, "", file);
            }
            let of = |query: &[(&str, &str)]| format!("{:?}", plugin::page(&Page { query: query.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect(), ..Page::default() }).unwrap());
            let page = of(&[]);
            assert_eq!([page.contains("text: \"Calendar\""), page.contains("text: \"Release\""), page.contains("Ready for its release (")], [Inputs::read().releasing(); 3], "{page}");
            // The page of releases is there whoever asks for it, and says what is known.
            assert!(of(&[("view", "releases")]).contains("text: \"Calendar\""));
            Inputs::read().releasing()
        };
        let none = || [Given::Missing, Given::Missing, Given::Missing];
        assert!(!shown(false, none()));
        // Nothing of them is shown for a moment while they are asked for.
        assert!(!shown(false, [Given::Loading, Given::Missing, Given::Loading]));
        // One that is there, or cannot be read, is of a site that has them.
        for file in [Given::Failed, Given::Unreadable, Given::Loaded("{".into())] {
            for at in 0..3 {
                let mut files = none();
                files[at] = file.clone();
                assert!(shown(false, files), "{at} {file:?}");
            }
        }
        // Where what is unpublished is collected, one that is not there is missed.
        assert!(shown(true, none()));
        assert!(format!("{:?}", plugin::page(&Page::default())).contains("The releases are missing from this page: this site has no list of releases (security/releases.json). The job that builds the site has to collect it."));
        // So it is if the advisories are not known.
        give(ADVISORIES.0, "", Given::Failed);
        assert!(Inputs::read().releasing());
    }

    #[test]
    fn what_is_old_is_said() {
        let warned = |minute: &str| {
            at_minute(minute);
            Inputs::read().warnings(true).iter().map(|note| format!("{note:?}")).collect::<Vec<_>>()
        };
        given(None);
        // The limit is to the minute. Labels have none.
        assert!(warned("2099-02-04T10:20").is_empty());
        let old = warned("2099-02-04T10:21");
        assert!(old.len() == 5 && old[0].contains("The advisories may be out of date: security/advisories.json was last collected 2 days ago, at 2099-02-02 10:20 UTC. Check the job that builds the site.") && old[1].contains("security/linked.json was"), "{old:?}");
        // A clock can be a few minutes behind, and no more.
        assert!(warned("2099-02-02T10:16").is_empty());
        let early = warned("2099-02-02T10:15");
        assert!(early.len() == 5 && early[0].contains("security/advisories.json says that it was collected at 2099-02-02 10:20 UTC, which is still to come") && early[1].contains("security/linked.json says"), "{early:?}");
        for generated in ["now", ""] {
            given(Some((ADVISORIES.0, Given::Loaded(format!(r#"{{"schema": 1, "generated": "{generated}"}}"#)))));
            let undated = warned("2099-02-03T00:00");
            assert!(undated.len() == 1 && undated[0].contains("security/advisories.json does not say when it was collected"), "{undated:?}");
        }
        for file in File::ALL {
            let kind = file.kind();
            given(None);
            give_as(kind, "", Given::Loaded(good(kind)), true);
            let old = warned("2099-02-03T00:00");
            assert!(old.len() == 1 && old[0].contains(&format!("{} may be out of date: a newer {} could not be fetched", file.shows(), file.path())), "{old:?}");
        }
    }

    #[test]
    fn the_releases_say_how_old_a_file_can_be() {
        let mut releases: Releases = serde_json::from_str(&good(RELEASES.0)).unwrap();
        let advisories = |unpublished| Advisories { generated: "2099-02-02T10:20:30Z".into(), unpublished, ..Advisories::default() };
        for (days, fine, old, says) in [(1, "2099-02-03T10:20", "2099-02-03T10:21", "collected 1 day ago"), (3, "2099-02-05T10:20", "2099-02-05T10:21", "collected 3 days ago")] {
            releases.fresh_days = Some(days);
            given(Some((RELEASES.0, Given::Loaded(serde_json::to_string(&releases).unwrap()))));
            at_minute(fine);
            assert!(Inputs::read().warnings(true).is_empty() && warned(&advisories(true)).is_empty());
            at_minute(old);
            let said = format!("{:?}", Inputs::read().warnings(true));
            assert_eq!(said.matches(says).count(), 5, "{said}");
            // The header goes by the same, but where there are no releases to ask.
            assert!(warned(&advisories(true))[0].contains(says));
            assert_eq!(warned(&advisories(false)).len(), usize::from(days == 3));
        }
    }

    #[test]
    fn a_file_has_one_line_and_only_on_the_pages_that_use_it() {
        // Old, and made for other releases: the worse of the two is said.
        at_minute("2099-02-09T00:00");
        let mut of: serde_json::Value = serde_json::from_str(&good(BRANCHES.0)).unwrap();
        of["releases"] = "0000000000000000".into();
        given(Some((BRANCHES.0, Given::Loaded(of.to_string()))));
        let shown = |query: &[(&str, &str)]| format!("{:?}", crate::plugin::page(&crusti_sdk::slot::Page { query: query.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect(), ..Default::default() }).unwrap());
        let all = shown(&[]);
        assert!(all.matches("What this page says of the patch branches may be wrong").count() == 1 && !all.contains("the patch branches may be out of date"), "{all}");
        // The page of an advisory that is in no release says nothing of what is on the branches.
        let one = shown(&[("advisory", "GHSA-aaaa-aaaa-aaaa")]);
        assert!(one.contains("The releases may be out of date") && !one.contains("the patch branches may"), "{one}");
        // Nor does the calendar, of anything but the releases.
        let calendar = shown(&[("view", "calendar")]);
        assert!(calendar.contains("The releases may be out of date") && calendar.matches(" may be ").count() == 1, "{calendar}");
    }

    #[test]
    fn what_is_made_from_other_releases_is_not_relied_on() {
        at_minute("2099-02-03T00:00");
        for file in [File::Branches, File::Patches] {
            given(None);
            assert_eq!(Inputs::read().relied(file).is, Is::Done);
            let (what, path) = (file.shows(), file.path());
            let again = format!("The next rebuild of the site may fix it. If not, the job that builds the site has to make {path} after security/releases.json.");
            for (digest, says, is) in [("", format!("{what} may be wrong: {path} does not say which releases it was made for. {again}"), Is::Unknown), ("0000000000000000", format!("{what} may be wrong: {path} was made for other releases than those in security/releases.json. {again}"), Is::Inconsistent)] {
                let mut of: serde_json::Value = serde_json::from_str(&good(file.kind())).unwrap();
                of["releases"] = digest.into();
                given(Some((file.kind(), Given::Loaded(of.to_string()))));
                let all = Inputs::read();
                assert_eq!((all.warnings(true), all.relied(file).is), (vec![Node::problem(says)], is));
            }
        }
    }
}
