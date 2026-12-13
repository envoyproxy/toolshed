//! Fetches the data the pages show, each kind from its source: monthly reports, branch badges,
//! the bucket's listing of commits, and whatever each plugin registers. Results are cached for
//! the pages to share, and fetched again when the source says they changed.
//!
//! What there is none of, or could not be read, is not fetched again. What could not be fetched
//! at all is, the next time a page is gone to, as that may have been the network.

use super::source::{Got, Source, Told};
use super::{files, flash, this_year, today};
use crate::model::{self, Badge, Kind, Report, What, YearIndex};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::de::DeserializeOwned;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

pub use super::files::data;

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
}

/// What has been fetched of a kind, by what it is of, which the pages share. Each is a signal of
/// its own, so that what reads one is told when it changes, and not when another does. The map is
/// only told of when one is forgotten. It is kept for as long as the site is open, whatever
/// registered it, and not only for as long as that is there.
pub type Store<T> = ArcRwSignal<HashMap<String, ArcRwSignal<Fetched<T>>>>;

/// Which there are of a kind, as what each is of, once that is found, if it could be.
type Known = ArcRwSignal<Option<BTreeSet<String>>>;

/// Whether something which is listed of a kind is one of it, by what it is of.
type One = fn(&str) -> bool;

/// A kind of thing which is fetched, and what it is read as, by which its store is found. It is
/// to be registered before it is first read, with `register`.
pub struct Of<T> {
    kind: Kind,
    /// Whether which there are of it is found and kept, and if so, which of what is listed of
    /// it is one, by what it is of.
    listed: Option<One>,
    read: PhantomData<fn() -> T>,
}

impl<T> Clone for Of<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Of<T> {}

impl<T> Of<T> {
    pub const fn new(kind: Kind) -> Of<T> {
        Of { kind, listed: None, read: PhantomData }
    }

    /// With which there are of it found and kept, of those which `one` says are.
    pub const fn listed(self, one: One) -> Of<T> {
        Of { kind: self.kind, listed: Some(one), read: PhantomData }
    }
}

/// The reports of months.
pub const MONTHS: Of<Report> = Of::new(model::MONTHS).listed(model::is_month);
/// The badges of branches.
pub const BADGES: Of<Badge> = Of::new(model::BADGES);
/// The indexes of years. They are not listed, which would be a request more before a page is
/// drawn: a year without one is missing as the manifest does not list it, or when it is fetched.
pub const YEARS: Of<YearIndex> = Of::new(model::YEARS);
/// What the bucket lists of commits, by the short sha each is kept under.
const ARTIFACTS: Of<Listing> = Of::new(files::ARTIFACTS);

/// The store of a kind, whatever it is read as, for what is done with all of them.
trait Held {
    fn kind(&self) -> Kind;
    fn source(&self) -> &Rc<dyn Source>;
    fn any(&self) -> &dyn Any;
    /// Forgets what could not be fetched.
    fn forget_failed(&self);
    /// What it has, or is fetching.
    fn keys(&self) -> Vec<String>;
    /// Fetches again something it has, as `reload`.
    fn reload(&self, unrefreshed: RwSignal<BTreeSet<What>>, key: String) -> Reload;
    /// Which there are of it, if that is kept, and which of what is listed of it is one.
    fn listed(&self) -> Option<(&Known, One)>;
    /// Whether which there are of it has been looked for, or is being.
    fn sought(&self) -> &Cell<bool>;
}

struct Holds<T: 'static> {
    of: Of<T>,
    source: Rc<dyn Source>,
    store: Store<T>,
    known: Known,
    sought: Cell<bool>,
}

