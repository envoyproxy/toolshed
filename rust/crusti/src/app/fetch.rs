//! Fetching what the pages are of, from where `config` says that it is: the reports of months,
//! the test results of months, the badges of branches, who is on-call and what they have to do,
//! and what is kept of commits.
//!
//! What there is none of, or could not be read, is not fetched again. What could not be fetched
//! at all is, the next time a page is gone to, as that may have been the network.

use super::{flash, this_year, today, window};
use crate::config::{Config, Where};
use crate::model::{self, Badge, Kind, Manifest, Report, Rotation, Tasks, TestMonth};
use crate::route;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::de::DeserializeOwned;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

/// What says where the data is, beside the site, if whoever serves it says.
const CONFIG: &str = "config.json";
/// What says what there is under the data, as it is updated.
const MANIFEST: &str = "manifest.json";

/// Something fetched, while it is and once it has been.
pub enum Fetched<T> {
    Loading,
    /// There is none.
    Missing,
    /// There is, but it could not be read.
    Unreadable,
    /// It could not be fetched.
    Failed,
    Loaded(Arc<T>),
}

impl<T> Clone for Fetched<T> {
    fn clone(&self) -> Self {
        match self {
            Fetched::Loading => Fetched::Loading,
            Fetched::Missing => Fetched::Missing,
            Fetched::Unreadable => Fetched::Unreadable,
            Fetched::Failed => Fetched::Failed,
            Fetched::Loaded(found) => Fetched::Loaded(found.clone()),
        }
    }
}

impl<T> Fetched<T> {
    pub fn is_loading(&self) -> bool {
        matches!(self, Fetched::Loading)
    }

    pub fn loaded(&self) -> Option<&Arc<T>> {
        match self {
            Fetched::Loaded(found) => Some(found),
            _ => None,
        }
    }

    /// Whether there is one, which could not be had.
    pub fn is_problem(&self) -> bool {
        matches!(self, Fetched::Unreadable | Fetched::Failed)
    }

    /// How it was had, as what is known of it is.
    pub fn had(&self) -> model::Had {
        match self {
            Fetched::Loading => model::Had::Loading,
            Fetched::Missing => model::Had::Missing,
            Fetched::Unreadable => model::Had::Unreadable,
            Fetched::Failed => model::Had::Failed,
            Fetched::Loaded(_) => model::Had::Loaded,
        }
    }
}

/// What has been fetched of a kind, by what it is of, which the pages share. Each is a signal of
/// its own, so that what reads one is told when it changes, and not when another does. The map is
/// only told of when one is forgotten. It is kept for as long as the site is open, whatever
/// registered it, and not only for as long as that is there.
pub type Store<T> = ArcRwSignal<HashMap<String, ArcRwSignal<Fetched<T>>>>;

/// What is in a store of something, as it is fetched, which whoever reads it is told of when it
/// changes.
fn read<T: Send + Sync + 'static>(store: &Store<T>, key: &str) -> Fetched<T> {
    store.with(|s| s.get(key).cloned()).map_or(Fetched::Loading, |entry| entry.get())
}

/// A kind of thing which is fetched, and what it is read as, by which its store is found. It is
/// to be registered before it is first read, with `register`.
pub struct Of<T> {
    /// What it is known by, of those which are registered.
    id: &'static str,
    /// Which files under the data it is, if it is there, so that it is fetched again as they
    /// change.
    kind: Option<&'static Kind>,
    read: PhantomData<fn() -> T>,
}

impl<T> Clone for Of<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Of<T> {}

impl<T> Of<T> {
    /// Of files under the data, which the manifest says of.
    pub const fn under(kind: &'static Kind) -> Of<T> {
        Of { id: kind.at, kind: Some(kind), read: PhantomData }
    }

    /// Of what is elsewhere, which nothing says has changed.
    pub const fn elsewhere(id: &'static str) -> Of<T> {
        Of { id, kind: None, read: PhantomData }
    }
}

