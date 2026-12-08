//! What whatever updates the data says of it, in `manifest.json` under it, so that an open page
//! can keep up with it, fetching again only what changed:
//!
//! ```json
//! {"updated": "2026-12-07T20:26:00Z", "every": 900, "site": "<release>",
//!  "files": {"stats/month/2026-12.json": "<hash>", "stats/badge/main/status.json": "<hash>"}}
//! ```
//!
//! - `updated`: when it was last updated.
//! - `every`: how often it is, in seconds, so that the page looks again when it is next due.
//! - `site`: the release of the site, so that a page can say that there is a newer one.
//! - `files`: a hash of each file under the data, by its path there, as any which change it.
//!   All of those the page reads, as what is not there is taken to be gone.
//!
//! Without a manifest, a page does not look again.

use serde::Deserialize;
use std::collections::BTreeMap;

/// How long after an update is due it is looked for, as it takes a while.
const GRACE_MS: f64 = 60_000.0;
/// How long it is until it is looked for again, if it is not there yet, which doubles each time
/// it is still not there, up to the longest, as whatever updates it may have stopped.
const SOONER_MS: f64 = 30_000.0;
const LONGEST_MS: f64 = 300_000.0;

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Manifest {
    pub updated: String,
    pub every: u64,
    pub site: String,
    pub files: BTreeMap<String, String>,
}

/// What a file under the data is, as the page has it.
#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    /// The report of a month.
    Month(String),
    /// The test results of a month.
    Tests(String),
    /// A badge of a branch, as `<branch>/<name>`.
    Badge(String),
    /// Who is on-call.
    Rotation,
    /// What whoever is on-call has to do.
    Tasks,
}

impl Data {
    /// What a file is, by its path under the data, if it is one which the page has.
    pub fn of(path: &str) -> Option<Data> {
        let json = path.strip_suffix(".json")?;
        if let Some(month) = json.strip_prefix("stats/month/") {
            return Some(Data::Month(month.into()));
        }
        if let Some(month) = json.strip_prefix("junit/months/") {
            return Some(Data::Tests(month.into()));
        }
        if let Some(badge) = json.strip_prefix("stats/badge/") {
            return badge.contains('/').then(|| Data::Badge(badge.into()));
        }
        match json {
            "oncall/rotation" => Some(Data::Rotation),
            "oncall/tasks" => Some(Data::Tasks),
            _ => None,
        }
    }

    /// Its path under the data.
    pub fn path(&self) -> String {
        match self {
            Data::Month(month) => format!("stats/month/{month}.json"),
            Data::Tests(month) => format!("junit/months/{month}.json"),
            Data::Badge(badge) => format!("stats/badge/{badge}.json"),
            Data::Rotation => "oncall/rotation.json".into(),
            Data::Tasks => "oncall/tasks.json".into(),
        }
    }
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

    /// When the next update is due to be done, in milliseconds, from when it was `updated` (in
    /// milliseconds, as parsed), and how often it is, and a while for it to be done, if that is
    /// known.
    pub fn due(&self, updated: Option<f64>) -> Option<f64> {
        updated.filter(|_| self.every > 0).map(|updated| updated + self.every as f64 * 1000.0 + GRACE_MS)
    }

    /// How long until it is looked for again, in milliseconds: until the next update is due, or,
    /// if that has passed, sooner the fewer times it has been `missed` since, or, if when it is
    /// due is not known, the longest.
    pub fn next_look(&self, updated: Option<f64>, now: f64, missed: u32) -> f64 {
        match self.due(updated) {
            Some(due) if due > now => due - now,
            Some(_) => (SOONER_MS * 2f64.powi(missed.min(16) as i32)).min(LONGEST_MS),
            None => LONGEST_MS,
        }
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
        assert_eq!(Data::of("stats/month/2026-12.json"), Some(Data::Month("2026-12".into())));
        assert_eq!(Data::of("junit/months/2026-12.json"), Some(Data::Tests("2026-12".into())));
        assert_eq!(Data::of("stats/badge/release/v1.40/week.json"), Some(Data::Badge("release/v1.40/week".into())));
        assert_eq!(Data::of("oncall/rotation.json"), Some(Data::Rotation));
        assert_eq!(Data::of("oncall/tasks.json"), Some(Data::Tasks));
        assert_eq!(Data::of("stats/badge/status.json"), None);
        assert_eq!(Data::of("oncall/rotation.ics"), None);
        assert_eq!(Data::of("junit/runs/2026-12-07/1.json"), None);
        for path in ["stats/month/2026-12.json", "junit/months/2026-12.json", "stats/badge/release/v1.40/week.json", "oncall/rotation.json", "oncall/tasks.json"] {
            assert_eq!(Data::of(path).unwrap().path(), path);
        }
    }

    #[test]
    fn it_is_looked_for_when_it_is_due_then_sooner() {
        let m = manifest(&[]);
        let updated = 1_000_000.0;
        let due = updated + 900_000.0 + GRACE_MS;
        // Before it is due, until it is.
        assert_eq!(m.next_look(Some(updated), updated + 1000.0, 0), due - updated - 1000.0);
        // Once it is, and is not there, sooner, then less so, up to the longest.
        assert_eq!(m.next_look(Some(updated), due + 1.0, 0), SOONER_MS);
        assert_eq!(m.next_look(Some(updated), due + 1.0, 1), SOONER_MS * 2.0);
        assert_eq!(m.next_look(Some(updated), due + 1.0, 30), LONGEST_MS);
        // When it is not known when it is next, the longest.
        assert_eq!(m.next_look(None, 0.0, 0), LONGEST_MS);
        assert_eq!(Manifest { every: 0, ..m.clone() }.next_look(Some(updated), 0.0, 0), LONGEST_MS);
        assert_eq!(m.due(Some(updated)), Some(due));
        assert_eq!(m.due(None), None);
    }
}
