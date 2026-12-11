//! What is added to the site, beside CI's own pages: each a plugin, which says what data it
//! reads, what section of the site is its own, and what it has in the places which CI's pages
//! have for it, the slots. CI's pages ask what there is for a slot, and know nothing of what
//! fills it, so that a plugin can be left out of a site, or be another's.
//!
//! A slot is given what it is of as plain values, and gives back what is to be drawn there, or
//! what is found, and nothing of a plugin's own is known to the page. So that one which is not
//! built with the site could fill it too. Plugins are registered as the app starts, before
//! where the page is is first read.
//!
//! A plugin can have slots of its own, for others to fill, as CI's pages do, which are not
//! known here: `plugins::slot` is what they are. A plugin fills those of others as it is
//! registered.

use super::pages::{self, Section};
use crate::model::{Commit, Reason};
use leptos::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;

/// A branch, or all of them, which is one whose name is empty, over a month or on a day of it.
pub struct Period {
    pub month: String,
    pub day: Option<String>,
    pub branch: String,
}

/// A branch over a year, and the months of it which there are reports of.
pub struct BranchYear {
    pub months: Vec<String>,
    pub year: i32,
    pub branch: String,
}

/// The commits of a branch, in a table of them, which are of some months, and the day it was
/// that the table was made, so that what is of it is of the same months for as long as it is.
pub struct Commits {
    pub months: Vec<String>,
    pub branch: String,
    pub today: String,
}

/// What a plugin has of each commit in a table of them: a column.
#[derive(Clone, Copy)]
pub struct Column {
    /// What it is headed, and the class of its cells.
    pub title: &'static str,
    pub class: &'static str,
    /// What it has of a commit, which is drawn again as that changes.
    pub cell: fn(&Commits, &Commit) -> AnyView,
    /// A fingerprint of what it shows of each commit, by the first seven characters of its sha,
    /// of those it shows anything of, to tell which rows changed. None until that is known.
    pub shown: fn(&Commits) -> Option<HashMap<String, u64>>,
}

/// What a plugin found of what is searched for.
#[derive(Default)]
pub struct Searched {
    /// Why a commit is found, by its branch and the first seven characters of its sha.
    pub reasons: Vec<((String, String), Reason)>,
    /// What it is still fetching to search, if it is.
    pub fetching: Option<String>,
    /// What it could not search, if there is any, as it is to be said.
    pub problem: Option<String>,
}

#[derive(Clone, Copy)]
pub struct Plugin {
    pub name: &'static str,
    /// Registers the kinds of data which it reads, and where each is from.
    pub data: fn(),
    /// Fills the slots which other plugins have, with `plugins::slot::fill`.
    pub fills: fn(),
    /// Runs once at startup, to set up state that the plugin's pages share. It must not ask
    /// `has` about other plugins directly, only from code that runs later, because plugins that
    /// register after it are not there yet.
    pub provides: fn(),
    /// The section of the site which is its own, if it has one.
    pub section: Option<Section>,
    /// What it has under a branch over a month or on a day.
    pub period: Option<fn(&Period) -> AnyView>,
    /// What it has under a branch over a year.
    pub year: Option<fn(&BranchYear) -> AnyView>,
    /// A column of the table of commits.
    pub column: Option<Column>,
    /// What it finds of what is searched for, in the months there are reports of.
    pub search: Option<fn(&[String], &str) -> Searched>,
}

thread_local! {
    static PLUGINS: RefCell<Vec<Plugin>> = const { RefCell::new(Vec::new()) };
}

/// Registers a plugin, which is then there for as long as the site is open, with its data and
/// its section. It also runs the plugin's `fills` and `provides` hooks, once, here only. Not
/// one of a name which another has.
pub fn register(plugin: Plugin) {
    let name = plugin.name;
    PLUGINS.with_borrow_mut(|plugins| {
        assert!(plugins.iter().all(|other| other.name != name), "{name} is a plugin already");
        plugins.push(plugin);
    });
    (plugin.data)();
    (plugin.fills)();
    (plugin.provides)();
    if let Some(section) = plugin.section {
        pages::register(section);
    }
}

/// Whether a plugin with this name is registered. A plugin that optionally depends on another
/// uses this to work without it. Only plugins registered so far count, so ask after startup,
/// not from `data`, `fills` or `provides`.
pub fn has(name: &str) -> bool {
    PLUGINS.with_borrow(|plugins| plugins.iter().any(|plugin| plugin.name == name))
}

/// What each plugin has for a slot, in the order they were registered.
fn each<T>(slot: impl Fn(&Plugin) -> Option<T>) -> Vec<T> {
    PLUGINS.with_borrow(|plugins| plugins.iter().filter_map(slot).collect())
}

/// What the plugins have under a branch over a month or on a day.
pub fn period(month: &str, day: Option<&str>, branch: &str) -> impl IntoView + use<> {
    let period = Period { month: month.into(), day: day.map(Into::into), branch: branch.into() };
    each(|plugin| plugin.period).into_iter().map(|slot| slot(&period)).collect_view()
}

/// What the plugins have under a branch over a year.
pub fn year(months: &[String], year: i32, branch: &str) -> impl IntoView + use<> {
    let of = BranchYear { months: months.to_vec(), year, branch: branch.into() };
    each(|plugin| plugin.year).into_iter().map(|slot| slot(&of)).collect_view()
}

/// The columns which the plugins have of the table of commits.
pub fn columns() -> Vec<Column> {
    each(|plugin| plugin.column)
}

/// A fingerprint of what the columns show of each commit, by the first seven characters of its
/// sha, once all of them know: so that a row is not taken as drawn until all of it is. Each is
/// asked, whether or not another knows yet, so that what they fetch is fetched at once.
pub fn shown(columns: &[Column], commits: &Commits) -> Option<HashMap<String, u64>> {
    let each: Vec<Option<HashMap<String, u64>>> = columns.iter().map(|column| (column.shown)(commits)).collect();
    let mut all: HashMap<String, u64> = HashMap::new();
    for (column, shown) in columns.iter().zip(each) {
        for (sha, shown) in shown? {
            let had = all.entry(sha).or_default();
            *had = crate::model::fingerprint(&(*had, column.title, shown));
        }
    }
    Some(all)
}

/// What the plugins find of what is searched for.
pub fn search(months: &[String], query: &str) -> Vec<Searched> {
    each(|plugin| plugin.search).into_iter().map(|slot| slot(months, query)).collect()
}