/// The reports of months.
pub const MONTHS: Of<Report> = Of::under(&model::MONTHS);
/// The test results of months.
pub const TESTS: Of<TestMonth> = Of::under(&model::TESTS);
/// The badges of branches.
pub const BADGES: Of<Badge> = Of::under(&model::BADGES);
/// The rotation of who is on-call.
pub const ROTATION: Of<Rotation> = Of::under(&model::ROTATION);
/// What whoever is on-call has to do.
pub const TASKS: Of<Tasks> = Of::under(&model::TASKS);
/// What the bucket lists of commits.
const LISTINGS: Of<Listing> = Of::elsewhere("listings");

/// The store of a kind, whatever it is read as, for what is done with all of them.
trait Held {
    fn id(&self) -> &'static str;
    fn kind(&self) -> Option<&'static Kind>;
    fn any(&self) -> &dyn Any;
    /// Forgets what could not be fetched.
    fn forget_failed(&self);
    /// What it has, or is fetching.
    fn keys(&self) -> Vec<String>;
    /// Fetches again something it has, as `reload`.
    fn reload(&self, unrefreshed: RwSignal<BTreeSet<String>>, key: String, url: String, path: String) -> Reload;
}

struct Holds<T: 'static> {
    of: Of<T>,
    store: Store<T>,
}

impl<T: DeserializeOwned + Send + Sync + 'static> Held for Holds<T> {
    fn id(&self) -> &'static str {
        self.of.id
    }

    fn kind(&self) -> Option<&'static Kind> {
        self.of.kind
    }

    fn any(&self) -> &dyn Any {
        self
    }

    fn forget_failed(&self) {
        let failed = |f: &Fetched<T>| matches!(f, Fetched::Failed);
        if self.store.with_untracked(|s| s.values().any(|entry| entry.with_untracked(failed))) {
            // Those who read them are told, so that they fetch them again, even if the page
            // is otherwise the same.
            self.store.update(|s| s.retain(|_, entry| !entry.with_untracked(failed)));
        }
    }

    fn keys(&self) -> Vec<String> {
        self.store.with_untracked(|s| s.keys().cloned().collect())
    }

    fn reload(&self, unrefreshed: RwSignal<BTreeSet<String>>, key: String, url: String, path: String) -> Reload {
        reload(&self.store, unrefreshed, key, url, path)
    }
}

/// Registers a kind, with a store for it, which it then has for as long as the site is open:
/// none is taken away. At any time before it is first read, as when the app starts, or by
/// whatever reads it. To register it again as it is, is nothing, so that each of those which
/// read it can. But not as something else, nor where the files of another kind are, as then
/// which of them a file is would be whichever was registered first.
pub fn register<T: DeserializeOwned + Send + Sync + 'static>(of: Of<T>) {
    for held in held() {
        if held.id() == of.id {
            let same = held.kind() == of.kind && held.any().is::<Holds<T>>();
            assert!(same, "{} is registered already, as something else", of.id);
            return;
        }
        if let (Some(there), Some(kind)) = (held.kind(), of.kind) {
            assert!(!kind.overlaps(there), "{} is where the files of {} are", kind.at, there.at);
        }
    }
    let holds = Holds { of, store: ArcRwSignal::new(HashMap::new()) };
    HELD.with_borrow_mut(|held| held.push(Rc::new(holds)));
}

/// Those which are registered.
fn held() -> Vec<Rc<dyn Held>> {
    HELD.with_borrow(Vec::clone)
}

/// The store of a kind, which is registered.
fn store<T: 'static>(of: Of<T>) -> Store<T> {
    // Found where they are kept, and not in a copy of them, as this is each time one is read.
    HELD.with_borrow(|held| {
        held.iter()
            .find(|held| held.id() == of.id)
            .and_then(|held| held.any().downcast_ref::<Holds<T>>().map(|holds| holds.store.clone()))
    })
    .unwrap_or_else(|| panic!("{} is not registered", of.id))
}

/// The URL of the file of something of a kind which is under the data.
fn url_of(kind: &Kind, key: &str) -> String {
    data(&route::encode(&kind.path(key), false))
}