impl<T: DeserializeOwned + Send + Sync + 'static> Held for Holds<T> {
    fn kind(&self) -> Kind {
        self.of.kind
    }

    fn source(&self) -> &Rc<dyn Source> {
        &self.source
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

    fn reload(&self, unrefreshed: RwSignal<BTreeSet<What>>, key: String) -> Reload {
        reload(&self.store, self.source.clone(), unrefreshed, self.of.kind.of(&key))
    }

    fn listed(&self) -> Option<(&Known, One)> {
        Some((&self.known, self.of.listed?))
    }

    fn sought(&self) -> &Cell<bool> {
        &self.sought
    }
}

/// Registers a kind, and where it is from, with a store for it, which it then has for as long
/// as the site is open: none is taken away. At any time before it is first read, as when the app
/// starts, or by whatever reads it: if that is after the app has started, which there are of it
/// is found then, as its source has said, if it has, or else as it lists, and its source starts
/// saying what changes, if it was not already. To register
/// it again as it is, is nothing, so that each of those which read it can. But not as something
/// else, nor as from elsewhere, nor as from where there is none of it.
pub fn register<T: DeserializeOwned + Send + Sync + 'static>(of: Of<T>, source: Rc<dyn Source>) {
    for held in held() {
        if held.kind() == of.kind {
            // Whether which there are of it is kept, not by what, as that cannot be compared.
            let listed = held.listed().is_some() == of.listed.is_some();
            let same = held.source().id() == source.id() && held.any().is::<Holds<T>>() && listed;
            assert!(same, "{} is registered already, as something else", of.kind.0);
            return;
        }
    }
    assert!(source.has(of.kind.0), "{} is not something which {} has", of.kind.0, source.id());
    let holds: Rc<dyn Held> = Rc::new(Holds {
        of,
        source,
        store: ArcRwSignal::new(HashMap::new()),
        known: ArcRwSignal::new(None),
        sought: Cell::new(false),
    });
    HELD.with_borrow_mut(|held| held.push(holds.clone()));
    if let Some(stores) = STARTED.get() {
        seek(holds);
        watch_new(stores);
    }
}

/// The text of a file, as JSON, kept as it was fetched.
pub type Raw = Box<serde_json::value::RawValue>;

/// Registers the kinds that a plugin reads, and where the files of each
/// are. The files are kept as text (`raw`), because only the plugin knows what they hold. It
/// fails if any kind is registered already as something else, and then none is registered.
pub fn register_loaded(reads: &[(Kind, model::Files)]) -> Result<(), String> {
    // Whether a kind is held already as a loaded plugin's.
    let had = |kind: Kind| held().into_iter().find(|held| held.kind() == kind).map(|held| held.any().is::<Holds<Raw>>() && held.source().id() == files::ID);
    if let Some((kind, _)) = reads.iter().find(|(kind, _)| had(*kind) == Some(false)) {
        return Err(format!("{} is something this site reads already", kind.0));
    }
    // Nothing is registered unless all of them can be.
    let source = files::keep_loaded(reads)?;
    for (kind, _) in reads {
        if had(*kind).is_none() {
            register(Of::<Raw>::new(*kind), source.clone());
        }
    }
    Ok(())
}

/// The text of something of a kind registered with `register_loaded`. It is fetched if it has
/// not been, and whoever reads it is told when it changes. It is `Missing` if the kind is not
/// registered, as when the plugin that reads it is not loaded.
pub fn raw(kind: Kind, key: &str) -> Fetched<Raw> {
    let registered = HELD.with_borrow(|held| held.iter().any(|held| held.kind() == kind && held.any().is::<Holds<Raw>>()));
    if registered { fetched(Of::<Raw>::new(kind), key) } else { Fetched::Missing }
}

/// Those which are registered.
fn held() -> Vec<Rc<dyn Held>> {
    HELD.with_borrow(Vec::clone)
}

