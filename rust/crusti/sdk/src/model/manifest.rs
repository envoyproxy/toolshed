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
//!   Any hash will do for that. If it is the file's MD5 in base64, which is what a bucket
//!   gives, the page can also tell that a file it already has is the one listed, from the
//!   file's `ETag`, and does not fetch it again when it first reads the manifest. The year
//!   index (`stats/year/<YYYY>.json`) is used only for the months whose listed hash is the
//!   base64 MD5 of the report's bytes, as `yearindex` writes it; with any other hash the page
//!   fetches the reports.
//!   All of those the page reads of a kind, if any of it: one which is not there is then taken
//!   to be gone. Naming none of a kind says nothing of which there are of it.
//!
//! Without a manifest, a page does not look again.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Manifest {
    pub updated: String,
    pub every: u64,
    pub site: String,
    pub files: BTreeMap<String, String>,
}

/// A kind of data which the pages have, by its name, which is all that is known of it by what
/// reads it: where it is from, and how it is kept there, is its source's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Kind(pub &'static str);

/// The report of a month.
pub const MONTHS: Kind = Kind("reports");
/// A badge of a branch, as `<branch>/<name>`.
pub const BADGES: Kind = Kind("badges");
/// The index of a year (`year`).
pub const YEARS: Kind = Kind("years");

/// Something of a kind: which kind, by its name, and what it is of, which of a kind there is one
/// of is nothing. As plain text, as it is what a source is asked for, and says has changed.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct What {
    pub kind: String,
    pub key: String,
}

impl Kind {
    pub fn of(&self, key: &str) -> What {
        What { kind: self.0.into(), key: key.into() }
    }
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

/// The files of a kind which is kept as files under the data: where they are, and how they are
/// named.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Files {
    /// Where they are under the data: the directory, or the one file, without `.json`.
    pub at: &'static str,
    pub named: Named,
}

/// Where the reports of months are.
pub const MONTHS_AT: Files = Files { at: "stats/month/", named: Named::Each };
/// Where the indexes of years are.
pub const YEARS_AT: Files = Files { at: "stats/year/", named: Named::Each };

/// Where the core's own kinds are kept. A plugin says where its kinds are when it registers
/// them with the file source.
pub const FILES: [(Kind, Files); 3] = [
    (MONTHS, MONTHS_AT),
    (BADGES, Files { at: "stats/badge/", named: Named::EachOf }),
    (YEARS, YEARS_AT),
];

impl Files {
    /// What a file is of, by its path under the data, if it is one of these, which of the one
    /// file of a kind is nothing.
    pub fn key(&self, path: &str) -> Option<String> {
        let json = path.strip_suffix(".json")?;
        match self.named {
            Named::One => (json == self.at).then(String::new),
            Named::Each => json.strip_prefix(self.at).map(String::from),
            Named::EachOf => json.strip_prefix(self.at).filter(|key| key.contains('/')).map(String::from),
        }
    }

    /// Whether a file could be one of these and of those of another kind, as which of them it
    /// was would then be whichever was asked first.
    pub fn overlaps(&self, other: &Files) -> bool {
        // Whether the one file of a kind is among those of a directory.
        let within = |file: &Files, directory: &Files| match file.at.strip_prefix(directory.at) {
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

/// Adds a kind to a table of where kinds are kept. Adding a kind again at the same place does
/// nothing. Fails if the kind is already kept somewhere else, or if its files would overlap
/// another kind's, because a file could then belong to either.
pub fn add_files(table: &mut Vec<(Kind, Files)>, kind: Kind, files: Files) -> Result<(), String> {
    if let Some((_, at)) = table.iter().find(|(of, _)| *of == kind) {
        return if *at == files { Ok(()) } else { Err(format!("{} is already kept as {at:?}, not {files:?}", kind.0)) };
    }
    if let Some((other, at)) = table.iter().find(|(_, at)| files.overlaps(at)) {
        return Err(format!("the files of {} ({}) overlap those of {} ({})", kind.0, files.at, other.0, at.at));
    }
    table.push((kind, files));
    Ok(())
}

/// What a file is, by its path under the data, if it is of one of the kinds which are kept as
/// files.
pub fn what_of<'a>(files: impl IntoIterator<Item = &'a (Kind, Files)>, path: &str) -> Option<What> {
    files.into_iter().find_map(|(kind, files)| Some(kind.of(&files.key(path)?)))
}

/// The path under the data of the file of something, if its kind is one of those which are kept
/// as files.
pub fn path_of<'a>(files: impl IntoIterator<Item = &'a (Kind, Files)>, what: &What) -> Option<String> {
    files.into_iter().find(|(kind, _)| kind.0 == what.kind).map(|(_, files)| files.path(&what.key))
}

/// What the JSON files which are named are of, of those which are in a directory and not under
/// it, by the whole of each name without `.json`. Which of them are of a kind is for what reads
/// that kind to say.
fn keys_of<'a>(names: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
    let plain = |key: &&str| !key.is_empty() && !key.contains(['/', '%', '?', '#']);
    names.into_iter().filter_map(|name| name.strip_suffix(".json")).filter(plain).map(String::from).collect()
}

