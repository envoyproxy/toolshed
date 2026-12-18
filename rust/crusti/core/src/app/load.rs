//! Loads the plugins.
//!
//! Each is a wasm module that speaks the ABI in `crusti_sdk::abi`. The site's page lists them
//! by URL, and its configuration can list others instead. They are loaded as the site starts, while the
//! first page is drawn, so the site's own pages do not wait for a plugin. Two things do, until
//! the plugins have all arrived or been left out: a page under a name a section could claim,
//! and whatever cannot tell yet whether a plugin it works with is there (`loading`). Whatever
//! asked a request is drawn again when a plugin arrives. A plugin that
//! cannot be loaded, or that fails when it is asked something, is left out and the site says
//! so. The site works without it.
//!
//! A plugin's answers are kept, each with the data it read to work the answer out and what
//! it asked other plugins. The core fetches that data, gives it to the plugin, and asks
//! again whatever depended on it when it arrives or changes.
//!
//! The file of a download is not kept: the plugin is asked for it each time the reader presses
//! the button, and again as what it read arrives, until it answers (`prepared`).

use super::{fetch, files, pages, plugin};
use crate::abi::{self, Manifest};
use crate::ask;
use crate::file;
use crate::saving::{self, Unreplied};
use crate::model::{Files, Kind, Named, What};
use crate::route::Claim;
use crate::slot;
use js_sys::{Array, Function, Object, Reflect, Uint8Array, WebAssembly};
use leptos::prelude::*;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, future_to_promise};

/// The most a plugin may reply with. Anything longer is taken as a mistake.
const MOST: u32 = abi::REPLY_MOST;

/// Where the site's labels are under the data (`crusti/labels`): `labels.json`.
const LABELS_AT: &str = "labels";

/// The most answers kept of a plugin. They are all dropped when there are this many.
const KEPT: usize = 4096;

thread_local! {
    /// Why each plugin that could not be loaded was left out.
    static PROBLEMS: ArcRwSignal<Vec<String>> = ArcRwSignal::new(Vec::new());
    /// How many plugins have been loaded.
    static LOADED: ArcRwSignal<u32> = ArcRwSignal::new(0);
    /// Whether the plugins are still being loaded.
    static LOADING: ArcRwSignal<bool> = ArcRwSignal::new(true);
}

/// The plugins the page lists, in `<meta name="crusti-plugins">`, separated by spaces. Each
/// is the path of a wasm file from the site's. Whatever builds the site writes the list. These
/// load unless the configuration lists the plugins to load.
pub fn listed() -> Vec<String> {
    meta("crusti-plugins")
}

/// The plugins shipped with the site that load only when the configuration lists them, in
/// `<meta name="crusti-plugins-on-request">`, as `listed` has the others.
pub fn on_request() -> Vec<String> {
    meta("crusti-plugins-on-request")
}

/// The files of a list of the page's, in a `<meta>` of this name, separated by spaces.
fn meta(name: &str) -> Vec<String> {
    let meta = web_sys::window().and_then(|window| window.document()).and_then(|document| document.query_selector(&format!("meta[name={name}]")).ok().flatten());
    let listed = meta.and_then(|meta| meta.get_attribute("content")).unwrap_or_default();
    listed.split_whitespace().map(str::to_string).collect()
}

/// A plugin's URL in full, from the page's, to tell whether two are the same file.
pub fn whole(url: &str) -> String {
    let page = web_sys::window().and_then(|window| window.location().href().ok()).unwrap_or_default();
    web_sys::Url::new_with_base(url, &page).map_or_else(|_| url.to_string(), |url| url.href())
}

/// Why each plugin that could not be loaded was left out.
pub fn problems() -> Vec<String> {
    PROBLEMS.with(|problems| problems.get())
}

/// Has whatever is being drawn drawn again when a plugin arrives or stops. `ask` calls this
/// each time a request is asked, because a plugin that arrives may answer it.
pub fn asked() {
    LOADED.with(|loaded| loaded.track());
}

/// An answer that is kept, and what it was worked out from: each thing that was read, by
/// the plugin or by a plugin it asked, and which version of it.
#[derive(Clone)]
struct Answered {
    answer: Option<Rc<Value>>,
    read: Rc<[(Read, u64)]>,
}

/// Whether the plugins are still being loaded. Whatever is being drawn is drawn again when
/// they all have been, or have been left out.
pub fn loading() -> bool {
    LOADING.with(|loading| loading.get())
}

/// Answers, by request and the JSON of its arguments.
type Kept = HashMap<(String, Vec<u8>), Answered>;

