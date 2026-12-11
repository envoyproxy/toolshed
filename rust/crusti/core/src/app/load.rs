//! Loads the plugins that are built on their own.
//!
//! Each is a wasm module that speaks the ABI in `crusti_sdk::abi`. The site's page lists them
//! by URL, and its configuration can add more. They are loaded as the site starts, while the
//! first page is drawn, so the site never waits for a plugin. Whatever asked a request is
//! drawn again when a plugin arrives, unless it is a widget: a widget's drawing is not
//! tracked, so a widget that asks has to ask again itself. A plugin that cannot be loaded, or that fails when it
//! is asked something, is left out and the site says so. The site works without it.

use super::{files, plugin};
use crate::abi::{self, Manifest};
use crate::ask;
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

/// Has whatever is being drawn drawn again when a plugin is loaded. `ask` calls this each
/// time a request is asked, because a plugin that arrives may answer it.
pub fn asked() {
    LOADED.with(|loaded| loaded.track());
}

/// Answers, by request and the JSON of its arguments.
type Kept = HashMap<(String, Vec<u8>), Option<Rc<Value>>>;

/// A plugin's module, once it is running.
struct Loaded {
    /// Where it was loaded from, to say which plugin it is.
    url: String,
    name: String,
    memory: WebAssembly::Memory,
    alloc: Function,
    free: Function,
    ask: Function,
    /// Whether it trapped. It is not called again once it has, as its memory may be in any state.
    dead: Cell<bool>,
    /// The answers it has given, by request and arguments. An answer depends on nothing else,
    /// so it is not asked for twice.
    kept: RefCell<Kept>,
    /// The answer it gave last, to share with the next one that is the same.
    recent: RefCell<Option<Rc<Value>>>,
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
        plugin::stopped(&self.name);
        // Whatever asked it is drawn again without it. Later, because this may happen while
        // something is being drawn.
        wasm_bindgen_futures::spawn_local(async { LOADED.with(|loaded| loaded.update(|loaded| *loaded += 1)) });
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

    /// The plugin's answer to a request: the one it gave before, if it was asked before.
    fn ask(&self, name: &str, args: &Value) -> Option<Value> {
        if self.dead.get() {
            return None;
        }
        let key = (name.to_string(), serde_json::to_vec(args).ok()?);
        if let Some(kept) = self.kept.borrow().get(&key) {
            return kept.as_deref().cloned();
        }
        // A plugin that cannot be asked, or whose reply cannot be used, is stopped, so that it
        // is not asked the same again on every draw.
        let Ok(answer) = self.asked(name, &key.1) else {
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
        let mut kept = self.kept.borrow_mut();
        if kept.len() >= KEPT {
            kept.clear();
        }
        kept.insert(key, shared.clone());
        shared.as_deref().cloned()
    }
}

/// Something for a plugin to import that the site does not provide. It fails if it is called.
fn unprovided() -> JsValue {
    Closure::<dyn Fn()>::new(|| wasm_bindgen::throw_str("this site does not provide what the plugin imports")).into_js_value()
}

/// Starts a plugin from its bytes, and registers what it answers. Returns its name.
async fn load(url: &str, bytes: JsValue) -> Result<String, String> {
    if bytes.is_null() {
        return Err("it could not be fetched".into());
    }
    let module: WebAssembly::Module = JsFuture::from(WebAssembly::compile(&bytes)).await.ok().and_then(|module| module.dyn_into().ok()).ok_or("it is not a plugin this site can run")?;
    // A plugin imports nothing yet. One that does is for another ABI. Any function it imports
    // is replaced with one that fails if called, so that it can still say which ABI that is.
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
    for (module, names) in functions {
        let from = bare();
        for name in names {
            let _ = Reflect::set(&from, &name.into(), &unprovided());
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
    if wanted.length() > 0 {
        return Err("it imports what this site does not provide".into());
    }
    let loaded = Rc::new(Loaded { url: url.to_string(), name: manifest.name.clone(), memory, alloc: export("crusti_alloc")?, free, ask: export("crusti_ask")?, dead: Cell::new(false), kept: RefCell::default(), recent: RefCell::default() });
    if plugin::has(&manifest.name) {
        return Err(format!("its name, \"{}\", is taken", manifest.name));
    }
    if let Some(needs) = manifest.needs.iter().find(|needs| !plugin::has(needs)) {
        return Err(format!("it needs the plugin {needs}, which is not there"));
    }
    for name in manifest.answers {
        let (loaded, asked) = (loaded.clone(), name.clone());
        ask::answer(&name, move |args| loaded.ask(&asked, args));
    }
    plugin::loaded(&manifest.name);
    LOADED.with(|loaded| loaded.update(|loaded| *loaded += 1));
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
}
