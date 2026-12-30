//! The data as files, which is where all of it is from so far: JSON under where `config` says the
//! data is. The core's kinds are where `model::FILES` says, and a plugin's manifest says where its
//! own are. There is a manifest of the files there, which `live` keeps up with. And what the bucket they are in lists of what else is kept in it.

use super::source::{Finding, Getting, Got, Source, Tell};
use super::{live, window};
use crate::config::{Config, Where};
use crate::model::{self, Kind, Manifest, What};
use crate::route;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;

/// What says where the data is, beside the site, if whoever serves it says.
const CONFIG: &str = "config.json";
/// What says what there is under the data, as it is updated.
const MANIFEST: &str = "manifest.json";
/// How many pages of a listing are read, at most, each of up to a thousand names.
const PAGES: usize = 50;
/// What the bucket lists of commits, which is all that is from what it lists.
pub const ARTIFACTS: Kind = Kind("artifacts");

thread_local! {
    /// Where the data is, once the site is configured.
    static WHERE: RefCell<Where> = RefCell::new(Where::default());
    /// The site's configured title, logo and storage prefix.
    static SITE: RefCell<Site> = RefCell::new(Site::default());
}

/// The site's own settings from the configuration.
#[derive(Clone)]
pub struct Site {
    /// The configured title. None means the page's title is used.
    pub title: Option<String>,
    /// The configured logo URL. None means the page's icon is used.
    pub logo: Option<String>,
    /// The prefix for the browser storage keys of plugins.
    pub prefix: String,
    /// The order of the branches, as names and globs (`model::branch_order`).
    pub branches: Vec<String>,
    /// The section that is the first page. None means CI's own pages are.
    pub home: Option<String>,
}

impl Default for Site {
    fn default() -> Self {
        Site { title: None, logo: None, prefix: crate::config::PREFIX.into(), branches: crate::model::default_branches(), home: None }
    }
}

/// Returns the site's own settings from the configuration.
pub fn site() -> Site {
    SITE.with_borrow(Site::clone)
}

/// The order of the branches, as names and globs (`model::branch_order`).
pub fn branches() -> Vec<String> {
    SITE.with_borrow(|site| site.branches.clone())
}

/// The section that is the first page, if CI's own pages are not (`config`).
pub fn home() -> Option<String> {
    SITE.with_borrow(|site| site.home.clone())
}

/// Fetches a file as text, such as the logo. Returns None if the fetch fails.
pub async fn text(url: &str) -> Option<String> {
    match gloo_net::http::Request::get(url).send().await {
        Ok(response) if response.ok() => response.text().await.ok(),
        _ => None,
    }
}