/// What the app has of all that is fetched, beside the stores of each kind.
#[derive(Clone, Copy)]
pub struct Stores {
    /// The months there are reports of, once they are found, if they could be.
    pub known: RwSignal<Option<BTreeSet<String>>>,
    /// What could not be fetched again, or read, when it changed, by its path, so that what is
    /// still had of it, as it was before, is not taken as it is now.
    pub unrefreshed: RwSignal<BTreeSet<String>>,
}

impl Stores {
    pub fn provide() -> Stores {
        register(MONTHS);
        register(TESTS);
        register(BADGES);
        register(ROTATION);
        register(TASKS);
        register(LISTINGS);
        let stores = Stores { known: RwSignal::new(None), unrefreshed: RwSignal::new(BTreeSet::new()) };
        provide_context(stores);
        stores
    }

    /// Forgets what could not be fetched, so that it is again, as a page is gone to.
    pub fn forget_failed(&self) {
        for held in held() {
            held.forget_failed();
        }
    }
}

fn stores() -> Stores {
    expect_context::<Stores>()
}

/// A request of the bucket, which is always checked with it rather than taken from the browser's
/// cache, as what is there is replaced in place as CI runs. What has not changed comes back as
/// not modified, which is cheap.
fn request(url: &str) -> gloo_net::http::RequestBuilder {
    gloo_net::http::Request::get(url).cache(web_sys::RequestCache::NoCache)
}

async fn get<T: DeserializeOwned>(url: &str) -> Fetched<T> {
    match request(url).send().await {
        Err(_) => Fetched::Failed,
        // The bucket says that there is none either way, as it is not listed to everyone.
        Ok(response) if matches!(response.status(), 403 | 404) => Fetched::Missing,
        Ok(response) if !response.ok() => Fetched::Failed,
        Ok(response) => match response.json::<T>().await {
            Ok(found) => Fetched::Loaded(Arc::new(found)),
            Err(_) => Fetched::Unreadable,
        },
    }
}

/// Fetches something into its store, if it is not there already.
fn load<T: DeserializeOwned + Send + Sync + 'static>(store: &Store<T>, key: &str, url: String) {
    if store.with_untracked(|s| s.contains_key(key)) {
        return;
    }
    // Not said, as this can be while a page is being made from the store, and what reads it is
    // told when it is fetched, by its own signal.
    let entry = ArcRwSignal::new(Fetched::Loading);
    store.update_untracked(|s| {
        s.insert(key.to_string(), entry.clone());
    });
    // A file first listed by a live update is new data, though the page did not have it before.
    let listed = LISTED.with_borrow_mut(|listed| listed.remove(&url));
    spawn_local(async move {
        let state = get::<T>(&url).await;
        if listed && matches!(state, Fetched::Loaded(_) | Fetched::Missing) {
            flash::arrived();
        }
        entry.set(state);
    });
}

/// Notes the files a live update newly listed, so that, if the page then fetches them for the
/// first time, what they show flashes.
pub fn newly_listed(manifest: &Manifest, before: &Manifest, page: u64) {
    // Not if the page was left while the manifest was fetched, as what the next page fetches
    // is then not new data.
    if page != PAGE.get() {
        return;
    }
    let urls = manifest.listed_since(before).into_iter().map(|path| data(&route::encode(path, false))).collect();
    LISTED.set(urls);
}

/// Forgets which files a live update newly listed, as the page is left, so that what is fetched
/// for the next is not taken as new data.
pub fn forget_listed() {
    LISTED.with_borrow_mut(BTreeSet::clear);
    PAGE.set(PAGE.get().wrapping_add(1));
}

/// Which page this is, of those gone to, as a live update's manifest is fetched, to tell
/// whether it is still on it once it has been.
pub fn page() -> u64 {
    PAGE.get()
}

/// A file which changed, until it is fetched again.
#[derive(Default)]
struct Stale {
    /// Whether it is being fetched again.
    fetching: bool,
    /// Whether it changed again while it was, so that what is fetched may be of before.
    again: bool,
}

/// How fetching again something which changed went, as far as it is known yet.
enum Reload {
    /// The page does not have it, so it is fetched as it is when it is wanted.
    NotHeld,
    /// It is still being fetched the first time, so it is fetched again later.
    Later,
    /// It is being fetched again.
    Started,
}