/// The state of something a plugin reads, as the plugin is told it: the state, the file if it
/// is loaded, and whether it is from before it last changed. The file is kept so that
/// another copy of it is never taken for the same one.
type State = (&'static str, Option<Arc<fetch::Raw>>, bool);

/// Whether two states are the same: the same state of the same copy of the file, or of a
/// file that says the same.
fn same(one: &State, other: &State) -> bool {
    one.0 == other.0 && one.2 == other.2 && match (&one.1, &other.1) {
        (Some(one), Some(other)) => Arc::ptr_eq(one, other) || one.get() == other.get(),
        (None, None) => true,
        _ => false,
    }
}

/// Something a plugin reads, with the plugin's name: each plugin that reads a thing is told
/// of it on its own.
type Read = (&'static str, What);

/// Text as a file that holds it, as JSON.
fn text(text: &str) -> Option<Arc<fetch::Raw>> {
    serde_json::value::RawValue::from_string(Value::from(text).to_string()).ok().map(Arc::new)
}

/// A report, and its file as it was written for a plugin.
type Written = (Arc<crate::model::Report>, Arc<fetch::Raw>);

/// A report as its file, for a plugin to read. The same copy is given for the same report.
fn written(month: &str, report: &Arc<crate::model::Report>) -> Option<Arc<fetch::Raw>> {
    thread_local! {
        static WRITTEN: RefCell<BTreeMap<String, Written>> = const { RefCell::new(BTreeMap::new()) };
    }
    WRITTEN.with_borrow_mut(|written| {
        if let Some((_, file)) = written.get(month).filter(|(of, _)| Arc::ptr_eq(of, report)) {
            return Some(file.clone());
        }
        let file = Arc::new(serde_json::value::to_raw_value(&**report).ok()?);
        written.insert(month.to_string(), (report.clone(), file.clone()));
        Some(file)
    })
}

/// A fetch as the state a plugin is told.
fn state_of<T>(fetched: &fetch::Fetched<T>, file: impl FnOnce(&Arc<T>) -> Option<Arc<fetch::Raw>>, old: bool) -> State {
    match fetched {
        fetch::Fetched::Loading => ("loading", None, false),
        fetch::Fetched::Missing => ("missing", None, false),
        fetch::Fetched::Unreadable => ("unreadable", None, false),
        fetch::Fetched::Failed => ("failed", None, false),
        fetch::Fetched::Loaded(loaded) => match file(loaded) {
            Some(file) => ("loaded", Some(file), old),
            None => ("unreadable", None, false),
        },
    }
}

thread_local! {
    /// The plugins that are running.
    static RUNNING: RefCell<Vec<Rc<Loaded>>> = const { RefCell::new(Vec::new()) };
    /// What each plugin was last told of each thing it reads.
    static TOLD: RefCell<BTreeMap<Read, State>> = const { RefCell::new(BTreeMap::new()) };
    /// How many times each thing has changed since the plugin was first told of it.
    static VERSIONS: RefCell<BTreeMap<Read, u64>> = const { RefCell::new(BTreeMap::new()) };
    /// What is read while each request that is being asked is worked out, the innermost last.
    static READING: RefCell<Vec<Vec<Read>>> = const { RefCell::new(Vec::new()) };
}

thread_local! {
    /// Whether a plugin would not answer since this was last cleared, because it was in the
    /// middle of answering. An answer worked out without it is not kept.
    static REFUSED: Cell<bool> = const { Cell::new(false) };
}

/// How many times a request is asked again because what it read had changed.
const TRIES: usize = 4;

/// The version of something a plugin reads. It is fetched if it has not been, and whatever
/// is being drawn is drawn again when it changes. If it is not as the plugin was last told,
/// the plugin is told, and it is a new version.
fn version(read: &Read) -> u64 {
    let version = || VERSIONS.with_borrow(|versions| versions.get(read).copied().unwrap_or(0));
    let Some(plugin) = RUNNING.with_borrow(|running| running.iter().find(|plugin| plugin.name == read.0).cloned()) else { return version() };
    let now = plugin.state(&read.1);
    // A plugin takes what it has not been given to be loading.
    let same = TOLD.with_borrow(|told| told.get(read).map_or(now.0 == "loading", |told| same(told, &now)));
    if !same && plugin.tell(&read.1, now.0, now.1.as_ref().map(|file| file.get()), now.2) {
        TOLD.with_borrow_mut(|told| told.insert(read.clone(), now));
        VERSIONS.with_borrow_mut(|versions| *versions.entry(read.clone()).or_default() += 1);
    }
    version()
}

/// Whether a key names a file: letters, digits, `-` and `_`, and at least one of them.
fn key(key: &str) -> bool {
    !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Drops every answer that is kept. Called when a plugin arrives or stops, because an answer
/// may hold what another plugin said, or did not.
fn forget_answers() {
    for plugin in RUNNING.with_borrow(Vec::clone) {
        plugin.kept.borrow_mut().clear();
        plugin.spent.borrow_mut().clear();
    }
}

/// A plugin's module, once it is running.
struct Loaded {
    /// Where it was loaded from, to say which plugin it is.
    url: String,
    name: &'static str,
    memory: WebAssembly::Memory,
    alloc: Function,
    free: Function,
    ask: Function,
    data: Function,
    read: Function,
    /// The kinds of data it reads, and whether each is one file.
    kinds: Vec<(&'static str, bool)>,
    /// What it reads of what the core has, by kind.
    reads: Vec<String>,
    /// The keys it keeps in the browser. Each pair is the plugin's key and the storage key.
    keeps: Vec<(&'static str, &'static str)>,
    /// The plugins it may ask requests named for them: those it needs and wants.
    uses: Vec<String>,
    /// The messages it takes.
    takes: Vec<String>,
    /// The name its section of the site is under, if it has one.
    section: Option<&'static str>,
    /// Whether it is being asked something. It is not asked anything else until it answers.
    busy: Cell<bool>,
    /// Whether it trapped. It is not called again once it has, as its memory may be in any state.
    dead: Cell<bool>,
    /// The answers it has given, by request and arguments. It is not asked again until what
    /// an answer was worked out from changes.
    kept: RefCell<Kept>,
    /// The answer it gave last, to share with the next one that is the same.
    recent: RefCell<Option<Rc<Value>>>,
    /// The requests that were asked as often as one is in one go, and then once more.
    spent: RefCell<std::collections::HashSet<(String, Vec<u8>)>>,
}

/// Calls an export with numbers. Returns what it returned, or None if the plugin trapped. An
/// export that returns nothing, as `crusti_free` does, returns `undefined`.
fn call(export: &Function, args: &[u32]) -> Option<JsValue> {
    let args: Array = args.iter().map(|arg| JsValue::from(*arg)).collect();
    export.apply(&JsValue::NULL, &args).ok()
}

/// The number an export returned. A wasm `i32` comes back signed.
fn number(returned: &JsValue) -> Option<u32> {
    returned.as_f64().map(|number| number as i64 as u32)
}

fn read(memory: &WebAssembly::Memory, ptr: u32, len: u32) -> Option<Vec<u8>> {
    // The memory as it is now. It moves when the memory grows, so it is not kept.
    let memory = Uint8Array::new(&memory.buffer());
    (ptr.checked_add(len)? <= memory.length()).then(|| memory.subarray(ptr, ptr + len).to_vec())
}

/// Takes a reply: reads it, then gives it back to the plugin with `free`, which is given the
/// pointer and the length of the whole reply.
fn reply(memory: &WebAssembly::Memory, free: impl Fn(u32, u32), ptr: u32) -> Option<Vec<u8>> {
    replied(memory, free, ptr).ok()
}

/// `reply`, saying whether one that could not be had was too long. One whose length goes past
/// the end of the memory is not given back, as how long it is is not known.
fn replied(memory: &WebAssembly::Memory, free: impl Fn(u32, u32), ptr: u32) -> Result<Vec<u8>, Unreplied> {
    if ptr == 0 {
        return Err(Unreplied::Failed);
    }
    let prefix = read(memory, ptr, abi::PREFIX).and_then(|prefix| prefix.try_into().ok()).ok_or(Unreplied::Failed)?;
    // In bytes, which a `u32` cannot hold for a memory of 4 GiB.
    let size = Reflect::get(&memory.buffer(), &"byteLength".into()).ok().and_then(|size| size.as_f64()).map_or(0, |size| size as u64);
    match abi::reply(ptr, prefix, size, MOST) {
        abi::Reply::Read { len, all } => {
            let bytes = read(memory, ptr + abi::PREFIX, len);
            free(ptr, all);
            bytes.ok_or(Unreplied::Failed)
        }
        abi::Reply::TooLong { all } => {
            free(ptr, all);
            Err(Unreplied::TooLong)
        }
        abi::Reply::Bad => Err(Unreplied::Failed),
    }
}

/// Says that a plugin was left out, or stopped: in the console, and in the footer.
fn problem(problem: String) {
    web_sys::console::warn_1(&JsValue::from_str(&problem));
    // Later, because this may be said while something is being drawn.
    wasm_bindgen_futures::spawn_local(async move { PROBLEMS.with(|problems| problems.update(|problems| problems.push(problem))) });
}

impl Loaded {
    /// Stops the plugin: it is not called again, and it no longer counts as there.
    fn stop(&self, why: &str) {
        if self.dead.replace(true) {
            return;
        }
        problem(format!("The plugin at {} stopped: {why}.", self.url));
        plugin::stopped(self.name);
        super::store::disown(self.name);
        RUNNING.with_borrow_mut(|running| running.retain(|plugin| plugin.name != self.name));
        if let Some(section) = self.section {
            pages::unregister(section);
        }
        // Whatever asked it is drawn again without it. Later, because this may happen while
        // something is being drawn.
        wasm_bindgen_futures::spawn_local(async {
            forget_answers();
            LOADED.with(|loaded| loaded.update(|loaded| *loaded += 1));
            super::reroute();
        });
    }

    /// Calls an export. If the plugin traps, it is stopped.
    fn call(&self, export: &Function, args: &[u32]) -> Option<JsValue> {
        if self.dead.get() {
            return None;
        }
        let returned = call(export, args);
        if returned.is_none() {
            self.stop("it failed while it was asked something");
        }
        returned
    }

    /// Gives back to the plugin what it made room for.
    fn free(&self, ptr: u32, len: u32) {
        self.call(&self.free, &[ptr, len]);
    }

    /// Writes bytes to room the plugin makes for them.
    fn write(&self, bytes: &[u8]) -> Option<(u32, u32)> {
        let len = u32::try_from(bytes.len()).ok()?;
        // There is no room if it returns 0.
        let ptr = self.call(&self.alloc, &[len]).and_then(|ptr| number(&ptr)).filter(|ptr| *ptr != 0)?;
        let memory = Uint8Array::new(&self.memory.buffer());
        if ptr.checked_add(len).is_none_or(|end| end > memory.length()) {
            // The room is not in its memory, so it is given back unused.
            self.free(ptr, len);
            return None;
        }
        memory.set(&Uint8Array::from(bytes), ptr);
        Some((ptr, len))
    }

    /// Asks the plugin a request, with the arguments as JSON. `Ok(None)` is the plugin saying
    /// it has no answer. `Err` is the asking going wrong, which says nothing of its answer, or
    /// the reply being too long to read.
    fn asked(&self, name: &str, args: &[u8]) -> Result<Option<Value>, Unreplied> {
        let name = self.write(name.as_bytes()).ok_or(Unreplied::Failed)?;
        let at = self.write(args).and_then(|args| {
            let at = self.call(&self.ask, &[name.0, name.1, args.0, args.1]);
            self.free(args.0, args.1);
            at
        });
        self.free(name.0, name.1);
        let at = at.and_then(|at| number(&at)).ok_or(Unreplied::Failed)?;
        if at == 0 {
            return Ok(None);
        }
        let replied = replied(&self.memory, |ptr, len| self.free(ptr, len), at);
        // A plugin that trapped as its reply was freed is not believed either.
        if self.dead.get() {
            return Err(Unreplied::Failed);
        }
        let bytes = replied?;
        let answer = serde_json::from_slice(&bytes).map_err(|_| Unreplied::Failed);
        // Not held while what was read from it is used.
        drop(bytes);
        answer.map(Some)
    }

    /// The state of something the plugin reads, as it is now. Whatever is being drawn is
    /// drawn again when it changes. What the plugin cannot read is missing.
    fn state(&self, what: &What) -> State {
        let missing = ("missing", None, false);
        if let Some((kind, one)) = self.kinds.iter().find(|(kind, _)| *kind == what.kind) {
            // A key is the name of a file in the kind's directory. One that could name a
            // file anywhere else is not fetched. A kind that is one file has no key.
            if if *one { !what.key.is_empty() } else { !key(&what.key) } {
                return missing;
            }
            let fetched = fetch::raw(Kind(kind), &what.key);
            return state_of(&fetched, |file| Some(file.clone()), fetch::unrefreshed(Kind(kind), &what.key));
        }
        let reads = |kind: &str| what.kind == kind && self.reads.iter().any(|reads| reads == kind);
        if reads(crate::core::REPORTS) && crate::model::is_month(&what.key) {
            let fetched = fetch::report(&what.key);
            return state_of(&fetched, |report| written(&what.key, report), fetch::unrefreshed(crate::model::MONTHS, &what.key));
        }
        if reads(crate::core::MONTHS) && what.key.is_empty() {
            // Not said until it is known, so that the plugin does not take this year's months
            // for all there are.
            let months = fetch::known_months().and_then(|months| serde_json::value::to_raw_value(&months).ok()).map(Arc::new);
            return months.map_or(missing, |months| ("loaded", Some(months), false));
        }
        if reads(crate::core::BRANCHES) && what.key.is_empty() {
            let branches = serde_json::value::to_raw_value(&files::branches()).ok().map(Arc::new);
            return branches.map_or(missing, |branches| ("loaded", Some(branches), false));
        }
        if reads(crate::core::LABELS) && what.key.is_empty() {
            let fetched = fetch::raw(Kind(crate::core::LABELS), "");
            return state_of(&fetched, |file| Some(file.clone()), fetch::unrefreshed(Kind(crate::core::LABELS), ""));
        }
        if reads(crate::core::MINUTE) && what.key.is_empty() {
            return ("loaded", text(&super::minute()), false);
        }
        if what.kind == crate::core::KEPT {
            let under = self.keeps.iter().find(|(key, _)| *key == what.key);
            return under.and_then(|(_, under)| super::store::kept(under)).map_or(missing, |kept| ("loaded", text(&kept), false));
        }
        missing
    }

    /// Gives the plugin something it reads: its state, the file if it is loaded, and whether
    /// that is from before it last changed. Returns whether the plugin took it.
    fn tell(&self, what: &What, state: &str, file: Option<&str>, old: bool) -> bool {
        if self.dead.get() || self.busy.get() {
            return false;
        }
        let of = serde_json::json!({ "kind": what.kind, "key": what.key, "state": state, "old": old }).to_string();
        let Some(of) = self.write(of.as_bytes()) else { return false };
        // No room is made for no file.
        let file = match file.filter(|file| !file.is_empty()) {
            Some(file) => self.write(file.as_bytes()),
            None => Some((0, 0)),
        };
        let took = file.is_some_and(|file| {
            let took = self.call(&self.data, &[of.0, of.1, file.0, file.1]).is_some();
            if file.1 > 0 {
                self.free(file.0, file.1);
            }
            took
        });
        self.free(of.0, of.1);
        took && !self.dead.get()
    }

    /// What the plugin has read since it was last asked this. None if it would not say, or
    /// what it said cannot be used: then what its answer depends on is not known.
    fn reads(&self) -> Option<Vec<Read>> {
        let at = self.call(&self.read, &[]).and_then(|at| number(&at))?;
        if at == 0 {
            return Some(Vec::new());
        }
        let read: Vec<(String, String)> = reply(&self.memory, |ptr, len| self.free(ptr, len), at).and_then(|read| serde_json::from_slice(&read).ok())?;
        Some(read.into_iter().map(|(kind, key)| (self.name, What { kind, key })).collect())
    }

    /// Keeps text in the browser for the plugin, under one of its keys.
    fn keeps(&self, key: (u32, u32), value: (u32, u32), soon: bool) -> Option<()> {
        let key = String::from_utf8(read(&self.memory, key.0, key.1)?).ok()?;
        let value = String::from_utf8(read(&self.memory, value.0, value.1)?).ok()?;
        // Not once it has stopped, when its keys are no longer its own.
        if self.dead.get() {
            return None;
        }
        let Some((_, under)) = self.keeps.iter().find(|(keeps, _)| *keeps == key) else {
            // Said, because the plugin goes on as if it were kept until the page is left.
            web_sys::console::warn_1(&format!("{} keeps \"{key}\", which is not in its `keeps`, so it is not kept", self.name).into());
            return None;
        };
        // While the plugin answers, something is being drawn, which must not change under it.
        if soon || self.busy.get() { super::store::keep_soon(under, value) } else { super::store::keep(under, &value) }
        Some(())
    }

    /// Sends the plugin a message, if it takes messages of that name. Its answer is not used.
    fn message(&self, name: &str, args: &Value) {
        if self.dead.get() || self.busy.get() || !self.takes.iter().any(|takes| takes == name) {
            return;
        }
        let mut args = args.clone();
        if name == slot::CHANGED {
            // The browser event carries the storage key. The plugin gets its own key.
            let key = self.keeps.iter().find(|(_, under)| args["key"] == *under).map(|(key, _)| *key);
            let Some(key) = key else { return };
            args["key"] = key.into();
        }
        let message = slot::Message { args, now: super::today() };
        let Ok(message) = serde_json::to_vec(&message) else { return };
        if self.asked(name, &message).is_err() {
            self.stop("it could not be sent a message");
            return;
        }
        // What it read is not fetched for it: a message is not asked again.
        self.reads();
    }

    /// Asks the plugin a request once, and does not keep the answer. Returns the answer, and
    /// what was read to work it out, by the plugin and by the plugins it asked. `Err` is why
    /// there is no answer to use: the plugin stopped, or was in the middle of answering
    /// something else, or its reply was too long, which does not stop it.
    fn once(&self, name: &str, args: &[u8]) -> Result<(Option<Value>, Vec<Read>), &'static str> {
        if self.dead.get() {
            return Err(saving::STOPPED);
        }
        if self.busy.get() {
            return Err(saving::BUSY);
        }
        READING.with_borrow_mut(|reading| reading.push(Vec::new()));
        // Whether a plugin it asks would not answer does not matter: nothing here is kept.
        let before = REFUSED.replace(false);
        self.busy.set(true);
        let answer = self.asked(name, args);
        let own = if self.dead.get() { None } else { self.reads() };
        self.busy.set(false);
        REFUSED.set(before);
        let mut read = READING.with_borrow_mut(|reading| reading.pop()).unwrap_or_default();
        let said = own.is_some();
        let answer = match saving::once(answer, said) {
            saving::Once::Asked(answer) => answer,
            saving::Once::Refused(why) => return Err(why),
            saving::Once::Stop => {
                self.stop("it could not be asked for a file, or its reply could not be used");
                return Err(saving::STOPPED);
            }
        };
        read.extend(own.unwrap_or_default());
        read.sort();
        read.dedup();
        Ok((answer, read))
    }

    /// Answers what the plugin asks other plugins, from inside a request it is answering. It
    /// returns a reply in the plugin's memory, or None if there is no answer.
    fn asks(&self, name: (u32, u32), args: (u32, u32), skip: u32) -> Option<u32> {
        let name = String::from_utf8(read(&self.memory, name.0, name.1)?).ok()?;
        let (named, _) = name.split_once('/')?;
        let args: Value = serde_json::from_slice(&read(&self.memory, args.0, args.1)?).ok()?;
        let answer = if named == self.name {
            // A request named for the plugin that asks it, which any other may answer.
            ask::nth(&name, &args, skip)?
        } else if skip == 0 && self.uses.iter().any(|uses| uses == named) {
            // A request named for a plugin it needs or wants, which only that plugin answers.
            asked();
            plugin::answered(named, &name, &args)?
        } else {
            return None;
        };
        let answer = serde_json::to_vec(&answer).ok()?;
        self.write(&abi::framed(&answer)).map(|(at, _)| at)
    }

    /// The plugin's answer to a request. It is the answer it gave before if it was asked
    /// before and nothing the answer was worked out from has changed.
    fn ask(&self, name: &str, args: &Value) -> Option<Value> {
        // Whatever asks is drawn again when a plugin arrives or stops, because the answers
        // are all dropped then, and this one may hold what another plugin said.
        asked();
        // A plugin that is in the middle of answering is not asked something else. Whatever
        // asked is told, so that an answer worked out without this one is not kept.
        if self.dead.get() || self.busy.get() {
            REFUSED.set(REFUSED.get() || self.busy.get());
            return None;
        }
        let key = (name.to_string(), serde_json::to_vec(args).ok()?);
        let mut last: Option<Answered> = None;
        for _ in 0..TRIES {
            let kept = self.kept.borrow().get(&key).cloned();
            if let Some(kept) = kept {
                // Each is looked at, so that all are fetched at once, and so that whatever is
                // being drawn is drawn again when any of them changes.
                let changed = kept.read.iter().filter(|(read, was)| version(read) != *was).count();
                if changed == 0 {
                    // Whatever asked this depends on what this read.
                    READING.with_borrow_mut(|reading| reading.last_mut().map(|reading| reading.extend(kept.read.iter().map(|(read, _)| read.clone()))));
                    return kept.answer.as_deref().cloned();
                }
                self.kept.borrow_mut().remove(&key);
            }
            READING.with_borrow_mut(|reading| reading.push(Vec::new()));
            // Whether a plugin this one asked would not answer, because it was answering.
            let before = REFUSED.replace(false);
            self.busy.set(true);
            let answer = self.asked(name, &key.1);
            let own = if self.dead.get() { Some(Vec::new()) } else { self.reads() };
            self.busy.set(false);
            let unanswered = REFUSED.replace(before);
            REFUSED.set(before || unanswered);
            let Some(own) = own else {
                READING.with_borrow_mut(|reading| reading.pop());
                self.stop("it would not say what it read");
                return None;
            };
            let mut read = READING.with_borrow_mut(|reading| reading.pop()).unwrap_or_default();
            read.extend(own);
            read.sort();
            read.dedup();
            // A plugin that cannot be asked, or whose reply cannot be used, is stopped, so that
            // it is not asked the same again on every draw.
            let Ok(answer) = answer else {
                self.stop("it could not be asked something, or its reply could not be used");
                return None;
            };
            // Many answers are the same, as an icon is, so one copy is shared between them.
            let shared = answer.map(|answer| {
                let mut recent = self.recent.borrow_mut();
                match recent.as_ref().filter(|recent| ***recent == answer) {
                    Some(recent) => recent.clone(),
                    None => recent.insert(Rc::new(answer)).clone(),
                }
            });
            // The versions as they are known now. The next turn looks at each, and asks again
            // if the plugin had not been told of one of them.
            let read: Rc<[(Read, u64)]> = VERSIONS.with_borrow(|versions| read.into_iter().map(|read| (versions.get(&read).copied().unwrap_or(0), read)).map(|(version, read)| (read, version)).collect());
            let answered = Answered { answer: shared, read };
            // Not if a plugin it asked would not answer: it is asked again the next time.
            if !unanswered {
                let mut kept = self.kept.borrow_mut();
                if kept.len() >= KEPT {
                    kept.clear();
                }
                kept.insert(key.clone(), answered.clone());
            }
            last = Some(answered);
        }
        // It was asked as often as it is in one go, and what it read last has not been looked
        // at. Each is, so that it is fetched and whatever is being drawn is drawn again when
        // it changes, which asks this again.
        let last = last?;
        let changed = last.read.iter().filter(|(read, was)| version(read) != *was).count();
        // Once for each request, so that a plugin which reads something else every time it
        // is asked does not have the page drawn without end.
        if changed > 0 && self.spent.borrow_mut().insert(key) {
            // The plugin was only now told of something that was there already, so nothing
            // else will have this asked again. Later, because something is being drawn.
            wasm_bindgen_futures::spawn_local(async { LOADED.with(|loaded| loaded.update(|loaded| *loaded += 1)) });
        }
        READING.with_borrow_mut(|reading| reading.last_mut().map(|reading| reading.extend(last.read.iter().map(|(read, _)| read.clone()))));
        last.answer.as_deref().cloned()
    }
}

/// Waits for a time, in milliseconds.
async fn wait(ms: i32) {
    let promise = js_sys::Promise::new(&mut |done, _| {
        if let Some(window) = web_sys::window() {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&done, ms);
        }
    });
    let _ = JsFuture::from(promise).await;
}

/// The state of something a plugin reads, as it is now.
fn state_now(read: &Read) -> &'static str {
    let plugin = RUNNING.with_borrow(|running| running.iter().find(|plugin| plugin.name == read.0).cloned());
    plugin.map_or("missing", |plugin| plugin.state(&read.1).0)
}

/// The versions of what was read, as they are known now.
fn versions(read: &[Read]) -> Vec<u64> {
    VERSIONS.with_borrow(|versions| read.iter().map(|read| versions.get(read).copied().unwrap_or(0)).collect())
}

/// The file a plugin builds for a download, or why there is none, as the reader is told. The
/// plugin is asked the download's request, with a message, as it is sent one. If it has no
/// answer, what it read is fetched and given to it, and it is asked again, until it answers,
/// or has none once all it read has arrived or could not be fetched (`saving::next`). The
/// answer is not kept. Once `wanted` says the download is not, as the page was left, the
/// plugin is not asked again, and there is no file.
async fn prepared(plugin: Rc<Loaded>, name: String, args: Value, wanted: plugin::Wanted) -> Result<file::Ready, String> {
    if !file::taken(plugin.name, &plugin.takes, &name) {
        return Err(saving::NOT_TAKEN.into());
    }
    let message = serde_json::to_vec(&slot::Message { args, now: super::today() }).map_err(|_| saving::NOT_TAKEN.to_string())?;
    let started = js_sys::Date::now();
    let mut asked = 0;
    loop {
        if !wanted() {
            return Err(saving::CANCELLED.into());
        }
        // What runs after the reader pressed the button is not under a page, and what the
        // plugin reads is under the app. Nothing here is drawn, so nothing it reads is tracked.
        let (answer, read) = super::within(|| untrack(|| plugin.once(&name, &message)))?;
        asked += 1;
        if let Some(answer) = answer {
            return file::answer(answer);
        }
        // What the plugin had been told of what it read when it was asked. It is told what
        // changes as it arrives.
        let was = versions(&read);
        loop {
            let states: Vec<&str> = super::within(|| {
                untrack(|| {
                    read.iter()
                        .map(|read| {
                            version(read);
                            state_now(read)
                        })
                        .collect()
                })
            });
            if plugin.dead.get() {
                return Err(saving::STOPPED.into());
            }
            if !wanted() {
                return Err(saving::CANCELLED.into());
            }
            match saving::next(asked, js_sys::Date::now() - started, &states, versions(&read) != was) {
                saving::Next::Wait => wait(saving::LOOK).await,
                saving::Next::Ask => break,
                saving::Next::Stop(why) => return Err(why.into()),
            }
        }
    }
}

/// Something for a plugin to import that the site does not provide. It fails if it is called.
fn unprovided() -> JsValue {
    Closure::<dyn Fn()>::new(|| wasm_bindgen::throw_str("this site does not provide what the plugin imports")).into_js_value()
}

/// What a plugin imports to ask other plugins: `crusti.ask`. `plugin` is the plugin, once it
/// is running.
fn asking(plugin: Rc<RefCell<Option<Rc<Loaded>>>>) -> JsValue {
    let ask = move |name_ptr: u32, name_len: u32, args_ptr: u32, args_len: u32, skip: u32| -> u32 {
        // Not held while it is asked, because what answers may ask this plugin something.
        let plugin = plugin.borrow().clone();
        plugin.and_then(|plugin| plugin.asks((name_ptr, name_len), (args_ptr, args_len), skip)).unwrap_or(0)
    };
    Closure::<dyn Fn(u32, u32, u32, u32, u32) -> u32>::new(ask).into_js_value()
}

/// What a plugin imports to keep something in the browser: `crusti.keep`.
fn keeping(plugin: Rc<RefCell<Option<Rc<Loaded>>>>) -> JsValue {
    let keep = move |key_ptr: u32, key_len: u32, value_ptr: u32, value_len: u32, soon: u32| {
        let plugin = plugin.borrow().clone();
        plugin.and_then(|plugin| plugin.keeps((key_ptr, key_len), (value_ptr, value_len), soon != 0));
    };
    Closure::<dyn Fn(u32, u32, u32, u32, u32)>::new(keep).into_js_value()
}

/// Text that is kept for as long as the site is open, as a plugin's names are.
fn kept_text(text: &str) -> &'static str {
    Box::leak(text.to_string().into_boxed_str())
}

