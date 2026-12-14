//! The slots on CI's pages, and what the core asks a plugin to fill one.
//!
//! A slot is a place on one of CI's pages where plugins show something: under a branch's
//! month, in a column of the table of commits, and so on. The core asks each plugin for each
//! slot it fills, as a request whose name starts with `crusti/`, and gives it plain values. A
//! plugin that is built on its own lists those requests in its manifest's `answers`, like any
//! other request. Only the core asks them.

use crate::model::{Commit, Reason};
use serde::{Deserialize, Serialize};

/// What a plugin has under a branch over a month or on a day. Given a `Period`, it answers
/// with a `View`.
pub const PERIOD: &str = "crusti/period";
/// What a plugin has under a branch over a year. Given a `BranchYear`, it answers with a
/// `View`.
pub const YEAR: &str = "crusti/year";
/// What a plugin has of a commit in the table of commits. Given a `Cell`, it answers with a
/// `View`. The plugin's manifest has the `column` this is in.
pub const CELL: &str = "crusti/cell";
/// A fingerprint of what a plugin's column shows of each commit, by the first seven
/// characters of its sha, to tell which rows changed. Given a `Commits`, it answers with a map
/// of them, or has no answer until that is known.
pub const SHOWN: &str = "crusti/shown";
/// What a plugin finds of what is searched for. Given a `Search`, it answers with a
/// `Searched`.
pub const SEARCH: &str = "crusti/search";
/// A page of the plugin's own section. Given a `Page`, it answers with a `View`. The plugin's
/// manifest has the `section`.
pub const PAGE: &str = "crusti/page";
/// The steps to a page of the plugin's own section. Given a `Page`, it answers with a list of
/// `Crumb`s.
pub const CRUMBS: &str = "crusti/crumbs";

/// What a plugin has in the header of every page. Given nothing, it answers with a `View`.
/// Only a plugin with a section has a header: one that lists this and has no section is left
/// out.
pub const HEADER: &str = "crusti/header";
/// A message: that another tab changed what the plugin keeps (`store`). Given a `Message`
/// whose arguments are the `key`, what `was` kept and the `value` kept now.
pub const CHANGED: &str = "crusti/changed";

/// A message to a plugin: the arguments of the `Action` that carried it, and when it was
/// sent, in UTC, to the millisecond.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Message {
    pub args: serde_json::Value,
    pub now: String,
}

/// A branch over a month, or on a day of it. An empty branch is all of them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Period {
    pub month: String,
    pub day: Option<String>,
    pub branch: String,
}

/// A branch over a year, and the months of it that have reports.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BranchYear {
    pub months: Vec<String>,
    pub year: i32,
    pub branch: String,
    /// Today (`YYYY-MM-DD`).
    pub today: String,
}

/// A table of the commits of a branch. `months` are the months the commits are in. `today` is
/// the day the table was made (`YYYY-MM-DD`), so that everything asked about the table is
/// about the same months.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Commits {
    pub months: Vec<String>,
    pub branch: String,
    pub today: String,
}

/// A commit in a table of commits.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cell {
    pub commits: Commits,
    pub commit: Commit,
}

/// What is searched for, in the months that have reports.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Search {
    pub months: Vec<String>,
    pub query: String,
}

/// What a plugin found of what is searched for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Searched {
    /// Why a commit is found, by its branch and the first seven characters of its sha.
    pub reasons: Vec<((String, String), Reason)>,
    /// What it is still fetching to search, if anything.
    pub fetching: Option<String>,
    /// What it could not search, if anything. The page says this.
    pub problem: Option<String>,
}

/// A page of a plugin's section.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Page {
    /// What is after the section's name in the page's address.
    pub rest: String,
    /// What the address asks of the page, after its `?`: each name and its value. Not what the
    /// tables on it keep there, the names with a `.` in them (`sift`), which change without the
    /// page being asked for again.
    pub query: Vec<(String, String)>,
    /// What the reader pressed in the dialog that is open (`Link::asks`). It is never from the
    /// address.
    pub asked: Option<String>,
    /// Where the site's data is, to link to a file of it.
    pub data: String,
    /// The months that have reports.
    pub months: Vec<String>,
    /// This year.
    pub year: i32,
    /// Today (`YYYY-MM-DD`).
    pub today: String,
}

/// A step to where a page is, and the link to it, if it is not the page itself.
pub type Crumb = (String, Option<String>);
