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
//! plugin has no `Plugin` here. It answers requests, and the core asks it for each slot it
//! fills as a request too (`slot`). It arrives after the first page is drawn, so whatever
//! shows a slot is drawn again when a plugin arrives or stops.

use super::pages::{self, Section};
use super::render;
use super::store;
use crate::model::Commit;
use crate::slot;
use crate::view::View;
use leptos::prelude::*;
use std::cell::RefCell;
use serde_json::Value;
use std::collections::HashMap;
use std::rc::Rc;

pub use crate::slot::{BranchYear, Commits, Period, Searched};

/// What a plugin has of each commit in a table of them: a column.
#[derive(Clone, Copy)]
pub struct Column {
    /// What it is headed, and the class of its cells.
    pub title: &'static str,
    pub class: &'static str,
    pub by: By,
}

/// Who fills a column.
#[derive(Clone, Copy)]
pub enum By {
    /// A plugin built with the site.
    Built {
        /// What it has of a commit. It is asked again when what it read changes.
        cell: fn(&Commits, &Commit) -> View,
        /// A fingerprint of what it shows of each commit, by the first seven characters of
        /// its sha, of those it shows anything of, to tell which rows changed. None until
        /// that is known.
        shown: fn(&Commits) -> Option<HashMap<String, u64>>,
    },
    /// A plugin that was loaded, by its name. It is asked `slot::CELL` and `slot::SHOWN`.
    Loaded(&'static str),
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

/// Asks a plugin that was loaded a request.
pub type Ask = Rc<dyn Fn(&str, &Value) -> Option<Value>>;

/// A plugin that was built on its own and loaded.
pub struct Loaded {
    pub name: &'static str,
    /// The requests it answers. Those named `crusti/…` are the slots it fills.
    pub answers: Vec<String>,
    /// The heading of its column of the table of commits, and the class of its cells.
    pub column: Option<(&'static str, &'static str)>,
    pub ask: Ask,
}

thread_local! {
    static PLUGINS: RefCell<Vec<Plugin>> = const { RefCell::new(Vec::new()) };
    /// The plugins that were built on their own and loaded, in the order they arrived.
    static LOADED: RefCell<Vec<Loaded>> = const { RefCell::new(Vec::new()) };
}

/// Registers a plugin, which is then there for as long as the site is open, with its data and
/// its section. It also runs the plugin's `provides` hook, once, here only. Not
/// one of a name which another has.
pub fn register(plugin: Plugin) {
    let name = plugin.name;
    PLUGINS.with_borrow_mut(|plugins| {
        assert!(plugins.iter().all(|other| other.name != name) && !LOADED.with_borrow(|loaded| loaded.iter().any(|loaded| loaded.name == name)), "{name} is a plugin already");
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

/// Whether a plugin with this name is there. A plugin that optionally depends on another
/// uses this to work without it. Only plugins registered so far count, so ask after startup,
/// not from `data` or `provides`. A plugin that was loaded counts once it has arrived, which
/// is after the first page is drawn. Whatever is being drawn when it asks this is drawn again
/// when a plugin arrives or stops.
pub fn has(name: &str) -> bool {
    super::load::asked();
    PLUGINS.with_borrow(|plugins| plugins.iter().any(|plugin| plugin.name == name)) || LOADED.with_borrow(|loaded| loaded.iter().any(|loaded| loaded.name == name))
}

/// Forgets a plugin that was loaded and has stopped. `load` calls this.
pub fn stopped(name: &str) {
    LOADED.with_borrow_mut(|loaded| loaded.retain(|loaded| loaded.name != name));
}

/// Notes a plugin that was built on its own and loaded. `load` calls this.
pub fn loaded(plugin: Loaded) {
    LOADED.with_borrow_mut(|loaded| loaded.push(plugin));
}

/// The plugins that were loaded and fill a slot, by name, in the order they arrived.
fn filling(request: &str) -> Vec<&'static str> {
    LOADED.with_borrow(|loaded| loaded.iter().filter(|loaded| loaded.answers.iter().any(|answers| answers == request)).map(|loaded| loaded.name).collect())
}

/// What a plugin that was loaded has for a slot. None if it has stopped, or has nothing.
pub fn asked<T: serde::de::DeserializeOwned>(plugin: &str, request: &str, args: &impl serde::Serialize) -> Option<T> {
    // Called after the borrow ends, because a plugin may ask about plugins as it answers.
    let ask = LOADED.with_borrow(|loaded| loaded.iter().find(|loaded| loaded.name == plugin).map(|loaded| loaded.ask.clone()))?;
    serde_json::from_value(ask(request, &serde_json::to_value(args).ok()?)?).ok()
}

/// The view a plugin that was loaded has for a slot, with only what is its own in it.
pub fn viewed(plugin: &str, request: &str, args: &impl serde::Serialize) -> View {
    let mut view: View = asked(plugin, request, args).unwrap_or_default();
    crate::view::own(&mut view, plugin);
    view
}

/// What each plugin has for a slot, in the order they were registered.
fn each<T>(slot: impl Fn(&Plugin) -> Option<T>) -> Vec<T> {
    PLUGINS.with_borrow(|plugins| plugins.iter().filter_map(slot).collect())
}

/// What a plugin has for a slot, in a section of its own if there is any. It is asked again
/// when what the plugin read changes.
fn described<T: Send + Sync + 'static>(of: std::sync::Arc<T>, slot: impl Fn(&T) -> View + Send + Sync + 'static) -> impl IntoView {
    let all = Memo::new(move |_| slot(&of));
    let any = Memo::new(move |_| all.with(|all| !all.is_empty()));
    move || any.get().then(|| view! { <section>{render::each(all)}</section> })
}

/// What a column has of a commit, which is asked again when what the plugin read changes.
pub fn cell(column: Column, commits: &Commits, commit: &Commit) -> impl IntoView + use<> {
    let (commits, commit) = (commits.clone(), commit.clone());
    render::live(move || match column.by {
        By::Built { cell, .. } => cell(&commits, &commit),
        By::Loaded(plugin) => viewed(plugin, slot::CELL, &serde_json::json!({ "commits": commits, "commit": commit })),
    })
}

/// A slot of a plugin built with the site: what it shows, given what the slot is of.
type Slot<T> = fn(&T) -> View;

/// What every plugin has for a slot, each in a section of its own: `built` is the slot of a
/// plugin built with the site, and `request` is what a plugin that was loaded is asked. It is
/// worked out again when a plugin arrives or stops.
fn slots<T: serde::Serialize + Send + Sync + 'static>(of: T, built: fn(&Plugin) -> Option<Slot<T>>, request: &'static str) -> impl IntoView {
    let of = std::sync::Arc::new(of);
    move || {
        super::load::asked();
        let built = each(built).into_iter().map(|slot| described(of.clone(), slot).into_any());
        let loaded = filling(request).into_iter().map(|plugin| described(of.clone(), move |of| viewed(plugin, request, of)).into_any());
        built.chain(loaded).collect_view()
    }
}

/// What the plugins have under a branch over a month or on a day.
pub fn period(month: &str, day: Option<&str>, branch: &str) -> impl IntoView + use<> {
    slots(Period { month: month.into(), day: day.map(Into::into), branch: branch.into() }, |plugin| plugin.period, slot::PERIOD)
}

/// What the plugins have under a branch over a year.
pub fn year(months: &[String], year: i32, branch: &str) -> impl IntoView + use<> {
    // The day, and not the time, so that a plugin is asked the same thing all day.
    let today = super::today()[..10].to_string();
    slots(BranchYear { months: months.to_vec(), year, branch: branch.into(), today }, |plugin| plugin.year, slot::YEAR)
}

/// The columns which the plugins have of the table of commits. Whatever is being drawn when
/// it asks this is drawn again when a plugin arrives or stops.
pub fn columns() -> Vec<Column> {
    super::load::asked();
    let loaded = LOADED.with_borrow(|loaded| {
        let filling = loaded.iter().filter(|loaded| loaded.answers.iter().any(|answers| answers == slot::CELL));
        filling.filter_map(|loaded| loaded.column.map(|(title, class)| Column { title, class, by: By::Loaded(loaded.name) })).collect::<Vec<_>>()
    });
    each(|plugin| plugin.column).into_iter().chain(loaded).collect()
}

/// A fingerprint of what the columns show of each commit, by the first seven characters of its
/// sha, once all of them know: so that a row is not taken as drawn until all of it is. Each is
/// asked, whether or not another knows yet, so that what they fetch is fetched at once.
pub fn shown(columns: &[Column], commits: &Commits) -> Option<HashMap<String, u64>> {
    let each: Vec<Option<HashMap<String, u64>>> = columns
        .iter()
        .map(|column| match column.by {
            By::Built { shown, .. } => shown(commits),
            // A plugin that does not say what it shows has rows that are never told apart.
            By::Loaded(plugin) if !filling(slot::SHOWN).contains(&plugin) => Some(HashMap::new()),
            By::Loaded(plugin) => asked(plugin, slot::SHOWN, commits),
        })
        .collect();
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
    super::load::asked();
    let built = each(|plugin| plugin.search).into_iter().map(|slot| slot(months, query));
    let of = slot::Search { months: months.to_vec(), query: query.into() };
    let loaded = filling(slot::SEARCH).into_iter().filter_map(|plugin| asked(plugin, slot::SEARCH, &of));
    // A plugin that is still on its way may find more.
    let loading = super::load::loading().then(|| Searched { fetching: Some("the plugins".into()), ..Searched::default() });
    built.chain(loaded).chain(loading).collect()
}
