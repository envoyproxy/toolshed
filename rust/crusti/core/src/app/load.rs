//! Loads the plugins that are built on their own.
//!
//! Each is a wasm module that speaks the ABI in `crusti_sdk::abi`. The site's page lists them
//! by URL, and its configuration can add more. They are loaded as the site starts, while the
//! first page is drawn, so the site's own pages do not wait for a plugin. Two things do, until
//! the plugins have all arrived or been left out: a page under a name a section could claim,
//! and whatever cannot tell yet whether a plugin it works with is there (`loading`). Whatever
//! asked a request is drawn again when a plugin arrives, unless it is a widget: a widget's
//! drawing is not tracked, so a widget that asks has to ask again itself. A plugin that
//! cannot be loaded, or that fails when it is asked something, is left out and the site says
//! so. The site works without it.
//!
//! A plugin's answers are kept, each with the data it read to work the answer out and what
//! it asked other plugins. The core fetches that data, gives it to the plugin, and asks
//! again whatever depended on it when it arrives or changes.

use super::{fetch, files, pages, plugin};
use crate::abi::{self, Manifest};
use crate::ask;
use crate::model::{Files, Kind, Named, What};
use crate::route::Claim;
use crate::slot;
use js_sys::{Array, Function, Object, Reflect, Uint8Array, WebAssembly};
use leptos::prelude::*;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, future_to_promise};

/// The most a plugin may reply with. Anything longer is taken as a mistake.
const MOST: u32 = 16 * 1024 * 1024;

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
/// is the path of a wasm file from the site's. Whatever builds the site writes the list.
pub fn listed() -> Vec<String> {
    let meta = web_sys::window().and_then(|window| window.document()).and_then(|document| document.query_selector("meta[name=crusti-plugins]").ok().flatten());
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
    read: Rc<[(What, u64)]>,
}

/// Whether the plugins are still being loaded. Whatever is being drawn is drawn again when
/// they all have been, or have been left out.
pub fn loading() -> bool {
    LOADING.with(|loading| loading.get())
}

/// Answers, by request and the JSON of its arguments.
type Kept = HashMap<(String, Vec<u8>), Answered>;