/// What is asked of what is kept of a kind, which is registered.
fn holds<T: 'static, R>(of: Of<T>, ask: impl FnOnce(&Holds<T>) -> R) -> R {
    // Found where they are kept, and not in a copy of them, as this is each time one is read.
    HELD.with_borrow(|held| {
        held.iter().find(|held| held.kind() == of.kind).and_then(|held| held.any().downcast_ref::<Holds<T>>()).map(ask)
    })
    .unwrap_or_else(|| panic!("{} is not registered", of.kind.0))
}

/// What the app has of all that is fetched, beside the stores of each kind.
#[derive(Clone, Copy)]
pub struct Stores {
    /// What could not be fetched again, or read, when it changed, so that what is still had of
    /// it, as it was before, is not taken as it is now.
    pub unrefreshed: RwSignal<BTreeSet<What>>,
    /// When the data of each source was last updated, and how often it is, in seconds, as it
    /// says, once it has.
    pub updated: RwSignal<BTreeMap<String, (String, u64)>>,
    /// Whether there is a newer release of the site than the one which is open.
    pub newer: RwSignal<bool>,
}

impl Stores {
    pub fn provide() -> Stores {
        register(MONTHS, files::source());
        register(BADGES, files::source());
        register(YEARS, files::source());
        register(ARTIFACTS, files::bucket());
        let stores = Stores {
            unrefreshed: RwSignal::new(BTreeSet::new()),
            updated: RwSignal::new(BTreeMap::new()),
            newer: RwSignal::new(false),
        };
        provide_context(stores);
        stores
    }

