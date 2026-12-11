//! What whatever updates the data says of it, in `manifest.json` under it, so that an open page
//! can keep up with it, fetching again only what changed:
//!
//! ```json
//! {"updated": "2026-12-07T20:26:00Z", "every": 900, "site": "<release>",
//!  "files": {"stats/month/2026-12.json": "<hash>", "stats/badge/main/status.json": "<hash>"}}
//! ```
//!
//! - `updated`: when it was last updated.
//! - `every`: how often it is, in seconds, as the page says.
//! - `site`: the release of the site, so that a page can say that there is a newer one.
//! - `files`: a hash of each file under the data, by its path there, as any which change it.
//!   All of those the page reads, as what is not there is taken to be gone.
//!
//! Without a manifest, a page does not look again.

use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Manifest {
    pub updated: String,
    pub every: u64,
    pub site: String,
    pub files: BTreeMap<String, String>,
}

/// How the files of a kind are named, under where they are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Named {
    /// There is one, `<at>.json`.
    One,
    /// One of each of what they are of, `<at><key>.json`.
    Each,
    /// As `Each`, of what is itself of something, so that its key has a `/`:
    /// `<at><of>/<key>.json`.
    EachOf,
}

/// A kind of file under the data which the page has: where its files are, and how they are
/// named. Which kinds a page has is which are registered with what fetches them, and not a list
/// which is kept here: those below are the ones there are so far.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kind {
    /// Where they are under the data: the directory, or the one file, without `.json`.
    pub at: &'static str,
    pub named: Named,
}

/// The report of a month.
pub const MONTHS: Kind = Kind { at: "stats/month/", named: Named::Each };
/// The test results of a month.
pub const TESTS: Kind = Kind { at: "junit/months/", named: Named::Each };
/// A badge of a branch, as `<branch>/<name>`.
pub const BADGES: Kind = Kind { at: "stats/badge/", named: Named::EachOf };
/// Who is on-call.
pub const ROTATION: Kind = Kind { at: "oncall/rotation", named: Named::One };
/// What whoever is on-call has to do.
pub const TASKS: Kind = Kind { at: "oncall/tasks", named: Named::One };

impl Kind {
    /// What a file is of, by its path under the data, if it is one of this kind, which of the
    /// one file of a kind is nothing.
    pub fn key(&self, path: &str) -> Option<String> {
        let json = path.strip_suffix(".json")?;
        match self.named {
            Named::One => (json == self.at).then(String::new),
            Named::Each => json.strip_prefix(self.at).map(String::from),
            Named::EachOf => json.strip_prefix(self.at).filter(|key| key.contains('/')).map(String::from),
        }
    }

    /// Whether a file could be of this kind and of another, as which of them it was would then
    /// be whichever was asked first.
    pub fn overlaps(&self, other: &Kind) -> bool {
        // Whether the one file of a kind is among those of a directory.
        let within = |file: &Kind, directory: &Kind| match file.at.strip_prefix(directory.at) {
            Some(key) => directory.named != Named::EachOf || key.contains('/'),
            None => false,
        };
        match (self.named, other.named) {
            (Named::One, Named::One) => self.at == other.at,
            (Named::One, _) => within(self, other),
            (_, Named::One) => within(other, self),
            // Either under the other, as what is under a directory is of it however deep.
            _ => self.at.starts_with(other.at) || other.at.starts_with(self.at),
        }
    }

    /// The path under the data of the file of something.
    pub fn path(&self, key: &str) -> String {
        match self.named {
            Named::One => format!("{}.json", self.at),
            Named::Each | Named::EachOf => format!("{}{key}.json", self.at),
        }
    }
}

/// Which of some kinds a file is, by its path under the data, and what it is of, if it is one
/// of them.
pub fn kind_of<'a>(kinds: impl IntoIterator<Item = &'a Kind>, path: &str) -> Option<(&'a Kind, String)> {
    kinds.into_iter().find_map(|kind| Some((kind, kind.key(path)?)))
}

impl Manifest {
    /// How often it is updated, as it is said: `every 10 minutes`, `every hour`, `every 2 hours`.
    pub fn cadence(&self) -> Option<String> {
        let minutes = self.every.div_ceil(60);
        Some(match minutes {
            0 => return None,
            1 => "every minute".to_string(),
            60 => "every hour".to_string(),
            m if m % 60 == 0 => format!("every {} hours", m / 60),
            m => format!("every {m} minutes"),
        })
    }

    pub fn parse(text: &str) -> Option<Manifest> {
        serde_json::from_str(text).ok()
    }

    /// The files which are new since the manifest before, as they were not listed in it.
    pub fn listed_since<'a>(&'a self, before: &Manifest) -> Vec<&'a str> {
        self.files.keys().filter(|path| !before.files.contains_key(*path)).map(String::as_str).collect()
    }

    /// The files which are new, or other, or gone, since the manifest before.
    pub fn changed<'a>(&'a self, before: &'a Manifest) -> Vec<&'a str> {
        let mut changed: Vec<&str> = self
            .files
            .iter()
            .filter(|(path, hash)| before.files.get(*path) != Some(*hash))
            .map(|(path, _)| path.as_str())
            .collect();
        changed.extend(before.files.keys().filter(|path| !self.files.contains_key(*path)).map(String::as_str));
        changed
    }
}

