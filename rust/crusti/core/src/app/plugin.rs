//! What a plugin is, and how it is registered.
//!
//! A plugin says what data it reads, which section of the site is its own, and what it has
//! for the slots on CI's pages. CI's pages ask what there is for a slot and know nothing of
//! the plugin that fills it, so a plugin can be left out of a site.
//!
//! A slot is given plain values and returns a `View` or other plain data. The core renders
//! the view, so a plugin that is not built with the site can fill a slot too. Plugins are
//! registered as the app starts, before the route is first read.
//!
//! The core sends a plugin messages: when the reader follows a link that carries an `Action`,
//! and when another tab changes what the plugin keeps (`store`). A plugin that takes messages
//! has a `receive` hook. A message has a name and JSON arguments, so a plugin that is not
//! built with the site can take one too.
//!
//! A plugin can ask other plugins for things, and answer what they ask: see `ask`. A plugin
//! registers what it answers in its `provides` hook.
//!
//! A plugin can also be built on its own and loaded as the site starts (`load`). Such a
//! plugin has no `Plugin` here: so far it only answers requests.

use super::pages::{self, Section};
use super::render;
use super::store;
use crate::model::{Commit, Reason};
use crate::view::View;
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
#[derive(Clone)]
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
    /// What it has of a commit. It is asked again when what it read changes.
    pub cell: fn(&Commits, &Commit) -> View,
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
    /// Runs once at startup, to set up state that the plugin's pages share. It must not ask
    /// `has` about other plugins directly, only from code that runs later, because plugins that
    /// register after it are not there yet.
    pub provides: fn(),
    /// The widgets it draws itself. A `Node::Widget` asks for one by its name. Each name
    /// must start with the plugin's name and a `/`, which `register` checks.
    pub widgets: &'static [(&'static str, render::Draw)],
    /// The keys of what it keeps in the browser with `store`. A new key starts with the
    /// plugin's name and a `/`. No two plugins can keep the same key.
    pub keeps: &'static [&'static str],
    /// Takes a message, by its name and arguments. The core sends an `Action` whose name
    /// starts with the plugin's name and a `/`, and `store::CHANGED`. It runs outside any
    /// view, so it must not read what only a view can. It changes what the plugin keeps, and
    /// the views that read that are asked for again.
    pub receive: Option<fn(&str, &serde_json::Value)>,
    /// The section of the site which is its own, if it has one.
    pub section: Option<Section>,
    /// What it has under a branch over a month or on a day.
    pub period: Option<fn(&Period) -> View>,
    /// What it has under a branch over a year.
    pub year: Option<fn(&BranchYear) -> View>,
    /// A column of the table of commits.
    pub column: Option<Column>,
    /// What it finds of what is searched for, in the months there are reports of.
    pub search: Option<fn(&[String], &str) -> Searched>,
}

thread_local! {
    static PLUGINS: RefCell<Vec<Plugin>> = const { RefCell::new(Vec::new()) };
    /// The names of the plugins that were built on their own and loaded.
    static LOADED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Registers a plugin, which is then there for as long as the site is open, with its data and
/// its section. It also runs the plugin's `provides` hook, once, here only. Not
/// one of a name which another has.
pub fn register(plugin: Plugin) {
    let name = plugin.name;
    PLUGINS.with_borrow_mut(|plugins| {
        assert!(plugins.iter().all(|other| other.name != name) && !LOADED.with_borrow(|loaded| loaded.iter().any(|loaded| loaded == name)), "{name} is a plugin already");
        plugins.push(plugin);
    });
    (plugin.data)();
    (plugin.provides)();
    for (widget, draw) in plugin.widgets {
        assert!(widget.strip_prefix(name).is_some_and(|rest| rest.starts_with('/')), "the widget {widget} of {name} must be named {name}/…");
        render::widget(widget, *draw);
    }
    for key in plugin.keeps {
        store::own(key, name);
    }
    if let Some(section) = plugin.section {
        pages::register(section);
    }
}

/// Sends a message to the plugin its name starts with. Nothing happens if there is no such
/// plugin, or it takes no messages.
pub fn send(name: &str, args: &serde_json::Value) {
    if let Some((plugin, _)) = name.split_once('/') {
        send_to(plugin, name, args);
    }
}

/// Sends a message to a plugin by its name.
pub fn send_to(plugin: &str, name: &str, args: &serde_json::Value) {
    let receive = PLUGINS.with_borrow(|plugins| plugins.iter().find(|other| other.name == plugin).and_then(|plugin| plugin.receive));
    // Called after the borrow ends, because a plugin may ask about plugins as it answers.
    if let Some(receive) = receive {
        receive(name, args);
    }
}

/// Whether a plugin with this name is registered. A plugin that optionally depends on another
/// uses this to work without it. Only plugins registered so far count, so ask after startup,
/// not from `data` or `provides`. A plugin that was loaded counts once it has arrived, which
/// is after the first page is drawn, and nothing is drawn again because it has. To use what
/// a loaded plugin offers, ask it a request (`ask`), which is drawn again.
pub fn has(name: &str) -> bool {
    PLUGINS.with_borrow(|plugins| plugins.iter().any(|plugin| plugin.name == name)) || LOADED.with_borrow(|loaded| loaded.iter().any(|loaded| loaded == name))
}

/// Forgets a plugin that was loaded and has stopped. `load` calls this.
pub fn stopped(name: &str) {
    LOADED.with_borrow_mut(|loaded| loaded.retain(|loaded| loaded != name));
}

/// Notes a plugin that was built on its own and loaded. `load` calls this.
pub fn loaded(name: &str) {
    LOADED.with_borrow_mut(|loaded| loaded.push(name.to_string()));
}

/// What each plugin has for a slot, in the order they were registered.
fn each<T>(slot: impl Fn(&Plugin) -> Option<T>) -> Vec<T> {
    PLUGINS.with_borrow(|plugins| plugins.iter().filter_map(slot).collect())
}

/// What a plugin has for a slot, in a section of its own if there is any. It is asked again
/// when what the plugin read changes.
fn described<T: Send + Sync + 'static>(of: std::sync::Arc<T>, slot: fn(&T) -> View) -> impl IntoView {
    let all = Memo::new(move |_| slot(&of));
    let any = Memo::new(move |_| all.with(|all| !all.is_empty()));
    move || any.get().then(|| view! { <section>{render::each(all)}</section> })
}

/// What a column has of a commit, which is asked again when what the plugin read changes.
pub fn cell(column: Column, commits: &Commits, commit: &Commit) -> impl IntoView + use<> {
    let (commits, commit) = (commits.clone(), commit.clone());
    render::live(move || (column.cell)(&commits, &commit))
}

/// What the plugins have under a branch over a month or on a day.
pub fn period(month: &str, day: Option<&str>, branch: &str) -> impl IntoView + use<> {
    let period = Period { month: month.into(), day: day.map(Into::into), branch: branch.into() };
    let period = std::sync::Arc::new(period);
    each(|plugin| plugin.period).into_iter().map(|slot| described(period.clone(), slot)).collect_view()
}

/// What the plugins have under a branch over a year.
pub fn year(months: &[String], year: i32, branch: &str) -> impl IntoView + use<> {
    let of = BranchYear { months: months.to_vec(), year, branch: branch.into() };
    let of = std::sync::Arc::new(of);
    each(|plugin| plugin.year).into_iter().map(|slot| described(of.clone(), slot)).collect_view()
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
