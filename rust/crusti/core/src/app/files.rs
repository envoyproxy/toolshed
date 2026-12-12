//! The data as files, which is where all of it is from so far: JSON under where `config` says the
//! data is. The core's kinds are where `model::FILES` says, and a plugin says where its own are
//! with `keep`. There is a manifest of the files there, which `live` keeps up with. And what the bucket they are in lists of what else is kept in it.

use super::source::{Finding, Getting, Got, Source, Tell};
use super::{live, window};
use crate::config::{Config, Where};
use crate::model::{self, Kind, Manifest, What};
use crate::route;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use wasm_bindgen::JsCast;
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
}

/// The bytes of a file beside the site, such as a plugin. None if it could not be fetched.
/// The fetch is given up after `BYTES_MS`, so that one that never answers does not hold up
/// whatever waits for it.
pub async fn bytes(url: &str) -> Option<Vec<u8>> {
    let stop = web_sys::AbortController::new().ok()?;
    // Kept until the fetch is over, and then dropped with its timer.
    let give_up = Closure::<dyn FnMut()>::new({
        let stop = stop.clone();
        move || stop.abort()
    });
    let window = web_sys::window()?;
    let timer = window.set_timeout_with_callback_and_timeout_and_arguments_0(give_up.as_ref().unchecked_ref(), BYTES_MS).ok()?;
    let bytes = match request(url).abort_signal(Some(&stop.signal())).send().await {
        Ok(response) if response.ok() => response.binary().await.ok(),
        _ => None,
    };
    window.clear_timeout_with_handle(timer);
    bytes
}

/// How long `bytes` waits, in milliseconds.
const BYTES_MS: i32 = 30_000;

/// A request of the bucket, which is always checked with it rather than taken from the browser's
/// cache, as what is there is replaced in place as CI runs. What has not changed comes back as
/// not modified, which is cheap.
fn request(url: &str) -> gloo_net::http::RequestBuilder {
    gloo_net::http::Request::get(url).cache(web_sys::RequestCache::NoCache)
}

async fn get(url: String) -> Got {
    match request(&url).send().await {
        Err(_) => Got::Failed,
        // The bucket says that there is none either way, as it is not listed to everyone.
        Ok(response) if matches!(response.status(), 403 | 404) => Got::Missing,
        Ok(response) if !response.ok() => Got::Failed,
        // There, but what it is could not be had, as when it is cut short.
        Ok(response) => response.text().await.map_or(Got::Unreadable, Got::Text),
    }
}

/// The URL of something under the data, by its path there.
pub fn data(path: &str) -> String {
    WHERE.with(|w| w.borrow().data(path))
}

/// Finds where the data is: as `config.json` beside the site says, if there is one, or else as
/// the site is served. Returns the plugins the configuration lists, if it lists any.
pub async fn configure() -> Option<Vec<String>> {
    let config = match request(CONFIG).send().await {
        Ok(response) if response.ok() => response.text().await.ok().and_then(|text| Config::parse(&text)),
        _ => None,
    };
    let location = window().location();
    let (host, path) = (location.host().unwrap_or_default(), location.pathname().unwrap_or_default());
    let mut config = config.unwrap_or_default();
    let plugins = config.plugins.take();
    WHERE.with(|w| *w.borrow_mut() = config.resolve(&host, &path));
    plugins
}

/// What there is under the data, as whatever updates it says that it is now.
pub async fn manifest() -> Got {
    get(data(MANIFEST)).await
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
    /// Where each kind's files are: the core's own, and those plugins have added with `keep`.
    static KEPT: RefCell<Vec<(model::Kind, model::Files)>> = RefCell::new(model::FILES.to_vec());
}

/// Reads the table of where each kind's files are.
fn kept<T>(read: impl FnOnce(&[(model::Kind, model::Files)]) -> T) -> T {
    KEPT.with_borrow(|kept| read(kept))
}

/// Adds a kind to the file source: says where its files are, and returns the source to
/// register it with. A plugin calls this for each kind it keeps as files, while it is being
/// registered. Panics if a new kind is added after the site has started watching, because it
/// would miss what the manifest had already said of its files. Also panics as
/// `model::add_files` fails: if the kind is already kept elsewhere, or its files overlap
/// another kind's.
pub fn keep(kind: model::Kind, files: model::Files) -> Rc<dyn Source> {
    KEPT.with_borrow_mut(|kept| {
        let new = !kept.iter().any(|(of, _)| *of == kind);
        assert!(!(new && super::fetch::started()), "{} must be kept before the site starts watching", kind.0);
        if let Err(why) = model::add_files(kept, kind, files) {
            panic!("{why}");
        }
    });
    source()
}

/// Adds the kinds that a plugin loaded after the site started reads. Unlike `keep` it can be
/// called once the site is watching, because nothing of the kinds has been fetched yet, so
/// nothing the manifest said before matters. It fails as `model::add_files` does, and then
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
        let url = kept(|files| model::path_of(files, what)).map(|path| data(&route::encode(&path, false)));
        Box::pin(async move {
            match url {
                Some(url) => get(url).await,
                None => Got::Missing,
            }
        })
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