#[cfg(test)]
mod cadence {
    use super::Manifest;

    fn every(every: u64) -> Option<String> {
        Manifest { every, ..Manifest::default() }.cadence()
    }

    #[test]
    fn it_says_how_often() {
        assert_eq!(every(0), None);
        assert_eq!(every(60).as_deref(), Some("every minute"));
        assert_eq!(every(600).as_deref(), Some("every 10 minutes"));
        assert_eq!(every(900).as_deref(), Some("every 15 minutes"));
        assert_eq!(every(3600).as_deref(), Some("every hour"));
        assert_eq!(every(7200).as_deref(), Some("every 2 hours"));
        // Rounded up, to the minute.
        assert_eq!(every(90).as_deref(), Some("every 2 minutes"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(files: &[(&str, &str)]) -> Manifest {
        Manifest {
            updated: "2026-12-07T20:00:00Z".into(),
            every: 900,
            files: files.iter().map(|(p, h)| (p.to_string(), h.to_string())).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn what_changed_is_what_is_new_other_or_gone() {
        let before = manifest(&[("a.json", "1"), ("b.json", "2"), ("c.json", "3")]);
        let after = manifest(&[("a.json", "1"), ("b.json", "9"), ("d.json", "4")]);
        assert_eq!(after.changed(&before), vec!["b.json", "d.json", "c.json"]);
        assert!(before.changed(&before).is_empty());
        assert_eq!(after.listed_since(&before), vec!["d.json"]);
        let parsed = Manifest::parse(r#"{"updated": "x", "every": 900, "files": {"a.json": "1"}, "more": 1}"#).unwrap();
        assert_eq!(parsed.files.len(), 1);
        assert_eq!(parsed.site, "");
        assert_eq!(Manifest::parse("nope"), None);
    }

    #[test]
    fn files_are_what_the_page_has() {
        const KINDS: [&Kind; 5] = [&MONTHS, &TESTS, &BADGES, &ROTATION, &TASKS];
        let of = |path: &str| kind_of(KINDS, path).map(|(kind, key)| (*kind, key));
        assert_eq!(of("stats/month/2026-12.json"), Some((MONTHS, "2026-12".into())));
        assert_eq!(of("junit/months/2026-12.json"), Some((TESTS, "2026-12".into())));
        assert_eq!(of("stats/badge/release/v1.40/week.json"), Some((BADGES, "release/v1.40/week".into())));
        assert_eq!(of("oncall/rotation.json"), Some((ROTATION, String::new())));
        assert_eq!(of("oncall/tasks.json"), Some((TASKS, String::new())));
        assert_eq!(of("stats/badge/status.json"), None);
        assert_eq!(of("oncall/rotation.ics"), None);
        assert_eq!(of("oncall/rotation/more.json"), None);
        assert_eq!(of("junit/runs/2026-12-07/1.json"), None);
        for path in ["stats/month/2026-12.json", "junit/months/2026-12.json", "stats/badge/release/v1.40/week.json", "oncall/rotation.json", "oncall/tasks.json"] {
            let (kind, key) = of(path).unwrap();
            assert_eq!(kind.path(&key), path);
        }
        // Only of the kinds which it is asked of.
        assert_eq!(kind_of([&MONTHS], "oncall/tasks.json"), None);
    }

    #[test]
    fn kinds_are_not_where_another_is() {
        const KINDS: [&Kind; 5] = [&MONTHS, &TESTS, &BADGES, &ROTATION, &TASKS];
        for (i, kind) in KINDS.iter().enumerate() {
            for other in &KINDS[i + 1..] {
                assert!(!kind.overlaps(other) && !other.overlaps(kind), "{} and {}", kind.at, other.at);
            }
            assert!(kind.overlaps(kind));
        }
        let one = |at: &'static str| Kind { at, named: Named::One };
        let each = |at: &'static str| Kind { at, named: Named::Each };
        let both = |a: &Kind, b: &Kind| a.overlaps(b) && b.overlaps(a);
        let neither = |a: &Kind, b: &Kind| !a.overlaps(b) && !b.overlaps(a);
        // A directory under another, and a file in one.
        assert!(both(&each("stats/month/2026/"), &MONTHS));
        assert!(both(&one("stats/month/index"), &MONTHS));
        assert_eq!(MONTHS.key("stats/month/index.json").as_deref(), Some("index"));
        // A file is only of a directory of what is of something if it is that deep.
        assert!(both(&one("stats/badge/main/status"), &BADGES));
        assert!(neither(&one("stats/badge/status"), &BADGES));
        // Named alike, but no file is of both.
        assert!(neither(&one("oncall/tasks-done"), &TASKS));
        assert!(neither(&each("oncall/rotation/"), &ROTATION));
        assert_eq!(each("oncall/rotation/").key("oncall/rotation.json"), None);
    }
}