    /// When the data was last updated, and how often that is, as the source of it which was
    /// last updated says, which whoever reads it is told of when it changes.
    pub fn last_updated(&self) -> Option<(String, u64)> {
        self.updated.with(|updated| updated.values().max_by(|a, b| a.0.cmp(&b.0)).cloned())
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

async fn get<T: DeserializeOwned>(source: Rc<dyn Source>, what: What) -> Fetched<T> {
    let got = source.get(&what).await;
    // What has arrived may have been made this minute, which the page may not know of yet.
    super::look(false);
    match got {
        Got::Failed => Fetched::Failed,
        Got::Missing => Fetched::Missing,
        Got::Unreadable => Fetched::Unreadable,
        Got::Text(text) => match serde_json::from_str::<T>(&text) {
            Ok(found) => Fetched::Loaded(Arc::new(found)),
            Err(_) => Fetched::Unreadable,
        },
    }
}

/// Whether any of the data of a kind (`fetched`, and fetching again what changed) started
/// being fetched less than `COUNTED_MS` ago and is not here yet, as what a plugin was told may
/// be waiting on it. Plugins themselves, the site's files and listings of what changed are not
/// counted.
pub fn fetching() -> bool {
    FETCHING.get() > 0
}

/// How long a fetch of the data of a kind counts as on its way (`fetching`), in milliseconds,
/// as long as a plugin is waited for (`files::module`). One that takes longer still runs to
/// the end, and what it fetched is used when it arrives: it only stops being counted.
const COUNTED_MS: i32 = 30_000;

/// Fetches the data of a kind, counted as on its way (`fetching`) until it arrives, or for
/// `COUNTED_MS` if it takes longer, whichever is first.
async fn counted<T: DeserializeOwned>(source: Rc<dyn Source>, what: What) -> Fetched<T> {
    // Whether it is still counted, so that it stops being counted once, at the timer or as it
    // arrives.
    let counting = Rc::new(Cell::new(true));
    let stop = move |counting: &Cell<bool>| {
        if counting.replace(false) {
            FETCHING.set(FETCHING.get().saturating_sub(1));
        }
    };
    FETCHING.set(FETCHING.get() + 1);
    let late = wasm_bindgen::closure::Closure::once({
        let counting = counting.clone();
        move || stop(&counting)
    });
    let window = web_sys::window();
    let timer = window.as_ref().and_then(|window| window.set_timeout_with_callback_and_timeout_and_arguments_0(wasm_bindgen::JsCast::unchecked_ref(late.as_ref()), COUNTED_MS).ok());
    let done = get::<T>(source, what).await;
    if let (Some(window), Some(timer)) = (window, timer) {
        window.clear_timeout_with_handle(timer);
    }
    // Dropped here, as the timer is cleared or has run it.
    drop(late);
    stop(&counting);
    done
}

/// Something of a kind, which is fetched into its store if it is not there already, and which
/// whoever reads it is told of when it changes.
pub fn fetched<T: DeserializeOwned + Send + Sync + 'static>(of: Of<T>, key: &str) -> Fetched<T> {
    let (store, source) = holds(of, |holds| (holds.store.clone(), holds.source.clone()));
    if let Some(entry) = store.with(|s| s.get(key).cloned()) {
        return entry.get();
    }
    // Not said, as this can be while a page is being made from the store, and what reads it is
    // told when it is fetched, by its own signal.
    let entry = ArcRwSignal::new(Fetched::Loading);
    store.update_untracked(|s| {
        s.insert(key.to_string(), entry.clone());
    });
    let what = of.kind.of(key);
    // Something first listed by a live update is new data, though the page did not have it
    // before.
    let listed = LISTED.with_borrow_mut(|listed| listed.get_mut(source.id()).is_some_and(|listed| listed.remove(&what)));
    spawn_local({
        let entry = entry.clone();
        async move {
            let state = counted::<T>(source, what).await;
            if listed && matches!(state, Fetched::Loaded(_) | Fetched::Missing) {
                flash::arrived();
            }
            entry.set(state);
        }
    });
    entry.get()
}

/// Forgets what a live update newly listed, as the page is left, so that what is fetched for the
/// next is not taken as new data.
pub fn forget_listed() {
    LISTED.with_borrow_mut(HashMap::clear);
    PAGE.set(PAGE.get().wrapping_add(1));
}

/// Something which changed, until it is fetched again.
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
/// what was, once it is there, so that what is shown of it is not gone meanwhile. Until it is, it
/// is kept as stale, to be tried again.
fn reload<T>(store: &Store<T>, source: Rc<dyn Source>, unrefreshed: RwSignal<BTreeSet<What>>, what: What) -> Reload
where
    T: DeserializeOwned + Send + Sync + 'static,
{
    let Some(entry) = store.with_untracked(|s| s.get(&what.key).cloned()) else { return Reload::NotHeld };
    if entry.with_untracked(Fetched::is_loading) {
        return Reload::Later;
    }
    spawn_local(async move {
        let state = counted::<T>(source, what.clone()).await;
        let done = matches!(state, Fetched::Loaded(_) | Fetched::Missing);
        if done {
            flash::arrived();
            entry.set(state);
        }
        // That what is had of it is as it was, not as it is, until it is had again.
        if unrefreshed.with_untracked(|u| u.contains(&what)) == done {
            // Failing to fetch it brings no new data, so what that changes, as what is said of
            // how much is known, does not flash.
            if !done {
                flash::quiet();
            }
            unrefreshed.update(|u| {
                if done {
                    u.remove(&what);
                } else {
                    u.insert(what.clone());
                }
            });
        }
        STALE.with(|stale| {
            let mut stale = stale.borrow_mut();
            match stale.get_mut(&what) {
                Some(this) if !done || this.again => *this = Stale::default(),
                Some(_) => {
                    stale.remove(&what);
                }
                None => {}
            }
        });
    });
    Reload::Started
}

/// Takes what a source says of what is from it, as it changes: of that only, and in place of
/// what it said before only, and not of what another said.
fn told(stores: Stores, source: &str, told: Told) {
    match told {
        Told::Looking => SINCE.with_borrow_mut(|since| {
            since.insert(source.to_string(), PAGE.get());
        }),
        // Not if the page was left while it was found, as what the next page fetches is then
        // not new data. If the page then fetches them for the first time, what they show
        // flashes.
        // All that it says, as a kind of it may be registered only once a page reads it.
        Told::Listed(whats) => {
            let same = SINCE.with_borrow(|since| since.get(source).copied()) == Some(PAGE.get());
            LISTED.with_borrow_mut(|listed| {
                if same {
                    listed.insert(source.to_string(), whats.into_iter().collect());
                } else {
                    listed.remove(source);
                }
            });
        }
        Told::Changed(changes) => {
            // Kept as it is now, for the kinds which are registered after.
            THERE.with_borrow_mut(|there| {
                if let Some(there) = there.get_mut(source) {
                    for (what, is) in &changes {
                        if *is {
                            there.insert(what.clone());
                        } else {
                            there.remove(what);
                        }
                    }
                }
            });
            changed(source, changes);
        }
        Told::All(there) => {
            THERE.with_borrow_mut(|all| {
                all.insert(source.to_string(), there.iter().cloned().collect());
            });
            reconcile(source, there);
        }
        Told::Updated { when, every } => {
            let updated = (when, every);
            if stores.updated.with_untracked(|was| was.get(source) != Some(&updated)) {
                stores.updated.update(|was| {
                    was.insert(source.to_string(), updated);
                });
            }
        }
        Told::NewerSite => stores.newer.set(true),
        Told::Looked => refresh(stores),
    }
}

/// Which there are of a kind, of what a source says there is.
fn keys_of<'a>(there: impl IntoIterator<Item = &'a What>, kind: &str, one: One) -> BTreeSet<String> {
    there.into_iter().filter(|what| what.kind == kind && one(&what.key)).map(|what| what.key.clone()).collect()
}