/// A wasm file beside the site, such as a plugin, compiled. It is compiled as it arrives, if
/// it is served as wasm, so that it is ready when it has all arrived. None if it could not
/// be fetched, and an error if it could not be compiled. The fetch is given up after
/// `BYTES_MS`, so that one that never answers does not hold up whatever waits for it.
pub async fn module(url: &str) -> Option<Result<js_sys::WebAssembly::Module, ()>> {
    // Use the module the page compiled while loading, if it did and that worked.
    let began = js_sys::Date::now();
    let had = match preloaded(Some("modules"), url) {
        Some(compiling) => wasm_bindgen_futures::JsFuture::from(compiling).await.ok().and_then(|module| module.dyn_into().ok()),
        None => None,
    };
    if let Some(module) = had {
        return Some(Ok(module));
    }
    // The time spent waiting for the page's fetch counts towards `BYTES_MS`, so a plugin
    // that never answers holds the site up for that long in all, and no longer.
    let left = BYTES_MS - (js_sys::Date::now() - began) as i32;
    if left <= 0 {
        return None;
    }
    let stop = web_sys::AbortController::new().ok()?;
    // Kept until the fetch is over, and then dropped with its timer.
    let give_up = Closure::<dyn FnMut()>::new({
        let stop = stop.clone();
        move || stop.abort()
    });
    let window = web_sys::window()?;
    let timer = window.set_timeout_with_callback_and_timeout_and_arguments_0(give_up.as_ref().unchecked_ref(), left).ok()?;
    // A plugin the page lists under a name with a hash is named for its contents, so the
    // browser's cached copy is used without checking it again. Any other plugin's file can
    // change in place.
    let hashed = crate::config::shipped_name(url).is_some() && super::load::listed().iter().any(|listed| listed == url);
    let fetching = if hashed { gloo_net::http::Request::get(url) } else { request(url) };
    let module = match fetching.abort_signal(Some(&stop.signal())).send().await {
        Ok(response) if response.ok() => {
            let wasm = response.headers().get("content-type").is_some_and(|kind| kind.split(';').next().is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/wasm")));
            let compiling = if wasm {
                let response: web_sys::Response = response.into();
                Some(js_sys::WebAssembly::compile_streaming(&js_sys::Promise::resolve(&JsValue::from(response))))
            } else {
                // Something that serves it as anything else has it compiled once it is all here.
                response.binary().await.ok().map(|bytes| js_sys::WebAssembly::compile(&js_sys::Uint8Array::from(&bytes[..])))
            };
            match compiling {
                // Only an error of compiling says it is not wasm. Any other is of the fetch,
                // as when it is cut short or given up while it is compiled as it arrives.
                Some(compiling) => match wasm_bindgen_futures::JsFuture::from(compiling).await {
                    Ok(module) => Some(module.dyn_into().map_err(|_| ())),
                    Err(why) if why.is_instance_of::<js_sys::WebAssembly::CompileError>() => Some(Err(())),
                    Err(_) => None,
                },
                None => None,
            }
        }
        _ => None,
    };
    window.clear_timeout_with_handle(timer);
    module
}

/// How long `module` waits, in milliseconds.
const BYTES_MS: i32 = 30_000;

/// A request of the bucket, which is always checked with it rather than taken from the browser's
/// cache, as what is there is replaced in place as CI runs. What has not changed comes back as
/// not modified, which is cheap.
fn request(url: &str) -> gloo_net::http::RequestBuilder {
    gloo_net::http::Request::get(url).cache(web_sys::RequestCache::NoCache)
}

/// Takes something the page started fetching while it loaded (the script in `index.html`).
/// `group` is `modules` or `data`, and `key` is the URL. Without a group, `key` names a
/// single entry. An entry can be taken once, because a response can be read once. Entries
/// older than `PRELOADED_MS` are dropped, because the data may have changed since.
fn preloaded(group: Option<&str>, key: &str) -> Option<js_sys::Promise> {
    use js_sys::Reflect;
    let all = Reflect::get(&web_sys::window()?.into(), &"crustiPreloaded".into()).ok().filter(JsValue::is_object)?;
    let at = Reflect::get(&all, &"at".into()).ok().and_then(|at| at.as_f64())?;
    let of = match group {
        Some(group) => Reflect::get(&all, &group.into()).ok().filter(JsValue::is_object)?,
        None => all,
    };
    let found = Reflect::get(&of, &key.into()).ok()?.dyn_into::<js_sys::Promise>().ok()?;
    let _ = Reflect::delete_property(of.unchecked_ref::<js_sys::Object>(), &key.into());
    // A compiled plugin is named for its contents, so it does not go out of date.
    (group == Some("modules") || js_sys::Date::now() - at < PRELOADED_MS).then_some(found)
}

/// Tells the page's script that the site has started, so the script starts no more fetches.
/// The site fetches what it needs itself from here on.
fn started() {
    if let Ok(all) = js_sys::Reflect::get(&window().into(), &"crustiPreloaded".into())
        && all.is_object()
    {
        let _ = js_sys::Reflect::set(&all, &"started".into(), &JsValue::TRUE);
    }
}

/// Drops the data the page preloaded and the site has not used. This is done whenever the
/// site fetches the manifest itself, because a preloaded file may be older than that manifest.
fn forget_preloaded() {
    let all = js_sys::Reflect::get(&window().into(), &"crustiPreloaded".into()).ok().filter(|all| all.is_object());
    if let Some(all) = all {
        let _ = js_sys::Reflect::set(&all, &"data".into(), &js_sys::Object::new());
    }
}

/// How long a preloaded entry stays usable, in milliseconds.
const PRELOADED_MS: f64 = 30_000.0;

async fn get(url: String) -> Got {
    get_from(url).await.0
}

/// What the last fetch of a file gave.
enum Had {
    /// The file, which came with this `ETag`.
    Tagged(String),
    /// No file.
    Missing,
}

thread_local! {
    /// What the last fetch of each file of a kind gave, by its path under the data. A file
    /// that failed, could not be read, or came with no `ETag` has no entry.
    static HAD: RefCell<HashMap<String, Had>> = RefCell::new(HashMap::new());
}

/// Whether what the page had of a file is what the manifest lists for it.
fn listed(manifest: &Manifest, path: &str, kind: &str, had: &Had) -> bool {
    match had {
        Had::Tagged(etag) => manifest.lists(path, etag),
        // A manifest that names no file of a kind says nothing of that kind, so a missing
        // file of it may be there now.
        Had::Missing => !manifest.files.contains_key(path) && kept(|files| manifest.files.keys().any(|other| model::what_of(files, other).is_some_and(|what| what.kind == kind))),
    }
}

/// Fetches a file of a kind and notes which copy it is, for `Files::current`.
async fn get_file(path: String) -> Got {
    let url = data(&route::encode(&path, false));
    let (got, _, etag) = get_from(url).await;
    let had = match (&got, etag) {
        (Got::Text(_), Some(etag)) => Some(Had::Tagged(etag)),
        (Got::Missing, _) => Some(Had::Missing),
        _ => None,
    };
    HAD.with_borrow_mut(|all| match had {
        Some(had) => all.insert(path, had),
        None => all.remove(&path),
    });
    got
}

/// Fetches a file. Also returns whether the response is one the page preloaded, and the
/// `ETag` it came with, if it is a file and the page may read that.
async fn get_from(url: String) -> (Got, bool, Option<String>) {
    // Use the response the page fetched while loading, if there is one. Otherwise fetch.
    let had = match preloaded(Some("data"), &url) {
        Some(fetching) => wasm_bindgen_futures::JsFuture::from(fetching).await.ok().and_then(|response| response.dyn_into::<web_sys::Response>().ok()),
        None => None,
    };
    let preloaded = had.is_some();
    let response = match had {
        Some(response) => Ok(gloo_net::http::Response::from(response)),
        None => request(&url).send().await,
    };
    let etag = response.as_ref().ok().filter(|response| response.ok()).and_then(|response| response.headers().get("etag"));
    let got = match response {
        Err(_) => Got::Failed,
        // The bucket says that there is none either way, as it is not listed to everyone.
        Ok(response) if matches!(response.status(), 403 | 404) => Got::Missing,
        Ok(response) if !response.ok() => Got::Failed,
        // There, but what it is could not be had, as when it is cut short.
        Ok(response) => response.text().await.map_or(Got::Unreadable, Got::Text),
    };
    (got, preloaded, etag)
}

/// The URL of something under the data, by its path there.
pub fn data(path: &str) -> String {
    WHERE.with(|w| w.borrow().data(path))
}

/// Finds where the data is: as `config.json` beside the site says, if there is one, or else as
/// the site is served. It also stores the site's own settings (`site`). Returns the configured
/// plugin list, if there is one.
pub async fn configure() -> Option<Vec<String>> {
    started();
    let warn = |problem: &str| web_sys::console::warn_1(&format!("config.json: {problem}").into());
    let parsed = |text: Option<String>| {
        let config = text.and_then(|text| Config::parse(&text));
        if config.is_none() {
            warn("it is not a JSON object, so the defaults are used");
        }
        config
    };
    // Use the configuration the page fetched while loading. It is the text, or null if
    // there is no `config.json`. If that fetch failed, the file is fetched again here.
    let had = match preloaded(None, "config") {
        Some(fetching) => wasm_bindgen_futures::JsFuture::from(fetching).await.ok(),
        None => None,
    };
    let config = match had {
        Some(text) if text.is_null() => None,
        Some(text) => parsed(text.as_string()),
        None => match request(CONFIG).send().await {
            // No `config.json` is normal. The bucket answers 403 or 404 for a missing file.
            Ok(response) if matches!(response.status(), 403 | 404) => None,
            Ok(response) if response.ok() => parsed(response.text().await.ok()),
            _ => {
                warn("it could not be fetched, so the defaults are used");
                None
            }
        },
    };
    let location = window().location();
    let (host, path) = (location.host().unwrap_or_default(), location.pathname().unwrap_or_default());
    let mut config = config.unwrap_or_default();
    let plugins = config.plugins.take();
    for problem in &config.problems {
        warn(problem);
    }
    SITE.set(Site { title: config.title.take(), logo: config.logo.take(), prefix: config.prefix().to_string(), branches: config.branches(), home: config.home.take() });
    WHERE.with(|w| *w.borrow_mut() = config.resolve(&host, &path));
    plugins
}

/// What there is under the data, as whatever updates it says that it is now.
pub async fn manifest() -> Got {
    let (manifest, preloaded, _) = get_from(data(MANIFEST)).await;
    if !preloaded {
        forget_preloaded();
    }
    manifest
}

/// What the files at some paths under the data are, of those which are of a kind.
pub fn whats<'a>(paths: impl IntoIterator<Item = &'a str>) -> Vec<What> {
    kept(|files| paths.into_iter().filter_map(|path| model::what_of(files, path)).collect())
}