/// Fetches again something which is in its store, as it changed, and puts it there in place of
/// what was, once it is there, so that what is shown of it is not gone meanwhile. Until it is, the
/// file it is from is kept as stale, to be tried again.
fn reload<T>(store: &Store<T>, unrefreshed: RwSignal<BTreeSet<String>>, key: String, url: String, path: String) -> Reload
where
    T: DeserializeOwned + Send + Sync + 'static,
{
    let Some(entry) = store.with_untracked(|s| s.get(&key).cloned()) else { return Reload::NotHeld };
    if entry.with_untracked(Fetched::is_loading) {
        return Reload::Later;
    }
    spawn_local(async move {
        let state = get::<T>(&url).await;
        let done = matches!(state, Fetched::Loaded(_) | Fetched::Missing);
        if done {
            flash::arrived();
            entry.set(state);
        }
        // That what is had of it is as it was, not as it is, until it is had again.
        if unrefreshed.with_untracked(|u| u.contains(&path)) == done {
            // Failing to fetch it brings no new data, so what that changes, as what is said of
            // how much is known, does not flash.
            if !done {
                flash::quiet();
            }
            unrefreshed.update(|u| {
                if done {
                    u.remove(&path);
                } else {
                    u.insert(path.clone());
                }
            });
        }
        STALE.with(|stale| {
            let mut stale = stale.borrow_mut();
            match stale.get_mut(&path) {
                Some(this) if !done || this.again => *this = Stale::default(),
                Some(_) => {
                    stale.remove(&path);
                }
                None => {}
            }
        });
    });
    Reload::Started
}

/// Notes which files under the data changed since the manifest before, so that what the page has
/// of them is fetched again, and which months there are reports of, of those which are new or
/// gone.
pub fn changed(stores: Stores, manifest: &Manifest, before: &Manifest) {
    for path in manifest.changed(before) {
        if let Some(month) = model::MONTHS.key(path) {
            // Only if which there are changes, so that what reads them is not made again for nothing.
            let there = manifest.files.contains_key(path);
            let held = |known: &Option<BTreeSet<String>>| known.as_ref().map(|known| known.contains(&month));
            let other = stores.known.with_untracked(held).is_some_and(|held| held != there);
            if other {
                stores.known.update(|known| {
                    if let Some(known) = known.as_mut() {
                        if there {
                            known.insert(month);
                        } else {
                            known.remove(&month);
                        }
                    }
                });
            }
        }
        STALE.with(|stale| {
            let mut stale = stale.borrow_mut();
            let this = stale.entry(path.to_string()).or_default();
            this.again = this.fetching;
        });
    }
}

/// Notes, of the first manifest, that all the page has may have changed, as it may have been
/// fetched before it, whether or not it is in it, so that it is fetched again, which, of what has
/// not changed, the bucket answers as not modified. And which months there are reports of, as it
/// says.
pub fn reconcile(stores: Stores, manifest: &Manifest) {
    // Which there are is as it says, rather than as they were found, which may have been before,
    // or not have been.
    let months: BTreeSet<String> = manifest
        .files
        .keys()
        .filter_map(|path| model::MONTHS.key(path))
        .collect();
    let months = Some(months);
    if stores.known.with_untracked(|known| *known != months) {
        stores.known.set(months);
    }
    changed(stores, manifest, &Manifest::default());
    // All that the page has of what is under the data, of every kind.
    let paths: Vec<String> = held()
        .iter()
        .filter_map(|held| Some((held.kind()?, held.keys())))
        .flat_map(|(kind, keys)| keys.into_iter().map(move |key| kind.path(&key)))
        .collect();
    STALE.with(|stale| {
        let mut stale = stale.borrow_mut();
        for path in paths {
            stale.entry(path).or_default();
        }
    });
}