/// What is kept of a kind, if it is from a source: what a source says is only taken of what is
/// from it, and not of what is from another.
fn from<'a>(held: &'a [Rc<dyn Held>], source: &str, kind: &str) -> Option<&'a Rc<dyn Held>> {
    held.iter().find(|held| held.kind().0 == kind).filter(|held| held.source().id() == source)
}

/// Notes what a source says changed, so that what the page has of it is fetched again, and which
/// there are of its kind, if that is kept, of those which are new or gone.
fn changed(source: &str, changes: Vec<(What, bool)>) {
    let held = held();
    for (what, there) in changes {
        let Some(of) = from(&held, source, &what.kind) else { continue };
        if let Some((known, _)) = of.listed().filter(|(_, one)| one(&what.key)) {
            // Only if which there are changes, so that what reads them is not made again for nothing.
            let has = |known: &Option<BTreeSet<String>>| known.as_ref().map(|known| known.contains(&what.key));
            if known.with_untracked(Option::is_none) {
                // Not known until now, as when none could be listed and it had said of none:
                // as it says there are now, if it has said all that there is.
                if let Some(keys) = said(&**of) {
                    known.set(Some(keys));
                }
            } else if known.with_untracked(has).is_some_and(|has| has != there) {
                known.update(|known| {
                    if let Some(known) = known.as_mut() {
                        if there {
                            known.insert(what.key.clone());
                        } else {
                            known.remove(&what.key);
                        }
                    }
                });
            }
        }
        STALE.with(|stale| {
            let mut stale = stale.borrow_mut();
            let this = stale.entry(what).or_default();
            this.again = this.fetching;
        });
    }
}

/// Notes, as a source first says what there is, that all the page has from it may have changed,
/// as it may have been fetched before then, whether or not it is there, so that it is fetched
/// again, unless the source can tell that it is current (`refresh`). And which there are of
/// each kind of which that is kept, as it says.
fn reconcile(source: &str, there: Vec<What>) {
    let from: Vec<Rc<dyn Held>> = held().into_iter().filter(|held| held.source().id() == source).collect();
    for held in &from {
        let Some((known, one)) = held.listed() else { continue };
        // Which there are is as it says, rather than as they were found, which may have been
        // before, or not have been.
        // None of it, as it says, is not that there is none, as it may not say of this kind:
        // which there are is then as they were found.
        let keys = Some(keys_of(&there, held.kind().0, one)).filter(|keys| !keys.is_empty());
        if keys.is_none() {
            continue;
        }
        if known.with_untracked(|known| *known != keys) {
            known.set(keys);
        }
    }
    changed(source, there.into_iter().map(|what| (what, true)).collect());
    STALE.with(|stale| {
        let mut stale = stale.borrow_mut();
        for held in &from {
            for key in held.keys() {
                stale.entry(held.kind().of(&key)).or_default();
            }
        }
    });
}

