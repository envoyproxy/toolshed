//! The plugins the site has loaded, and what they have for CI's pages.
//!
//! A plugin is built on its own and loaded as the site starts (`load`). It says what data it
//! reads, which section of the site is its own, and which slots on CI's pages it fills
//! (`slot`). CI's pages ask what there is for a slot and know nothing of the plugin that
//! fills it, so a plugin can be left out of a site.
//!
//! A slot is a request the core asks the plugin, with plain values. The plugin answers with a
//! `View` or other plain data, and the core renders it. A plugin arrives after the first
//! page is drawn, so whatever shows a slot is drawn again when a plugin arrives or stops.
//!
//! The core sends a plugin messages: when the reader uses what carries an `Action` (a link, a
//! row that can be picked, a control, or a paging line), and when another tab changes what
//! the plugin keeps (`store`). When the reader presses a download, the core asks the plugin
//! for the file (`save`).
//!
//! A plugin can ask other plugins for things, and answer what they ask: see `ask`.

use super::render;
use super::store;
use crate::slot;
use crate::view::View;
use leptos::prelude::*;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

pub use crate::slot::{BranchYear, Commits, Period, Searched};

/// What a plugin has of each commit in a table of them: a column. The plugin is asked
/// `slot::CELL` and `slot::SHOWN`.
#[derive(Clone, Copy)]
pub struct Column {
    /// What it is headed, and the class of its cells.
    pub title: &'static str,
    pub class: &'static str,
    /// The plugin that fills it, by its name.
    pub plugin: &'static str,
}

/// Asks a plugin a request.
pub type Ask = Rc<dyn Fn(&str, &Value) -> Option<Value>>;

/// Sends a plugin a message, by its name and arguments.
pub type Tell = Rc<dyn Fn(&str, &Value)>;

/// The file a plugin builds for a download, or why there is none.
pub type Saving = std::pin::Pin<Box<dyn std::future::Future<Output = Result<crate::file::Ready, String>>>>;

/// Whether a download is still wanted. Once it is not, as the page was left, the plugin is not
/// asked for it again.
pub type Wanted = Rc<dyn Fn() -> bool>;

/// Asks a plugin for the file of a download, by the request's name and arguments, for as long
/// as it is wanted.
pub type Save = Rc<dyn Fn(&str, &Value, Wanted) -> Saving>;

/// A plugin that was loaded.
pub struct Loaded {
    pub name: &'static str,
    /// The requests it answers. Those named `crusti/…` are the slots it fills.
    pub answers: Vec<String>,
    /// The heading of its column of the table of commits, and the class of its cells.
    pub column: Option<(&'static str, &'static str)>,
    /// The messages it takes, which a download's request is one of.
    pub takes: Vec<String>,
    pub ask: Ask,
    pub tell: Tell,
    pub save: Save,
}

thread_local! {
    /// The plugins that were loaded, in the order they arrived.
    static LOADED: RefCell<Vec<Loaded>> = const { RefCell::new(Vec::new()) };
}

/// Takes a message of the core's own.
type Handler = Rc<dyn Fn(&Value)>;

thread_local! {
    /// The handler of each message, with the number it was given when it was set.
    static HANDLERS: RefCell<HashMap<&'static str, (u32, Handler)>> = RefCell::new(HashMap::new());
    static HANDLED: Cell<u32> = const { Cell::new(0) };
}

/// Handles a message of the core's own, named `crusti/…`. A page calls this as it is drawn,
/// and the latest handler for a name replaces the one before. A view's action with that name
/// then reaches the page, which changes what it keeps, and whatever reads that is drawn again.
/// The handler is dropped when the page is left, unless a newer one has replaced it.
pub fn handle(name: &'static str, handler: impl Fn(&Value) + 'static) {
    let set = HANDLED.replace(HANDLED.get() + 1);
    HANDLERS.with_borrow_mut(|handlers| handlers.insert(name, (set, Rc::new(handler))));
    on_cleanup(move || {
        HANDLERS.with_borrow_mut(|handlers| {
            if handlers.get(name).is_some_and(|(was, _)| *was == set) {
                handlers.remove(name);
            }
        });
    });
}