/// The state of something fetched, as a plugin is told it, and the file, if it is loaded. The
/// file is kept so that another copy of it is never taken for the same one.
type State = (&'static str, Option<std::sync::Arc<fetch::Raw>>);

/// Whether two states are the same state of the same copy of the file.
fn same(one: &State, other: &State) -> bool {
    one.0 == other.0 && match (&one.1, &other.1) {
        (Some(one), Some(other)) => std::sync::Arc::ptr_eq(one, other),
        (None, None) => true,
        _ => false,
    }
}

thread_local! {
    /// The plugins that are running.
    static RUNNING: RefCell<Vec<Rc<Loaded>>> = const { RefCell::new(Vec::new()) };
    /// What the plugin that reads each thing was last told of it.
    static TOLD: RefCell<BTreeMap<What, State>> = const { RefCell::new(BTreeMap::new()) };
    /// How many times each thing has changed since its plugin was first told of it.
    static VERSIONS: RefCell<BTreeMap<What, u64>> = const { RefCell::new(BTreeMap::new()) };
    /// What is read while each request that is being asked is worked out, the innermost last.
    static READING: RefCell<Vec<Vec<What>>> = const { RefCell::new(Vec::new()) };
}

thread_local! {
    /// Whether a plugin would not answer since this was last cleared, because it was in the
    /// middle of answering. An answer worked out without it is not kept.
    static REFUSED: Cell<bool> = const { Cell::new(false) };
}

/// How many times a request is asked again because what it read had changed.
const TRIES: usize = 4;

/// The plugin that reads a kind of data, and the kind as it has it.
fn reader(kind: &str) -> Option<(Rc<Loaded>, &'static str)> {
    RUNNING.with_borrow(|running| running.iter().find_map(|plugin| Some((plugin.clone(), *plugin.kinds.iter().find(|of| **of == kind)?))))
}

/// The version of something a plugin reads. It is fetched if it has not been, and whatever
/// is being drawn is drawn again when it changes. If it is not as its plugin was last told,
/// the plugin is told, and it is a new version.
fn version(what: &What) -> u64 {
    let version = || VERSIONS.with_borrow(|versions| versions.get(what).copied().unwrap_or(0));
    let Some((plugin, kind)) = reader(&what.kind) else { return version() };
    // A key is the name of a file in the kind's directory. One that could name a file
    // anywhere else is not fetched, and the plugin is told there is no such file.
    let fetched = if key(&what.key) { fetch::raw(Kind(kind), &what.key) } else { fetch::Fetched::Missing };
    let now: State = match &fetched {
        fetch::Fetched::Loading => ("loading", None),
        fetch::Fetched::Missing => ("missing", None),
        fetch::Fetched::Unreadable => ("unreadable", None),
        fetch::Fetched::Failed => ("failed", None),
        fetch::Fetched::Loaded(file) => ("loaded", Some(file.clone())),
    };
    // A plugin takes what it has not been given to be loading.
    let same = TOLD.with_borrow(|told| told.get(what).map_or(now.0 == "loading", |told| same(told, &now)));
    if !same && plugin.tell(what, now.0, fetched.loaded().map(|file| file.get())) {
        TOLD.with_borrow_mut(|told| told.insert(what.clone(), now));
        VERSIONS.with_borrow_mut(|versions| *versions.entry(what.clone()).or_default() += 1);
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
    /// The kinds of data it reads.
    kinds: Vec<&'static str>,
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
    /// What it read that is not its own, and was told it cannot read.
    refused: RefCell<std::collections::BTreeSet<What>>,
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
    if ptr == 0 {
        return None;
    }
    // A reply whose length cannot be read cannot be given back: its size is not known.
    let (len, all) = abi::framing(read(memory, ptr, abi::PREFIX)?.try_into().ok()?);
    let bytes = (len <= MOST).then(|| read(memory, ptr.checked_add(abi::PREFIX)?, len)).flatten();
    if let Some(all) = all {
        free(ptr, all);
    }
    bytes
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
    /// it has no answer. `Err` is the asking going wrong, which says nothing of its answer.
    fn asked(&self, name: &str, args: &[u8]) -> Result<Option<Value>, ()> {
        let name = self.write(name.as_bytes()).ok_or(())?;
        let at = self.write(args).and_then(|args| {
            let at = self.call(&self.ask, &[name.0, name.1, args.0, args.1]);
            self.free(args.0, args.1);
            at
        });
        self.free(name.0, name.1);
        let at = at.and_then(|at| number(&at)).ok_or(())?;
        if at == 0 {
            return Ok(None);
        }
        let answer = reply(&self.memory, |ptr, len| self.free(ptr, len), at).and_then(|answer| serde_json::from_slice(&answer).ok());
        // A plugin that trapped as its reply was freed is not believed either.
        answer.filter(|_| !self.dead.get()).map(Some).ok_or(())
    }

    /// Gives the plugin something it reads: its state, and the file if it is loaded. Returns
    /// whether the plugin took it.
    fn tell(&self, what: &What, state: &str, file: Option<&str>) -> bool {
        if self.dead.get() || self.busy.get() {
            return false;
        }
        let of = serde_json::json!({ "kind": what.kind, "key": what.key, "state": state }).to_string();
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

    /// What the plugin has read since it was last asked this: what is of the kinds that are
    /// its own, and then what is not, which it cannot read. None if it would not say, or what
    /// it said cannot be used: then what its answer depends on is not known.
    fn reads(&self) -> Option<(Vec<What>, Vec<What>)> {
        let at = self.call(&self.read, &[]).and_then(|at| number(&at))?;
        if at == 0 {
            return Some(Default::default());
        }
        let read: Vec<(String, String)> = reply(&self.memory, |ptr, len| self.free(ptr, len), at).and_then(|read| serde_json::from_slice(&read).ok())?;
        Some(read.into_iter().map(|(kind, key)| What { kind, key }).partition(|what| self.kinds.iter().any(|of| *of == what.kind)))
    }

    /// Answers what the plugin asks other plugins, from inside a request it is answering. It
    /// returns a reply in the plugin's memory, or None if there is no answer.
    fn asks(&self, name: (u32, u32), args: (u32, u32), skip: u32) -> Option<u32> {
        let name = String::from_utf8(read(&self.memory, name.0, name.1)?).ok()?;
        // A request is named for the plugin that asks it.
        if !name.strip_prefix(self.name).is_some_and(|rest| rest.starts_with('/')) {
            return None;
        }
        let args: Value = serde_json::from_slice(&read(&self.memory, args.0, args.1)?).ok()?;
        let answer = serde_json::to_vec(&ask::nth(&name, &args, skip)?).ok()?;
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
                let changed = kept.read.iter().filter(|(what, was)| version(what) != *was).count();
                if changed == 0 {
                    // Whatever asked this depends on what this read.
                    READING.with_borrow_mut(|reading| reading.last_mut().map(|reading| reading.extend(kept.read.iter().map(|(what, _)| what.clone()))));
                    return kept.answer.as_deref().cloned();
                }
                self.kept.borrow_mut().remove(&key);
            }
            READING.with_borrow_mut(|reading| reading.push(Vec::new()));
            // Whether a plugin this one asked would not answer, because it was answering.
            let before = REFUSED.replace(false);
            self.busy.set(true);
            let answer = self.asked(name, &key.1);
            let reads = if self.dead.get() { Some(Default::default()) } else { self.reads() };
            self.busy.set(false);
            let unanswered = REFUSED.replace(before);
            REFUSED.set(before || unanswered);
            let Some((own, others)) = reads else {
                READING.with_borrow_mut(|reading| reading.pop());
                self.stop("it would not say what it read");
                return None;
            };
            // It is told once that it cannot read what is not its own, so that it does not
            // wait for it. What it answered before it was told is not kept.
            let told = |what: &What| !self.refused.borrow().contains(what) && self.tell(what, "missing", None) && self.refused.borrow_mut().insert(what.clone());
            let refused = others.iter().filter(|what| told(what)).count() + usize::from(unanswered);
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
            let read: Rc<[(What, u64)]> = VERSIONS.with_borrow(|versions| read.into_iter().map(|what| (versions.get(&what).copied().unwrap_or(0), what)).map(|(version, what)| (what, version)).collect());
            last = Some(Answered { answer: shared, read });
            if refused == 0 {
                let mut kept = self.kept.borrow_mut();
                if kept.len() >= KEPT {
                    kept.clear();
                }
                kept.insert(key.clone(), last.clone()?);
            }
        }
        // It was asked as often as it is in one go, and what it read last has not been looked
        // at. Each is, so that it is fetched and whatever is being drawn is drawn again when
        // it changes, which asks this again.
        let last = last?;
        let changed = last.read.iter().filter(|(what, was)| version(what) != *was).count();
        // Once for each request, so that a plugin which reads something else every time it
        // is asked does not have the page drawn without end.
        if changed > 0 && self.spent.borrow_mut().insert(key) {
            // The plugin was only now told of something that was there already, so nothing
            // else will have this asked again. Later, because something is being drawn.
            wasm_bindgen_futures::spawn_local(async { LOADED.with(|loaded| loaded.update(|loaded| *loaded += 1)) });
        }
        READING.with_borrow_mut(|reading| reading.last_mut().map(|reading| reading.extend(last.read.iter().map(|(what, _)| what.clone()))));
        last.answer.as_deref().cloned()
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
    slot::Page { rest: rest.into(), months: fetch::report_months(), year: super::this_year(), today: super::today()[..10].to_string() }
}

/// Starts a plugin from its bytes, and registers what it answers. Returns its name.
async fn load(url: &str, bytes: JsValue) -> Result<String, String> {
    if bytes.is_null() {
        return Err("it could not be fetched".into());
    }
    let module: WebAssembly::Module = JsFuture::from(WebAssembly::compile(&bytes)).await.ok().and_then(|module| module.dyn_into().ok()).ok_or("it is not a plugin this site can run")?;
    // A plugin imports `crusti.ask` and nothing else. One that imports more is for another
    // ABI. Any other function it imports is replaced with one that fails if called, so that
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
            let provided = module == "crusti" && name == "ask";
            others -= u32::from(provided);
            let _ = Reflect::set(&from, &name.into(), &if provided { asking(running.clone()) } else { unprovided() });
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
    if plugin::has(&manifest.name) {
        return Err(format!("its name, \"{}\", is taken", manifest.name));
    }
    if let Some(needs) = manifest.needs.iter().find(|needs| !plugin::has(needs)) {
        return Err(format!("it needs the plugin {needs}, which is not there"));
    }
    let name = kept_text(&manifest.name);
    // Everything that can leave the plugin out is checked before anything of it is registered.
    let (alloc, ask, given, read) = (export("crusti_alloc")?, export("crusti_ask")?, export("crusti_data")?, export("crusti_read")?);
    let fills = |request: &str| manifest.answers.iter().any(|answers| answers == request);
    let section = manifest.section.as_ref().filter(|_| fills(slot::PAGE)).map(|section| Claim { name: kept_text(&section.name), rest: section.rest });
    if let Some(claim) = section {
        pages::free(claim)?;
    }
    // The data it reads. A kind is named for the plugin, and its files are in a directory
    // under the site's data.
    for data in &manifest.data {
        let named = plain(&data.kind) && data.kind.strip_prefix(name).is_some_and(|rest| rest.starts_with('/'));
        let placed = data.at.strip_suffix('/').is_some_and(|at| at.split('/').all(|part| plain(part) || (!part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))));
        if !named || !placed {
            return Err(format!("the data it reads, \"{}\" at \"{}\", cannot be read here", data.kind, data.at));
        }
    }
    // All of its kinds are registered, or none is.
    let reads: Vec<(Kind, Files)> = manifest.data.iter().map(|data| (Kind(kept_text(&data.kind)), Files { at: kept_text(&data.at), named: Named::Each })).collect();
    fetch::register_loaded(&reads).map_err(|why| format!("the data it reads cannot be read here: {why}"))?;
    let kinds = reads.iter().map(|(kind, _)| kind.0).collect();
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
        section: section.map(|section| section.name),
        busy: Cell::new(false),
        dead: Cell::new(false),
        kept: RefCell::default(),
        recent: RefCell::default(),
        refused: RefCell::default(),
        spent: RefCell::default(),
    });
    if let Some(claim) = section {
        let page = move |rest: &str| plugin::viewed(name, slot::PAGE, &page_of(rest));
        let crumbs = move |rest: &str| plugin::asked(name, slot::CRUMBS, &page_of(rest)).unwrap_or_default();
        pages::register_loaded(claim, page, crumbs)?;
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
    plugin::loaded(plugin::Loaded { name, answers: manifest.answers, column, ask: Rc::new(move |request, args| asked.ask(request, args)) });
    RUNNING.with_borrow_mut(|running| running.push(loaded));
    forget_answers();
    LOADED.with(|loaded| loaded.update(|loaded| *loaded += 1));
    if section.is_some() {
        super::reroute();
    }
    Ok(manifest.name)
}

/// Loads each plugin. They are all fetched at once, so that a slow one does not hold up the
/// rest, and started in the order listed, so that a plugin can need one listed before it.
/// Call it once the plugins built with the site are registered, because a plugin may need one
/// of them and cannot take the name of one.
pub async fn load_all(urls: Vec<String>) {
    let fetching: Vec<js_sys::Promise> = urls
        .iter()
        .cloned()
        .map(|url| future_to_promise(async move { Ok(files::bytes(&url).await.map_or(JsValue::NULL, |bytes| Uint8Array::from(&bytes[..]).into())) }))
        .collect();
    for (url, fetched) in urls.iter().zip(fetching) {
        let bytes = JsFuture::from(fetched).await.unwrap_or(JsValue::NULL);
        if let Err(why) = load(url, bytes).await {
            problem(format!("The plugin at {url} was left out: {why}."));
        }
    }
    LOADING.with(|loading| loading.set(false));
}