/// Fetches again what the page has of what changed, and is not being already, and forgets what
/// it does not have.
fn refresh(stores: Stores) {
    let whats: Vec<What> =
        STALE.with(|stale| stale.borrow().iter().filter(|(_, this)| !this.fetching).map(|(w, _)| w.clone()).collect());
    let held = held();
    for what in whats {
        let of = held.iter().find(|held| held.kind().0 == what.kind);
        // What the page has may already be what the source has now. That is so for most of
        // it when the source first says what there is. It is not fetched again then.
        if of.is_some_and(|held| held.source().current(&what)) {
            STALE.with_borrow_mut(|stale| stale.remove(&what));
            continue;
        }
        let reload = match of {
            Some(held) => held.reload(stores.unrefreshed, what.key.clone()),
            None => Reload::NotHeld,
        };
        STALE.with(|stale| {
            let mut stale = stale.borrow_mut();
            match reload {
                Reload::NotHeld => {
                    stale.remove(&what);
                }
                Reload::Later => {}
                Reload::Started => {
                    stale.insert(what, Stale { fetching: true, again: false });
                }
            }
        });
    }
}

/// Finds which there are of each kind of which that is kept, from its source: of the reports,
/// which months. Of those which are registered meanwhile too.
pub async fn find_listed() {
    while let Some(held) = held().into_iter().find(|held| !held.sought().get()) {
        find(held).await;
    }
}

/// Finds which there are of a kind, if that is kept of it, as its source lists, once.
async fn find(held: Rc<dyn Held>) {
    if held.sought().replace(true) {
        return;
    }
    let Some((known, one)) = held.listed() else { return };
    let found = held.source().list(held.kind().0).await;
    let found = found.map(|found| found.into_iter().filter(|key| one(key)).collect::<BTreeSet<String>>());
    // What its source said there is meanwhile is which there are, and not what it listed, which
    // may be of before, or not have been had.
    let found = said(&*held).or(found.filter(|found| !found.is_empty()));
    if known.with_untracked(|known| *known != found) {
        known.set(found);
    }
}

/// Which there are of a kind of which that is kept, as its source says there are now, if it
/// has said all that there is, and that there are any of this.
fn said(held: &dyn Held) -> Option<BTreeSet<String>> {
    let (_, one) = held.listed()?;
    let keys = THERE.with_borrow(|there| Some(keys_of(there.get(held.source().id())?, held.kind().0, one)))?;
    Some(keys).filter(|keys| !keys.is_empty())
}

/// Finds which there are of a kind, once the app has started: as its source has said already,
/// if it has, as it does not say all that there is again, or else as it lists.
fn seek(held: Rc<dyn Held>) {
    match (said(&*held), held.listed()) {
        (Some(keys), Some((known, _))) => {
            held.sought().set(true);
            known.set(Some(keys));
        }
        _ => spawn_local(find(held)),
    }
}

/// Starts keeping up with what changes, of each source which says, and of those of the kinds
/// which are registered after.
pub fn watch(stores: Stores) {
    STARTED.set(Some(stores));
    // Any which was registered since which there are of each was found.
    for held in held().into_iter().filter(|held| !held.sought().get()) {
        seek(held);
    }
    watch_new(stores);
}

