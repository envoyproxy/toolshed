//! Fetching what the pages are of, from where `config` says that it is: the reports of months,
//! the test results of months, the badges of branches, who is on-call, and what is kept of commits.
//!
//! What there is none of, or could not be read, is not fetched again. What could not be fetched
//! at all is, the next time a page is gone to, as that may have been the network.

use super::{this_year, today, window};
use crate::config::{Config, Where};
use crate::model::{self, Badge, Report, Rotation, TestMonth};
use crate::route;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::de::DeserializeOwned;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

/// What says where the data is, beside the site, if whoever serves it says.
const CONFIG: &str = "config.json";
/// Where the reports of months are, under the data.
const MONTHS: &str = "stats/month/";
/// Where the index of the test results of each month is.
const TEST_MONTHS: &str = "junit/months/";
/// Where the badges of branches are.
const BADGES: &str = "stats/badge/";
/// Where the rotation of who is on-call is.
const ROTATION: &str = "oncall/rotation.json";

/// Something fetched, while it is and once it has been.
#[derive(Clone)]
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

/// What has been fetched of a kind, by what it is of, which the pages share.
pub type Store<T> = RwSignal<HashMap<String, Fetched<T>>>;

/// The stores, as the app has them.
#[derive(Clone, Copy)]
pub struct Stores {
    pub months: Store<Report>,
    pub tests: Store<TestMonth>,
    pub badges: Store<Badge>,
    pub rotations: Store<Rotation>,
    pub listings: Store<Listing>,
}

impl Stores {
    pub fn provide() -> Stores {
        let stores = Stores {
            months: RwSignal::new(HashMap::new()),
            tests: RwSignal::new(HashMap::new()),
            badges: RwSignal::new(HashMap::new()),
            rotations: RwSignal::new(HashMap::new()),
            listings: RwSignal::new(HashMap::new()),
        };
        provide_context(stores);
        stores
    }

    /// Forgets what could not be fetched, so that it is again, as a page is gone to.
    pub fn forget_failed(&self) {
        fn forget<T: Send + Sync + 'static>(store: Store<T>) {
            if store.with_untracked(|s| s.values().any(|f| matches!(f, Fetched::Failed))) {
                // Those who read them are told, so that they fetch them again, even if the page
                // is otherwise the same.
                store.update(|s| s.retain(|_, f| !matches!(f, Fetched::Failed)));
            }
        }
        forget(self.months);
        forget(self.tests);
        forget(self.badges);
        forget(self.rotations);
        forget(self.listings);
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
fn load<T: DeserializeOwned + Send + Sync + 'static>(store: Store<T>, key: &str, url: String) {
    if store.with_untracked(|s| s.contains_key(key)) {
        return;
    }
    // Not yet said, as this can be while a page is being made from the store.
    store.update_untracked(|s| {
        s.insert(key.to_string(), Fetched::Loading);
    });
    let key = key.to_string();
    spawn_local(async move {
        let state = get::<T>(&url).await;
        store.update(|s| {
            s.insert(key, state);
        });
    });
}

/// The report of a month, which is fetched if it has not been.
pub fn report(month: &str) -> Fetched<Report> {
    let months = stores().months;
    if !has_report(month) {
        return Fetched::Missing;
    }
    load(months, month, data(&format!("{MONTHS}{month}.json")));
    months.with(|s| s.get(month).cloned().unwrap_or(Fetched::Loading))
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
    /// Whether those of some months could not be had.
    pub problems: bool,
}

impl Tested {
    pub fn runs(&self) -> impl Iterator<Item = &model::TestRun> {
        self.months.iter().flat_map(|m| &m.runs)
    }
}

pub fn tested(months: &[String]) -> Option<Tested> {
    let tests = stores().tests;
    for month in months {
        load(tests, month, data(&format!("{TEST_MONTHS}{month}.json")));
    }
    tests.with(|loaded| {
        let mut found = Tested { months: Vec::new(), problems: false };
        for month in months {
            match loaded.get(month) {
                None | Some(Fetched::Loading) => return None,
                Some(Fetched::Loaded(tests)) => found.months.push(tests.clone()),
                Some(fetched) => found.problems |= fetched.is_problem(),
            }
        }
        Some(found)
    })
}

/// A badge of a branch, `status`, `week` or `month`.
pub fn badge(branch: &str, name: &str) -> Fetched<Badge> {
    let badges = stores().badges;
    let key = format!("{branch}/{name}");
    load(badges, &key, data(&format!("{BADGES}{}/{name}.json", route::encode(branch, false))));
    badges.with(|s| s.get(&key).cloned().unwrap_or(Fetched::Loading))
}

/// The rotation of who is on-call, of which there is one.
pub fn rotation() -> Fetched<Rotation> {
    let rotations = stores().rotations;
    load(rotations, "", data(ROTATION));
    rotations.with(|s| s.get("").cloned().unwrap_or(Fetched::Loading))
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
    let listings = stores().listings;
    load(listings, short, url);
    listings.with(|s| {
        s.get(short).and_then(Fetched::loaded).map_or_else(Vec::new, |listing| {
            listing
                .prefixes
                .iter()
                .filter_map(|prefix| prefix.trim_end_matches('/').rsplit('/').next().map(String::from))
                .collect()
        })
    })
}

thread_local! {
    /// Where the data is, once the site is configured.
    static WHERE: RefCell<Where> = RefCell::new(Where::default());
    /// The months there are reports of, once they are found, if they could be.
    static KNOWN: RefCell<Option<BTreeSet<String>>> = const { RefCell::new(None) };
}

/// Whether there is a report of a month, which is assumed if which there are is not known.
pub fn has_report(month: &str) -> bool {
    KNOWN.with(|known| known.borrow().as_ref().is_none_or(|known| known.contains(month)))
}

/// Whether there is a report of any month of a year.
pub fn has_year(year: i32) -> bool {
    let prefix = format!("{year}-");
    KNOWN.with(|known| known.borrow().as_ref().is_none_or(|known| known.iter().any(|m| m.starts_with(&prefix))))
}

/// The months there are reports of, oldest first, or those of this year if which is not known.
pub fn report_months() -> Vec<String> {
    KNOWN
        .with(|known| known.borrow().as_ref().map(|known| known.iter().cloned().collect()))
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
pub async fn find_reports() {
    let url = WHERE.with(|w| w.borrow().listing(MONTHS, false)).unwrap_or_else(|| data(MONTHS));
    let found = match request(&url).send().await {
        Ok(response) if response.ok() => response.text().await.ok().map(|text| model::report_months(&text)),
        _ => None,
    };
    KNOWN.with(|known| *known.borrow_mut() = found.filter(|found| !found.is_empty()));
}