/// Whether a name a plugin gives is plain: lowercase letters, digits and `-`, in parts
/// separated by `/`, none of them empty.
fn plain(name: &str) -> bool {
    !name.is_empty() && name.split('/').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
}

/// The arguments of a request about a page of a plugin's section.
fn page_of(rest: &str) -> slot::Page {
    // The day, and not the time, so that the plugin is asked the same thing all day.
    slot::Page {
        rest: rest.into(),
        // Not what tables keep in it, which the core sifts them by (`sift`).
        query: crate::sift::own_query(super::ui::query()),
        asked: super::dialog::asked(),
        data: files::data(""),
        months: fetch::report_months(),
        year: super::this_year(),
        today: super::today()[..10].to_string(),
    }
}

/// Starts a plugin from its module, and registers what it answers. Returns its name. The
/// module is null if it could not be fetched, and undefined if it could not be compiled.
async fn load(url: &str, module: JsValue) -> Result<String, String> {
    if module.is_null() {
        return Err("it could not be fetched".into());
    }
    let module: WebAssembly::Module = module.dyn_into().map_err(|_| "it is not a plugin this site can run")?;
    // A plugin imports `crusti.ask` and `crusti.keep`, and nothing else. One that imports
    // more is for another ABI. Any other function it imports is replaced with one that fails if called, so that
    // it can still say which ABI that is.
    let wanted = WebAssembly::Module::imports(&module);
    // By module, then name. The names are the plugin's, so they are gathered here first, and
    // the objects made from them have no prototype: a name such as `__proto__` is only a name.
    let mut functions: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for want in wanted.iter() {
        let field = |field: &str| Reflect::get(&want, &field.into()).ok().and_then(|field| field.as_string()).unwrap_or_default();
        if field("kind") == "function" {
            functions.entry(field("module")).or_default().push(field("name"));
        }
    }
    let bare = || Object::create(JsValue::NULL.unchecked_ref());
    let imports = bare();
    let running: Rc<RefCell<Option<Rc<Loaded>>>> = Rc::default();
    let mut others = wanted.length();
    for (module, names) in functions {
        let from = bare();
        for name in names {
            let provided = match (module.as_str(), name.as_str()) {
                ("crusti", "ask") => Some(asking(running.clone())),
                ("crusti", "keep") => Some(keeping(running.clone())),
                _ => None,
            };
            others -= u32::from(provided.is_some());
            let _ = Reflect::set(&from, &name.into(), &provided.unwrap_or_else(unprovided));
        }
        let _ = Reflect::set(&imports, &module.into(), &from);
    }
    let started: WebAssembly::Instance = JsFuture::from(WebAssembly::instantiate_module(&module, &imports)).await.ok().and_then(|instance| instance.dyn_into().ok()).ok_or("it is not a plugin this site can run")?;
    let exports = started.exports();
    let export = |name: &str| Reflect::get(&exports, &name.into()).ok().and_then(|export| export.dyn_into::<Function>().ok()).ok_or(format!("it does not export {name}"));
    let memory = Reflect::get(&exports, &"memory".into()).ok().and_then(|memory| memory.dyn_into::<WebAssembly::Memory>().ok()).ok_or("it does not export its memory")?;
    // Read the manifest first, using only `memory`, `crusti_plugin` and `crusti_free`, so that
    // a plugin for another ABI is reported as one.
    let free = export("crusti_free")?;
    let freed = Cell::new(true);
    let giving_back = |ptr, len| freed.set(call(&free, &[ptr, len]).is_some());
    let manifest = call(&export("crusti_plugin")?, &[]).and_then(|at| reply(&memory, giving_back, number(&at)?));
    if !freed.get() {
        return Err("it failed as it started".into());
    }
    let manifest: Option<Manifest> = manifest.and_then(|manifest| serde_json::from_slice(&manifest).ok());
    let manifest = manifest.filter(|manifest| !manifest.abi.is_empty() && !manifest.name.is_empty()).ok_or("it does not say what it is")?;
    if !abi::compatible(abi::VERSION, &manifest.abi) {
        return Err(format!("it is built for ABI {}, and this site has {}", manifest.abi.join(", "), abi::VERSION));
    }
    if others > 0 {
        return Err("it imports what this site does not provide".into());
    }
    if !plain(&manifest.name) || manifest.name.contains('/') || manifest.name == "crusti" {
        return Err(format!("its name, \"{}\", cannot be used", manifest.name));
    }
    // Nothing is drawn as a plugin loads, so nothing that is read here is tracked.
    if untrack(|| plugin::has(&manifest.name)) {
        return Err(format!("its name, \"{}\", is taken", manifest.name));
    }
    if let Some(needs) = manifest.needs.iter().find(|needs| !untrack(|| plugin::has(needs))) {
        return Err(format!("it needs the plugin {needs}, which is not there"));
    }
    let name = kept_text(&manifest.name);
    // Everything that can leave the plugin out is checked before anything of it is registered.
    let (alloc, ask, given, read) = (export("crusti_alloc")?, export("crusti_ask")?, export("crusti_data")?, export("crusti_read")?);
    let fills = |request: &str| manifest.answers.iter().any(|answers| answers == request);
    let section = manifest.section.as_ref().filter(|_| fills(slot::PAGE)).map(|section| Claim { name: kept_text(&section.name), rest: section.rest });
    if fills(slot::HEADER) && section.is_none() {
        return Err("it has something for the header, and no section".into());
    }
    if let Some(claim) = section {
        pages::free(claim)?;
    }
    // The data it reads. A kind is named for the plugin, and is a directory or one file under
    // the site's data.
    for data in &manifest.data {
        let named = plain(&data.kind) && data.kind.strip_prefix(name).is_some_and(|rest| rest.starts_with('/'));
        let placed = data.at.strip_suffix('/').unwrap_or(&data.at).split('/').all(key);
        if !named || !placed {
            return Err(format!("the data it reads, \"{}\" at \"{}\", cannot be read here", data.kind, data.at));
        }
    }
    if let Some(reads) = manifest.reads.iter().find(|reads| !crate::core::KINDS.contains(&reads.as_str())) {
        return Err(format!("it reads \"{reads}\", which this site does not have"));
    }
    // What of it can be labelled is its own, named for it, and listed once.
    let own = |kind: &str| crate::labels::is_kind(kind) && kind.strip_prefix(name).is_some_and(|rest| rest.starts_with('/'));
    let labellable = |at: usize, kind: &str| own(kind) && !manifest.labelled[..at].iter().any(|other| other == kind);
    if let Some((_, labelled)) = manifest.labelled.iter().enumerate().find(|(at, kind)| !labellable(*at, kind)) {
        return Err(format!("it says \"{labelled}\" can be labelled, which is not a kind of its own"));
    }
    // A message is named for the plugin, so that only its own views carry it (`view::own`).
    let taken = |takes: &str| takes == slot::CHANGED || (plain(takes) && takes.strip_prefix(name).is_some_and(|rest| rest.starts_with('/')));
    if let Some(takes) = manifest.takes.iter().find(|takes| !taken(takes) || manifest.answers.contains(takes)) {
        return Err(format!("it takes \"{takes}\", which is not a message to it"));
    }
    // The storage key is `<prefix>.<plugin>.<key>`, so a plugin cannot reach the keys of
    // another plugin, or of another site on the same origin.
    let twice = |at: usize, keeps: &str| manifest.keeps[..at].iter().any(|other| other == keeps);
    if let Some((_, keeps)) = manifest.keeps.iter().enumerate().find(|(at, keeps)| !key(keeps) || twice(*at, keeps)) {
        return Err(format!("it keeps \"{keeps}\", which it cannot here"));
    }
    let prefix = files::site().prefix;
    let keeps: Vec<(&'static str, &'static str)> = manifest.keeps.iter().map(|keeps| (kept_text(keeps), kept_text(&format!("{prefix}.{name}.{keeps}")))).collect();
    if let Some((keeps, _)) = keeps.iter().find(|(_, under)| !super::store::free(under)) {
        return Err(format!("it keeps \"{keeps}\", which it cannot here"));
    }
    // All of its kinds are registered, or none is.
    let one = |at: &str| !at.ends_with('/');
    let files = |data: &abi::Data| Files { at: kept_text(&data.at), named: if one(&data.at) { Named::One } else { Named::Each } };
    let reads: Vec<(Kind, Files)> = manifest.data.iter().map(|data| (Kind(kept_text(&data.kind)), files(data))).collect();
    // The site's labels are one file of the core's, fetched once whichever plugins read them.
    // No plugin's data is where they are, whether it reads them or not.
    let labels = (Kind(crate::core::LABELS), Files { at: LABELS_AT, named: Named::One });
    if let Some((kind, files)) = reads.iter().find(|(_, files)| files.overlaps(&labels.1)) {
        return Err(format!("the data it reads, \"{}\" at \"{}\", is where the site's labels are", kind.0, files.at));
    }
    let registered: Vec<(Kind, Files)> = reads.iter().copied().chain(manifest.reads.iter().any(|reads| reads == crate::core::LABELS).then_some(labels)).collect();
    fetch::register_loaded(&registered).map_err(|why| format!("the data it reads cannot be read here: {why}"))?;
    let kinds = reads.iter().map(|(kind, files)| (kind.0, files.named == Named::One)).collect();
    for (_, under) in &keeps {
        super::store::own(under, name);
    }
    let loaded = Rc::new(Loaded {
        url: url.to_string(),
        name,
        memory,
        alloc,
        free,
        ask,
        data: given,
        read,
        kinds,
        reads: manifest.reads.clone(),
        keeps,
        uses: manifest.needs.iter().chain(&manifest.wants).cloned().collect(),
        takes: manifest.takes.clone(),
        section: section.map(|section| section.name),
        busy: Cell::new(false),
        dead: Cell::new(false),
        kept: RefCell::default(),
        recent: RefCell::default(),
        spent: RefCell::default(),
    });
    if let Some(claim) = section {
        let page = move |rest: &str| plugin::viewed(name, slot::PAGE, &page_of(rest));
        let crumbs = move |rest: &str| plugin::asked(name, slot::CRUMBS, &page_of(rest)).unwrap_or_default();
        let header = fills(slot::HEADER).then(|| Rc::new(move || plugin::viewed(name, slot::HEADER, &serde_json::json!({}))) as Rc<dyn Fn() -> crate::view::View>);
        pages::register_loaded(claim, page, crumbs, header)?;
    }
    *running.borrow_mut() = Some(loaded.clone());
    for request in &manifest.answers {
        // What is named `crusti/…` is a slot, which only the core asks, of this plugin.
        if !request.starts_with("crusti/") {
            let (loaded, asked) = (loaded.clone(), request.clone());
            ask::answer(request, move |args| loaded.ask(&asked, args));
        }
    }
    let column = manifest.column.as_ref().map(|column| (kept_text(&column.title), kept_text(&column.class)));
    let asked = loaded.clone();
    let told = loaded.clone();
    let preparing = loaded.clone();
    plugin::loaded(plugin::Loaded {
        name,
        answers: manifest.answers,
        column,
        takes: manifest.takes.clone(),
        ask: Rc::new(move |request, args| asked.ask(request, args)),
        tell: Rc::new(move |message, args| told.message(message, args)),
        save: Rc::new(move |request, args, wanted| Box::pin(prepared(preparing.clone(), request.to_string(), args.clone(), wanted))),
    });
    RUNNING.with_borrow_mut(|running| running.push(loaded));
    forget_answers();
    LOADED.with(|loaded| loaded.update(|loaded| *loaded += 1));
    if section.is_some() {
        super::reroute();
    }
    Ok(manifest.name)
}

/// Loads each plugin. They are all fetched and compiled at once, so that a slow one does not
/// hold up the rest, and started in the order listed, so that a plugin can need one listed before it.
pub async fn load_all(urls: Vec<String>) {
    let fetching: Vec<js_sys::Promise> = urls
        .iter()
        .cloned()
        .map(|url| future_to_promise(async move { Ok(files::module(&url).await.map_or(JsValue::NULL, |module| module.map_or(JsValue::UNDEFINED, Into::into))) }))
        .collect();
    for (url, fetched) in urls.iter().zip(fetching) {
        let module = JsFuture::from(fetched).await.unwrap_or(JsValue::NULL);
        if let Err(why) = load(url, module).await {
            problem(format!("The plugin at {url} was left out: {why}."));
        }
    }
    LOADING.with(|loading| loading.set(false));
}