/// What changed since the manifest before, of what is of a kind, each of which is there now, or
/// is gone.
pub fn changes(manifest: &Manifest, before: &Manifest) -> Vec<(What, bool)> {
    let changed = manifest.changed(before).into_iter();
    kept(|files| changed.filter_map(|path| Some((model::what_of(files, path)?, manifest.files.contains_key(path)))).collect())
}

thread_local! {
    /// Where each kind's files are: the core's own, and those plugins have added.
    static KEPT: RefCell<Vec<(model::Kind, model::Files)>> = RefCell::new(model::FILES.to_vec());
}

/// Reads the table of where each kind's files are.
fn kept<T>(read: impl FnOnce(&[(model::Kind, model::Files)]) -> T) -> T {
    KEPT.with_borrow(|kept| read(kept))
}

/// Adds the kinds that a plugin reads to the file source: says where the files of each are.
/// It can be called once the site is watching, because nothing of the kinds has been fetched
/// yet, so nothing the manifest said before matters. It fails as `model::add_files` does, and then
/// none is added.
pub fn keep_loaded(reads: &[(model::Kind, model::Files)]) -> Result<Rc<dyn Source>, String> {
    KEPT.with_borrow_mut(|kept| {
        // Added to a copy, which only takes the table's place if all of them can be added.
        let mut all = kept.clone();
        for (kind, files) in reads {
            model::add_files(&mut all, *kind, *files)?;
        }
        *kept = all;
        Ok::<(), String>(())
    })?;
    Ok(source())
}