/// Fetches again what the page has of the files which changed, and are not being already, and
/// forgets those it does not have.
pub fn refresh(stores: Stores) {
    let paths: Vec<String> =
        STALE.with(|stale| stale.borrow().iter().filter(|(_, this)| !this.fetching).map(|(p, _)| p.clone()).collect());
    // By whichever kind each is of, of those which are registered.
    let held = held();
    let kinds: Vec<&Kind> = held.iter().filter_map(|held| held.kind()).collect();
    for path in paths {
        let url = data(&route::encode(&path, false));
        let of = model::kind_of(kinds.iter().copied(), &path)
            .and_then(|(kind, key)| Some((held.iter().find(|held| held.kind() == Some(kind))?, key)));
        let reload = match of {
            Some((held, key)) => held.reload(stores.unrefreshed, key, url, path.clone()),
            None => Reload::NotHeld,
        };
        STALE.with(|stale| {
            let mut stale = stale.borrow_mut();
            match reload {
                Reload::NotHeld => {
                    stale.remove(&path);
                }
                Reload::Later => {}
                Reload::Started => {
                    stale.insert(path, Stale { fetching: true, again: false });
                }
            }
        });
    }
}

/// What there is under the data, as whatever updates it says that it is now.
pub async fn manifest() -> Fetched<Manifest> {
    get(&data(MANIFEST)).await
}

/// The report of a month, which is fetched if it has not been.
pub fn report(month: &str) -> Fetched<Report> {
    let months = store(MONTHS);
    if !has_report(month) {
        return Fetched::Missing;
    }
    load(&months, month, url_of(&model::MONTHS, month));
    read(&months, month)
}

/// The reports of some months, once all of them are fetched, and the months whose could not be
/// had.
pub struct Reports {
    pub months: Vec<(String, Option<Arc<Report>>)>,
    pub problems: Vec<String>,
}

impl Reports {
    pub fn get(&self, month: &str) -> Option<&Report> {
        self.months.iter().find(|(m, _)| m == month).and_then(|(_, r)| r.as_deref())
    }

    pub fn found(&self) -> Vec<(&str, &Report)> {
        self.months.iter().filter_map(|(m, r)| Some((m.as_str(), r.as_deref()?))).collect()
    }
}

pub fn reports(months: &[String]) -> Option<Reports> {
    let fetched: Vec<(String, Fetched<Report>)> = months.iter().map(|m| (m.clone(), report(m))).collect();
    if fetched.iter().any(|(_, f)| f.is_loading()) {
        return None;
    }
    Some(Reports {
        problems: fetched.iter().filter(|(_, f)| f.is_problem()).map(|(m, _)| m.clone()).collect(),
        months: fetched.into_iter().map(|(m, f)| (m, f.loaded().cloned())).collect(),
    })
}

/// The test results of some months, once all of them are fetched, of those there are.
pub struct Tested {
    pub months: Vec<Arc<TestMonth>>,
    /// Whether those of some months could not be had, or are not there.
    pub problems: bool,
    pub missing: bool,
}

impl Tested {
    pub fn runs(&self) -> impl Iterator<Item = &model::TestRun> {
        self.months.iter().flat_map(|m| &m.runs)
    }
}

pub fn tested(months: &[String]) -> Option<Tested> {
    let tests = store(TESTS);
    for month in months {
        load(&tests, month, url_of(&model::TESTS, month));
    }
    let mut found = Tested { months: Vec::new(), problems: false, missing: false };
    for month in months {
        match read(&tests, month) {
            Fetched::Loading => return None,
            Fetched::Loaded(tests) => found.months.push(tests),
            // Not there, as it need not be, if there is no report of its month either, as then
            // nothing of it is listed as having failed.
            Fetched::Missing => found.missing |= has_report(month),
            fetched => found.problems |= fetched.is_problem(),
        }
    }
    Some(found)
}

/// A badge of a branch, `status`, `week` or `month`.
pub fn badge(branch: &str, name: &str) -> Fetched<Badge> {
    let badges = store(BADGES);
    let key = format!("{branch}/{name}");
    load(&badges, &key, url_of(&model::BADGES, &key));
    read(&badges, &key)
}

/// The rotation of who is on-call, of which there is one.
pub fn rotation() -> Fetched<Rotation> {
    let rotations = store(ROTATION);
    load(&rotations, "", url_of(&model::ROTATION, ""));
    read(&rotations, "")
}