/// What the JSON files in a directory, `at`, are of, as a bucket's API lists what is under it,
/// each by its whole path. None if it is not such a listing, as what is there is not known then.
pub fn listed_in_bucket(listing: &str, at: &str) -> Option<BTreeSet<String>> {
    let listing: serde_json::Value = serde_json::from_str(listing).ok().filter(serde_json::Value::is_object)?;
    let items = listing.get("items").and_then(|items| items.as_array()).map(Vec::as_slice).unwrap_or_default();
    Some(keys_of(items.iter().filter_map(|item| item.get("name")?.as_str()?.strip_prefix(at))))
}

/// What the JSON files in a directory, `at`, are of, as a server lists it, each a link: by its
/// name, with or without `./`, or by its whole path, which then ends with where the directory
/// is. Not one whose name has to be escaped in a link, as no kind's so far is.
pub fn listed_in_directory(listing: &str, at: &str) -> BTreeSet<String> {
    let within = format!("/{at}");
    let links = listing.split("href=").skip(1).filter_map(|link| {
        let quote = link.chars().next().filter(|quote| matches!(quote, '"' | '\''))?;
        Some(link[1..].split_once(quote)?.0)
    });
    keys_of(links.filter_map(|link| {
        let link = link.strip_prefix("./").unwrap_or(link);
        match link.rsplit_once('/') {
            None => Some(link),
            Some((directory, name)) => (link.starts_with('/') && format!("{directory}/").ends_with(&within)).then_some(name),
        }
    }))
}

/// What the next page of a listing is asked for with, if a bucket lists more than it gave.
pub fn next_page(listing: &str) -> Option<String> {
    let listing: serde_json::Value = serde_json::from_str(listing).ok()?;
    listing.get("nextPageToken")?.as_str().filter(|token| !token.is_empty()).map(String::from)
}

/// How often something is updated, which is every so many seconds, as it is said: `every 10
/// minutes`, `every hour`, `every 2 hours`.
pub fn cadence(every: u64) -> Option<String> {
    let minutes = every.div_ceil(60);
    Some(match minutes {
        0 => return None,
        1 => "every minute".to_string(),
        60 => "every hour".to_string(),
        m if m % 60 == 0 => format!("every {} hours", m / 60),
        m => format!("every {m} minutes"),
    })
}

impl Manifest {
    /// How often it is updated, as it is said.
    pub fn cadence(&self) -> Option<String> {
        cadence(self.every)
    }

    pub fn parse(text: &str) -> Option<Manifest> {
        serde_json::from_str(text).ok()
    }