/// Sends a message to the plugin its name starts with. Nothing happens if there is no such
/// plugin, or it takes no messages.
pub fn send(name: &str, args: &Value) {
    // A message named for the core goes to whichever page handles it.
    let handler = HANDLERS.with_borrow(|handlers| handlers.get(name).map(|(_, handler)| handler.clone()));
    if let Some(handler) = handler {
        return handler(args);
    }
    if let Some((plugin, _)) = name.split_once('/') {
        send_to(plugin, name, args);
    }
}

/// Sends a message to a plugin by its name. A plugin takes a message as a request. That what
/// it keeps changed is `slot::CHANGED` to it.
pub fn send_to(plugin: &str, name: &str, args: &Value) {
    // Called after the borrow ends, because a plugin may ask about plugins as it answers.
    let tell = LOADED.with_borrow(|loaded| loaded.iter().find(|loaded| loaded.name == plugin).map(|loaded| loaded.tell.clone()));
    if let Some(tell) = tell {
        tell(if name == store::CHANGED { slot::CHANGED } else { name }, args);
    }
}

/// Whether the plugin a download's request is named for is there, and takes it. Whatever is
/// being drawn when it asks this is drawn again when a plugin arrives or stops.
pub fn takes(name: &str) -> bool {
    super::load::asked();
    let Some((plugin, _)) = name.split_once('/') else { return false };
    LOADED.with_borrow(|loaded| loaded.iter().any(|loaded| loaded.name == plugin && crate::file::taken(plugin, &loaded.takes, name)))
}

/// The file the plugin a download's request is named for builds, or why there is none. The
/// plugin is not asked again once the download is not `wanted`.
pub async fn save(name: &str, args: &Value, wanted: Wanted) -> Result<crate::file::Ready, String> {
    let plugin = name.split_once('/').map_or("", |(plugin, _)| plugin);
    // Called after the borrow ends, because the plugin is asked more than once, and may ask
    // about plugins as it answers.
    let save = LOADED.with_borrow(|loaded| loaded.iter().find(|loaded| loaded.name == plugin).map(|loaded| loaded.save.clone()));
    match save {
        Some(save) => save(name, args, wanted).await,
        None => Err("The plugin that builds this file is not there.".into()),
    }
}

/// Whether a plugin with this name is there. A plugin counts once it has arrived, which is
/// after the first page is drawn. Whatever is being drawn when it asks this is drawn again
/// when a plugin arrives or stops.
pub fn has(name: &str) -> bool {
    super::load::asked();
    LOADED.with_borrow(|loaded| loaded.iter().any(|loaded| loaded.name == name))
}

/// Forgets a plugin that has stopped. `load` calls this.
pub fn stopped(name: &str) {
    LOADED.with_borrow_mut(|loaded| loaded.retain(|loaded| loaded.name != name));
}

/// Notes a plugin that was loaded. `load` calls this.
pub fn loaded(plugin: Loaded) {
    LOADED.with_borrow_mut(|loaded| loaded.push(plugin));
}

/// The plugins that fill a slot, by name, in the order they arrived.
fn filling(request: &str) -> Vec<&'static str> {
    LOADED.with_borrow(|loaded| loaded.iter().filter(|loaded| loaded.answers.iter().any(|answers| answers == request)).map(|loaded| loaded.name).collect())
}

/// What a plugin has for a slot. None if it has stopped, or has nothing.
pub fn asked<T: serde::de::DeserializeOwned>(plugin: &str, request: &str, args: &impl serde::Serialize) -> Option<T> {
    // Called after the borrow ends, because a plugin may ask about plugins as it answers.
    let ask = LOADED.with_borrow(|loaded| loaded.iter().find(|loaded| loaded.name == plugin).map(|loaded| loaded.ask.clone()))?;
    serde_json::from_value(ask(request, &serde_json::to_value(args).ok()?)?).ok()
}