/// Whether what is had of something of a kind is as it was before it changed, as it could not
/// be fetched again, or read, since; which whoever reads it is told of when it changes.
pub fn unrefreshed(kind: &Kind, key: &str) -> bool {
    let path = kind.path(key);
    stores().unrefreshed.with(|u| u.contains(&path))
}

/// What whoever is on-call has to do, of which there is one.
pub fn tasks() -> Fetched<Tasks> {
    let tasks = store(TASKS);
    load(&tasks, "", url_of(&model::TASKS, ""));
    read(&tasks, "")
}

/// What the bucket has under a prefix, as its API lists it.
#[derive(serde::Deserialize, Default)]
pub struct Listing {
    #[serde(default)]
    prefixes: Vec<String>,
}

/// What a commit has in the bucket, beside the site, by the short sha it is kept under:
/// coverage, and whatever else is put there.
pub fn artifacts(short: &str) -> Vec<String> {
    let prefix = format!("{}/", route::encode(short, true));
    let Some(url) = WHERE.with(|w| w.borrow().listing(&prefix, true)) else { return Vec::new() };
    let listings = store(LISTINGS);
    load(&listings, short, url);
    read(&listings, short).loaded().map_or_else(Vec::new, |listing| {
        listing
            .prefixes
            .iter()
            .filter_map(|prefix| prefix.trim_end_matches('/').rsplit('/').next().map(String::from))
            .collect()
    })
}

thread_local! {
    /// Where the data is, once the site is configured.
    static WHERE: RefCell<Where> = RefCell::new(Where::default());
    /// The stores of the kinds which are registered.
    static HELD: RefCell<Vec<Rc<dyn Held>>> = const { RefCell::new(Vec::new()) };
    /// The files under the data which changed, and which the page may have, until they are
    /// fetched again.
    static STALE: RefCell<BTreeMap<String, Stale>> = const { RefCell::new(BTreeMap::new()) };
    /// The URLs of the files the last live update newly listed, until they are fetched, or the
    /// page is left.
    static LISTED: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
    /// How many times a page has been left.
    static PAGE: Cell<u64> = const { Cell::new(0) };
}

/// Whether there is a report of a month, which is assumed if which there are is not known.
pub fn has_report(month: &str) -> bool {
    stores().known.with(|known| known.as_ref().is_none_or(|known| known.contains(month)))
}

/// Whether there is a report of any month of a year.
pub fn has_year(year: i32) -> bool {
    let prefix = format!("{year}-");
    stores().known.with(|known| known.as_ref().is_none_or(|known| known.iter().any(|m| m.starts_with(&prefix))))
}

/// The months there are reports of, oldest first, or those of this year if which is not known.
pub fn report_months() -> Vec<String> {
    stores()
        .known
        .with(|known| known.as_ref().map(|known| known.iter().cloned().collect()))
        .unwrap_or_else(|| model::months_of(this_year(), &today()))
}

/// The URL of something under the data, by its path there.
pub fn data(path: &str) -> String {
    WHERE.with(|w| w.borrow().data(path))
}

/// Finds where the data is: as `config.json` beside the site says, if there is one, or else as
/// the site is served.
pub async fn configure() {
    let config = match request(CONFIG).send().await {
        Ok(response) if response.ok() => response.text().await.ok().and_then(|text| Config::parse(&text)),
        _ => None,
    };
    let location = window().location();
    let (host, path) = (location.host().unwrap_or_default(), location.pathname().unwrap_or_default());
    WHERE.with(|w| *w.borrow_mut() = config.unwrap_or_default().resolve(&host, &path));
}

/// Finds which months there are reports of: from the bucket's listing, where there is a bucket,
/// or else from the directory's, as a local server lists it.
pub async fn find_reports(stores: Stores) {
    let at = model::MONTHS.at;
    let url = WHERE.with(|w| w.borrow().listing(at, false)).unwrap_or_else(|| data(at));
    let found = match request(&url).send().await {
        Ok(response) if response.ok() => response.text().await.ok().map(|text| model::report_months(&text)),
        _ => None,
    };
    stores.known.set(found.filter(|found| !found.is_empty()));
}