    /// Whether the copy of a file that came with `etag` is the one the manifest lists. The
    /// manifest gives a file's MD5 in base64, and a bucket gives the same MD5 in hex as the
    /// file's `ETag`. A weak or quoted `ETag` is read without its marks. Anything else, such
    /// as the `ETag` of a file the bucket stores in parts, does not match.
    pub fn lists(&self, path: &str, etag: &str) -> bool {
        let etag = etag.trim().trim_start_matches("W/").trim_matches('"');
        let Some(hash) = self.files.get(path).filter(|hash| !hash.is_empty() && !etag.is_empty()) else { return false };
        hash == etag || hex_of(hash).is_some_and(|hex| hex.eq_ignore_ascii_case(etag))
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

/// Base64 as hex, if it is base64.
fn hex_of(base64: &str) -> Option<String> {
    let (mut bits, mut have, mut hex) = (0u32, 0, String::new());
    for digit in base64.trim_end_matches('=').bytes() {
        let value = match digit {
            b'A'..=b'Z' => digit - b'A',
            b'a'..=b'z' => digit - b'a' + 26,
            b'0'..=b'9' => digit - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(value);
        have += 6;
        if have >= 8 {
            have -= 8;
            hex.push_str(&format!("{:02x}", (bits >> have) & 0xff));
        }
    }
    Some(hex)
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

    #[test]
    fn a_manifest_knows_the_copy_it_lists_by_its_etag() {
        let manifest = Manifest { files: [("stats/month/2026-12.json".to_string(), "ZfdgrttGiFZ6Ew5UipdMFQ==".to_string()), ("plain".to_string(), "abc".to_string())].into(), ..Manifest::default() };
        let month = "stats/month/2026-12.json";
        assert!(manifest.lists(month, "\"65f760aedb4688567a130e548a974c15\""));
        assert!(manifest.lists(month, "W/\"65F760AEDB4688567A130E548A974C15\""));
        assert!(manifest.lists(month, "ZfdgrttGiFZ6Ew5UipdMFQ=="));
        assert!(manifest.lists("plain", "\"abc\""));
        // Another copy, no ETag, a file it does not list, and an ETag that is not a hash.
        assert!(!manifest.lists(month, "\"05f760aedb4688567a130e548a974c15\""));
        assert!(!manifest.lists(month, ""));
        assert!(!manifest.lists("stats/month/2026-11.json", "\"65f760aedb4688567a130e548a974c15\""));
        assert!(!manifest.lists(month, "\"65f760aedb4688567a130e548a974c15-2\""));
    }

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

    // Kinds like those the plugins add, to test the table with more than the core's two.
    const TESTS: Kind = Kind("tests");
    const ROTATION: Kind = Kind("rotation");
    const TASKS: Kind = Kind("tasks");

    fn all() -> Vec<(Kind, Files)> {
        let more = [
            (TESTS, Files { at: "junit/months/", named: Named::Each }),
            (ROTATION, Files { at: "oncall/rotation", named: Named::One }),
            (TASKS, Files { at: "oncall/tasks", named: Named::One }),
        ];
        FILES.into_iter().chain(more).collect()
    }

    #[test]
    fn files_are_what_the_page_has() {
        let files = all();
        let of = |path: &str| what_of(&files, path);
        assert_eq!(of("stats/month/2026-12.json"), Some(MONTHS.of("2026-12")));
        assert_eq!(of("stats/year/2026.json"), Some(YEARS.of("2026")));
        assert_eq!(of("junit/months/2026-12.json"), Some(TESTS.of("2026-12")));
        assert_eq!(of("stats/badge/release/v1.40/week.json"), Some(BADGES.of("release/v1.40/week")));
        assert_eq!(of("oncall/rotation.json"), Some(ROTATION.of("")));
        assert_eq!(of("oncall/tasks.json"), Some(TASKS.of("")));
        assert_eq!(of("stats/badge/status.json"), None);
        assert_eq!(of("oncall/rotation.ics"), None);
        assert_eq!(of("oncall/rotation/more.json"), None);
        assert_eq!(of("junit/runs/2026-12-07/1.json"), None);
        for path in ["stats/month/2026-12.json", "junit/months/2026-12.json", "stats/badge/release/v1.40/week.json", "oncall/rotation.json", "oncall/tasks.json"] {
            assert_eq!(path_of(&files, &of(path).unwrap()).as_deref(), Some(path));
        }
        // Only of the kinds which it is asked of, and which are kept as files.
        assert_eq!(what_of(&files[..1], "oncall/tasks.json"), None);
        assert_eq!(path_of(&files, &Kind("other").of("x")), None);
    }

    #[test]
    fn the_files_of_a_kind_are_not_where_those_of_another_are() {
        let files = all();
        for (i, (_, one)) in files.iter().enumerate() {
            for (_, other) in &files[i + 1..] {
                assert!(!one.overlaps(other) && !other.overlaps(one), "{} and {}", one.at, other.at);
            }
            assert!(one.overlaps(one));
        }
        let of = |kind: Kind| files.iter().find(|(k, _)| *k == kind).map(|(_, files)| *files).unwrap();
        let (months, badges, rotation, tasks) = (of(MONTHS), of(BADGES), of(ROTATION), of(TASKS));
        let one = |at: &'static str| Files { at, named: Named::One };
        let each = |at: &'static str| Files { at, named: Named::Each };
        let both = |a: &Files, b: &Files| a.overlaps(b) && b.overlaps(a);
        let neither = |a: &Files, b: &Files| !a.overlaps(b) && !b.overlaps(a);
        // A directory under another, and a file in one.
        assert!(both(&each("stats/month/2026/"), &months));
        assert!(both(&one("stats/month/index"), &months));
        assert_eq!(months.key("stats/month/index.json").as_deref(), Some("index"));
        // A file is only of a directory of what is of something if it is that deep.
        assert!(both(&one("stats/badge/main/status"), &badges));
        assert!(neither(&one("stats/badge/status"), &badges));
        // Named alike, but no file is of both.
        assert!(neither(&one("oncall/tasks-done"), &tasks));
        assert!(neither(&each("oncall/rotation/"), &rotation));
        assert_eq!(each("oncall/rotation/").key("oncall/rotation.json"), None);
    }

    #[test]
    fn a_kind_is_added_once_and_not_over_another() {
        let mut table = FILES.to_vec();
        let tests = Files { at: "junit/months/", named: Named::Each };
        assert_eq!(add_files(&mut table, TESTS, tests), Ok(()));
        assert_eq!(add_files(&mut table, TESTS, tests), Ok(()));
        assert_eq!(table.len(), FILES.len() + 1);
        let moved = add_files(&mut table, TESTS, Files { at: "junit/weeks/", named: Named::Each });
        let said = r#"tests is already kept as Files { at: "junit/months/", named: Each }, not Files { at: "junit/weeks/", named: Each }"#;
        assert_eq!(moved, Err(said.into()));
        // Also at the same place, if it is named differently.
        assert!(add_files(&mut table, TESTS, Files { named: Named::EachOf, ..tests }).is_err());
        let over = add_files(&mut table, TASKS, Files { at: "stats/month/tasks", named: Named::One });
        assert_eq!(over, Err("the files of tasks (stats/month/tasks) overlap those of reports (stats/month/)".into()));
        assert_eq!(table.len(), FILES.len() + 1);
    }

    #[test]
    fn a_listing_says_if_there_is_more() {
        assert_eq!(next_page(r#"{"items":[{"name":"stats/month/2026-11.json"}],"nextPageToken":"Cg+x/y="}"#).as_deref(), Some("Cg+x/y="));
        assert_eq!(next_page(r#"{"items":[{"name":"stats/month/2026-11.json"}]}"#), None);
        assert_eq!(next_page(r#"{"nextPageToken":""}"#), None);
        // A directory, as a local server lists it, is all there is of it.
        assert_eq!(next_page(r#"<a href="2026-11.json">2026-11.json</a>"#), None);
    }

    #[test]
    fn what_is_listed_is_found() {
        let at = "stats/month/";
        let bucket = |listing: &str| listed_in_bucket(listing, at).map(|keys| keys.into_iter().collect::<Vec<_>>());
        let directory = |listing: &str| listed_in_directory(listing, at).into_iter().collect::<Vec<_>>();
        let api = r#"{"items": [{"name": "stats/month/2026-02.json"}, {"name": "stats/month/2026-11.json"}]}"#;
        assert_eq!(bucket(api).unwrap(), vec!["2026-02", "2026-11"]);
        // Only by the whole of its name, and only in the directory, not under it or elsewhere.
        let api = r#"{"items": [
            {"name": "stats/month/archive/2025-01.json"}, {"name": "stats/other/2025-02.json"},
            {"name": "stats/month/2025-03.json.bak"}, {"name": "stats/month/.json"}, {"name": "stats/month/2025-04.json"}
        ]}"#;
        assert_eq!(bucket(api).unwrap(), vec!["2025-04"]);
        // None in it is not that it could not be read.
        assert_eq!(bucket("{}"), Some(vec![]));
        for unread in ["", "<html>busy</html>", "[]", r#""stats/month/2026-01.json""#] {
            assert_eq!(bucket(unread), None, "{unread}");
        }

        let dir = r#"<li><a href="2026-03.json">2026-03.json</a></li><li><a href="x12026-04.json">x</a></li>"#;
        assert_eq!(directory(dir), vec!["2026-03", "x12026-04"]);
        // However a server writes its links.
        let dir = r#"<a href="./2026-03.json">a</a><a href='2026-04.json'>b</a><a href="/ci/stats/month/2026-05.json">c</a><a href=/stats/month/2026-06.json>d</a>"#;
        assert_eq!(directory(dir), vec!["2026-03", "2026-04", "2026-05"]);
        let dir = r#"<a href="Copy%20of%202026-04.json">Copy of 2026-04.json</a><a href="sub/2026-05.json">x</a><a href="2026-06.json?x">y</a>
            <a href="/ci/stats/month/sub/2026-07.json">z</a><a href="/other/2026-08.json">z</a><a href="../2026-09.json">z</a>"#;
        assert!(directory(dir).is_empty());
        assert!(directory("").is_empty() && directory(".json x.jsonl 2026-01.json").is_empty());
    }

}