/// Has each source which is not yet saying what changes start to, to `told`, as itself.
fn watch_new(stores: Stores) {
    for held in held() {
        let id = held.source().id();
        if WATCHED.with_borrow_mut(|watched| !watched.contains(&id) && { watched.push(id); true }) {
            held.source().watch(Rc::new(move |said| told(stores, id, said)));
        }
    }
}

/// The report of a month, which is fetched if it has not been.
pub fn report(month: &str) -> Fetched<Report> {
    if !has_report(month) {
        return Fetched::Missing;
    }
    fetched(MONTHS, month)
}

/// The report of a month if it is fetched already. Unlike `report`, this never starts a fetch.
pub fn report_had(month: &str) -> Option<Arc<Report>> {
    had(MONTHS, month)
}

/// What is had of something of a kind, if it is fetched already. This never starts a fetch.
pub fn had<T: DeserializeOwned + Send + Sync + 'static>(of: Of<T>, key: &str) -> Option<Arc<T>> {
    let store = holds(of, |holds| holds.store.clone());
    store.with(|s| s.get(key).cloned()).and_then(|entry| entry.get().loaded().cloned())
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

/// The index of a year, which is fetched if it has not been. It is missing, without asking for
/// it, if there is a manifest and it does not list it, so that a page of a year on a site with no
/// index fetches the months' reports at once.
pub fn year_index(year: i32) -> Fetched<YearIndex> {
    let key = year.to_string();
    if super::live::last_tracked(|manifest| !manifest.files.contains_key(&model::YEARS_AT.path(&key))) == Some(true) {
        return Fetched::Missing;
    }
    fetched(YEARS, &key)
}

/// The index of a year, if it is fetched already and can be read as one. This fetches it if it
/// has not been, and waits for nothing.
pub fn year_index_had(year: i32) -> Option<Arc<YearIndex>> {
    year_index(year).loaded().filter(|index| index.is_of(year)).cloned()
}

/// A month as the index of its year has it, if the index is up to date for it: the manifest
/// lists the same hash for the month's report as the index has, or there is no manifest yet.
/// Whatever reads this is worked out again when the manifest arrives or changes, so that a month
/// the index is out of date for is then read in full.
pub fn indexed(index: &YearIndex, month: &str) -> Option<Arc<Report>> {
    let listed = super::live::last_tracked(|manifest| manifest.files.get(&model::MONTHS_AT.path(month)).cloned()).flatten();
    index.month(month, listed.as_deref()).cloned()
}

/// A month as the index of its year has it, up to date or not, only while the index changed and
/// is being fetched again: what changed in the month is then on its way in the index, so that a
/// page left open does not fetch the month's whole report on each update. Not once fetching it
/// again failed, as what it has may then stay out of date.
pub fn indexed_reloading(index: &YearIndex, month: &str) -> Option<Arc<Report>> {
    let what = model::YEARS.of(&index.year.to_string());
    let failed = use_context::<Stores>().is_some_and(|stores| stores.unrefreshed.with(|unrefreshed| unrefreshed.contains(&what)));
    let fetching = STALE.with_borrow(|stale| stale.get(&what).is_some_and(|this| this.fetching));
    (fetching && !failed).then(|| index.month(month, None).cloned()).flatten()
}

/// The reports of the months of a year, once they are had. Each is from the year's index if it
/// is up to date for it, so that a page of a year fetches one small file, or else its full report
/// if that is had already, or else from the index while that is being fetched again. Any other
/// month's report is fetched, and without an index, all of them are, one by one.
pub fn year_reports(year: i32, months: &[String]) -> Option<Reports> {
    let index = match year_index(year) {
        Fetched::Loading => return None,
        Fetched::Loaded(index) if index.is_of(year) => index,
        _ => return reports(months),
    };
    let mut had = Vec::new();
    let mut fetching = Vec::new();
    for month in months {
        // A month there is no report of is missing, as `reports` has it, whatever is still had.
        let report = has_report(month)
            .then(|| indexed(&index, month).or_else(|| report_had(month)).or_else(|| indexed_reloading(&index, month)))
            .flatten();
        match report {
            Some(report) => had.push((month.clone(), Some(report))),
            None => fetching.push(month.clone()),
        }
    }
    let fetched = reports(&fetching)?;
    let mut all = Reports { months: had, problems: fetched.problems };
    all.months.extend(fetched.months);
    all.months.sort_by_key(|(month, _)| months.iter().position(|m| m == month));
    Some(all)
}