/// What a plugin answers to a request, if it answers that request.
pub fn answered(plugin: &str, request: &str, args: &Value) -> Option<Value> {
    let ask = LOADED.with_borrow(|loaded| loaded.iter().find(|loaded| loaded.name == plugin && loaded.answers.iter().any(|answers| answers == request)).map(|loaded| loaded.ask.clone()))?;
    ask(request, args)
}

/// The view a plugin has for a slot, with only what is its own in it.
pub fn viewed(plugin: &str, request: &str, args: &impl serde::Serialize) -> View {
    let mut view: View = asked(plugin, request, args).unwrap_or_default();
    crate::view::own(&mut view, plugin);
    view
}

/// What a plugin has for a slot, in a section of its own if there is any. It is asked again
/// when what the plugin read changes.
fn described(slot: impl Fn() -> View + Send + Sync + 'static) -> impl IntoView {
    let all = Memo::new(move |_| slot());
    let any = Memo::new(move |_| all.with(|all| !all.is_empty()));
    move || any.get().then(|| view! { <section>{render::each(all)}</section> })
}

/// What every plugin has for a slot, each in a section of its own. `request` is what each is
/// asked, of `of`. It is worked out again when a plugin arrives or stops.
fn slots<T: serde::Serialize + Send + Sync + 'static>(of: T, request: &'static str) -> impl IntoView {
    let of = std::sync::Arc::new(of);
    move || {
        super::load::asked();
        let each = filling(request).into_iter().map(|plugin| {
            let of = of.clone();
            described(move || viewed(plugin, request, &*of)).into_any()
        });
        each.collect_view()
    }
}

/// What the plugins have under a branch over a month or on a day.
pub fn period(month: &str, day: Option<&str>, branch: &str) -> impl IntoView + use<> {
    slots(Period { month: month.into(), day: day.map(Into::into), branch: branch.into() }, slot::PERIOD)
}

/// What the plugins have under a branch over a year.
pub fn year(months: &[String], year: i32, branch: &str) -> impl IntoView + use<> {
    // The day, and not the time, so that a plugin is asked the same thing all day.
    let today = super::today()[..10].to_string();
    slots(BranchYear { months: months.to_vec(), year, branch: branch.into(), today }, slot::YEAR)
}

/// The columns which the plugins have of the table of commits. Whatever is being drawn when
/// it asks this is drawn again when a plugin arrives or stops.
pub fn columns() -> Vec<Column> {
    super::load::asked();
    LOADED.with_borrow(|loaded| {
        let filling = loaded.iter().filter(|loaded| loaded.answers.iter().any(|answers| answers == slot::CELL));
        filling.filter_map(|loaded| loaded.column.map(|(title, class)| Column { title, class, plugin: loaded.name })).collect()
    })
}

/// A fingerprint of what the columns show of each commit, by the first seven characters of its
/// sha, once all of them know: so that a row is not taken as drawn until all of it is. Each is
/// asked, whether or not another knows yet, so that what they fetch is fetched at once.
pub fn shown(columns: &[Column], commits: &Commits) -> Option<HashMap<String, u64>> {
    let each: Vec<Option<HashMap<String, u64>>> = columns
        .iter()
        .map(|column| {
            // A plugin that does not say what it shows has rows that are never told apart.
            if filling(slot::SHOWN).contains(&column.plugin) { asked(column.plugin, slot::SHOWN, commits) } else { Some(HashMap::new()) }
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
    let of = slot::Search { months: months.to_vec(), query: query.into() };
    let found = filling(slot::SEARCH).into_iter().filter_map(|plugin| asked(plugin, slot::SEARCH, &of));
    // A plugin that is still on its way may find more.
    let loading = super::load::loading().then(|| Searched { fetching: Some("the plugins".into()), ..Searched::default() });
    found.chain(loading).collect()
}