/// The files under the data.
pub struct Files;

/// What it is known by.
pub const ID: &str = "files";

impl Source for Files {
    fn id(&self) -> &'static str {
        ID
    }

    fn has(&self, kind: &str) -> bool {
        kept(|files| files.iter().any(|(of, _)| of.0 == kind))
    }

    fn get(&self, what: &What) -> Getting {
        let path = kept(|files| model::path_of(files, what));
        Box::pin(async move {
            match path {
                Some(path) => get_file(path).await,
                None => Got::Missing,
            }
        })
    }

    /// By the manifest as it was last read: the file came with the `ETag` of the copy the
    /// manifest lists, or it was missing and the manifest lists other files of its kind but
    /// not it.
    fn current(&self, what: &What) -> bool {
        let Some(path) = kept(|files| model::path_of(files, what)) else { return false };
        HAD.with_borrow(|all| all.get(&path).is_some_and(|had| live::last(|manifest| listed(manifest, &path, &what.kind, had)) == Some(true)))
    }

    /// From the bucket's listing, where there is a bucket, or else from the directory's, as a
    /// local server lists it: the names of all the JSON files there. Only of a kind whose files
    /// are each of something in the one directory, as the names alone say what they are of then.
    /// All of them, over as many pages as the bucket lists them in, or none, if not all could be
    /// read, as which there are is not known then.
    fn list(&self, kind: &str) -> Finding {
        let at = kept(|files| files.iter().find(|(of, files)| of.0 == kind && files.named == model::Named::Each).map(|(_, files)| files.at));
        let listing = at.and_then(|at| WHERE.with(|w| w.borrow().listing(at, false)));
        Box::pin(async move {
            let at = at?;
            // A directory, as it is served, is all there is of it: only a bucket lists in pages.
            let (url, pages) = match listing {
                Some(url) => (url, PAGES),
                None => (data(at), 1),
            };
            let mut keys = BTreeSet::new();
            let mut page = url.clone();
            for _ in 0..pages {
                let text = match request(&page).send().await {
                    Ok(response) if response.ok() => response.text().await.ok()?,
                    _ => return None,
                };
                if pages == 1 {
                    return Some(model::listed_in_directory(&text, at));
                }
                // A page which is not the bucket's listing is not the last of it.
                keys.extend(model::listed_in_bucket(&text, at)?);
                match model::next_page(&text) {
                    Some(token) => page = format!("{url}&pageToken={}", route::encode(&token, true)),
                    None => return Some(keys),
                }
            }
            None
        })
    }

    fn watch(&self, tell: Tell) {
        live::keep_up(tell);
    }
}

/// What the bucket lists under a prefix, which is what something is of: as its API gives it,
/// where there is a bucket. Nothing says when that changes.
pub struct Bucket;

impl Source for Bucket {
    fn id(&self) -> &'static str {
        "bucket"
    }

    fn has(&self, kind: &str) -> bool {
        kind == ARTIFACTS.0
    }

    fn get(&self, what: &What) -> Getting {
        let prefix = format!("{}/", route::encode(&what.key, true));
        let url = WHERE.with(|w| w.borrow().listing(&prefix, true));
        Box::pin(async move {
            match url {
                Some(url) => get(url).await,
                None => Got::Missing,
            }
        })
    }

    fn list(&self, _kind: &str) -> Finding {
        Box::pin(async { None })
    }

    fn watch(&self, _tell: Tell) {}
}

/// Whether there is a bucket, which can be listed.
pub fn has_bucket() -> bool {
    WHERE.with(|w| w.borrow().listing("", true).is_some())
}

pub fn source() -> Rc<dyn Source> {
    Rc::new(Files)
}

pub fn bucket() -> Rc<dyn Source> {
    Rc::new(Bucket)
}