/// A badge of a branch, `status`, `week` or `month`.
pub fn badge(branch: &str, name: &str) -> Fetched<Badge> {
    fetched(BADGES, &format!("{branch}/{name}"))
}

/// Whether what is had of something of a kind is as it was before it changed, as it could not
/// be fetched again, or read, since; which whoever reads it is told of when it changes.
pub fn unrefreshed(kind: Kind, key: &str) -> bool {
    let what = kind.of(key);
    stores().unrefreshed.with(|u| u.contains(&what))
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
    // Not asked for where there is no bucket to list, as of every commit there is.
    if !files::has_bucket() {
        return Vec::new();
    }
    fetched(ARTIFACTS, short).loaded().map_or_else(Vec::new, |listing| {
        listing
            .prefixes
            .iter()
            .filter_map(|prefix| prefix.trim_end_matches('/').rsplit('/').next().map(String::from))
            .collect()
    })
}

thread_local! {
    /// The stores of the kinds which are registered.
    static HELD: RefCell<Vec<Rc<dyn Held>>> = const { RefCell::new(Vec::new()) };
    /// What changed, and which the page may have, until it is fetched again.
    static STALE: RefCell<BTreeMap<What, Stale>> = const { RefCell::new(BTreeMap::new()) };
    /// What each source last said is newly listed, until it is fetched, or the page is left.
    static LISTED: RefCell<HashMap<String, BTreeSet<What>>> = RefCell::new(HashMap::new());
    /// How many times a page has been left.
    static PAGE: Cell<u64> = const { Cell::new(0) };
    /// How many fetches are on their way.
    static FETCHING: Cell<u32> = const { Cell::new(0) };
    /// How many times a page had been left, as each source last started finding what changed.
    static SINCE: RefCell<HashMap<String, u64>> = RefCell::new(HashMap::new());
    /// What each source says there is, as it is now, once it has said all that there is.
    static THERE: RefCell<HashMap<String, BTreeSet<What>>> = RefCell::new(HashMap::new());
    /// What the app has, once it has started keeping up with what changes.
    static STARTED: Cell<Option<Stores>> = const { Cell::new(None) };
    /// The sources which are saying what changes.
    static WATCHED: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

/// Which months there are reports of, if that is known, which whoever reads it is told of when
/// it changes.
fn months<R>(read: impl FnOnce(Option<&BTreeSet<String>>) -> R) -> R {
    let known = holds(MONTHS, |holds| holds.known.clone());
    known.with(|known| read(known.as_ref()))
}

/// Whether there is a report of a month, which is assumed if which there are is not known.
pub fn has_report(month: &str) -> bool {
    months(|known| known.is_none_or(|known| known.contains(month)))
}

/// Whether there is a report of any month of a year.
pub fn has_year(year: i32) -> bool {
    let prefix = format!("{year}-");
    months(|known| known.is_none_or(|known| known.iter().any(|m| m.starts_with(&prefix))))
}

/// The months there are reports of, oldest first, if which is known.
pub fn known_months() -> Option<Vec<String>> {
    months(|known| known.map(|known| known.iter().cloned().collect()))
}

/// The months there are reports of, oldest first, or those of this year if which is not known.
pub fn report_months() -> Vec<String> {
    months(|known| known.map(|known| known.iter().cloned().collect())).unwrap_or_else(|| model::months_of(this_year(), &today()))
}
