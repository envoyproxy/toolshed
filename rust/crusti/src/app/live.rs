//! Keeping up with the data as it is updated, without the page being loaded again: the manifest
//! is looked at as soon as the page is, then when the next update is due, and, while it is not
//! there, sooner, then less so. What changed, of what the page has, is fetched again, and shown
//! in place of what was, and what could not be is tried again each time it is looked at. A newer
//! release of the site can only be had by loading the page again, so it is said that there is one.
//!
//! A page which is not shown does not look, but does as soon as it is shown again.

use super::fetch::{self, Fetched, Stores};
use super::flash;
use super::window;
use crate::model::Manifest;
use leptos::prelude::*;
use leptos::task::spawn_local;
use std::cell::{Cell, RefCell};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

/// A timeout, and what it calls.
type Timer = (i32, Closure<dyn FnMut()>);

thread_local! {
    /// The manifest as it was last looked at.
    static LAST: RefCell<Option<Manifest>> = const { RefCell::new(None) };
    /// How many times, since an update was due, it was looked for and was not there.
    static MISSED: Cell<u32> = const { Cell::new(0) };
    /// The timeout until it is next looked for, and what it calls, which is kept until it is
    /// replaced, or cancelled, as it is freed then.
    static TIMER: RefCell<Option<Timer>> = const { RefCell::new(None) };
    /// Whether it is looked for, which it is not if there is none.
    static KEEPING_UP: Cell<bool> = const { Cell::new(true) };
    /// Whether it is being looked at.
    static LOOKING: Cell<bool> = const { Cell::new(false) };
}

/// Starts keeping up, once which months there are reports of is found, so that it is kept up with
/// from then, and says whether there is a newer release of the site.
pub fn keep_up(stores: Stores, newer: RwSignal<bool>, seen: RwSignal<Option<Manifest>>) {
    let on_shown = Closure::<dyn Fn()>::new(move || {
        if !hidden() && KEEPING_UP.get() && !LOOKING.get() {
            cancel();
            spawn_local(look(stores, newer, seen));
        }
    });
    if let Some(document) = window().document() {
        let _ = document.add_event_listener_with_callback("visibilitychange", on_shown.as_ref().unchecked_ref());
    }
    on_shown.forget();
    spawn_local(look(stores, newer, seen));
}

fn hidden() -> bool {
    window().document().is_some_and(|document| document.hidden())
}

fn updated(manifest: &Manifest) -> Option<f64> {
    Some(js_sys::Date::parse(&manifest.updated)).filter(|ms| ms.is_finite())
}

/// That it is being looked at, until it is not, however that ends.
struct Looking;

impl Looking {
    fn start() -> Option<Looking> {
        (!LOOKING.replace(true)).then(|| Looking)
    }
}

impl Drop for Looking {
    fn drop(&mut self) {
        LOOKING.set(false);
    }
}

async fn look(stores: Stores, newer: RwSignal<bool>, seen: RwSignal<Option<Manifest>>) {
    // Not shown, it is looked at once it is.
    if hidden() {
        return;
    }
    let Some(_looking) = Looking::start() else { return };
    let page = fetch::page();
    let manifest = fetch::manifest().await;
    let now = js_sys::Date::now();
    let last = LAST.with(|last| last.borrow().clone());
    let manifest = match (manifest, last) {
        (Fetched::Loaded(manifest), _) => (*manifest).clone(),
        // There is none, so there is nothing to keep up with.
        (Fetched::Missing, None) => {
            KEEPING_UP.set(false);
            return;
        }
        // It could not be had, so it is looked for again, as if it were not there yet.
        (_, last) => {
            let last = last.unwrap_or_default();
            fetch::refresh(stores);
            return wait_again(stores, newer, seen, &last, now);
        }
    };
    match LAST.replace(Some(manifest.clone())) {
        Some(before) if before != manifest => {
            flash::went_live();
            fetch::newly_listed(&manifest, &before, page);
            fetch::changed(stores, &manifest, &before);
            if !before.site.is_empty() && before.site != manifest.site {
                newer.set(true);
            }
            MISSED.set(0);
        }
        Some(_) => {}
        // What the page fetched before this may be of before it.
        None => fetch::reconcile(stores, &manifest),
    }
    fetch::refresh(stores);
    if seen.get_untracked().as_ref() != Some(&manifest) {
        seen.set(Some(manifest.clone()));
    }
    wait_again(stores, newer, seen, &manifest, now);
}

/// Looks again when the next update is due, or, if it was, and it has not been looked for since,
/// soonest, then less so each time it is not there.
fn wait_again(stores: Stores, newer: RwSignal<bool>, seen: RwSignal<Option<Manifest>>, manifest: &Manifest, now: f64) {
    let updated = updated(manifest);
    wait(stores, newer, seen, manifest.next_look(updated, now, MISSED.get()));
    if manifest.due(updated).is_some_and(|due| now >= due) {
        MISSED.set(MISSED.get() + 1);
    }
}

fn cancel() {
    if let Some((timer, _then)) = TIMER.take() {
        window().clear_timeout_with_handle(timer);
    }
}

/// Looks again after a while, in milliseconds, and not before then, unless the page is shown
/// again meanwhile.
fn wait(stores: Stores, newer: RwSignal<bool>, seen: RwSignal<Option<Manifest>>, ms: f64) {
    cancel();
    // What it calls is not freed by itself, as it is running then, but when it is replaced, by the
    // look it starts, which is after.
    let then = Closure::<dyn FnMut()>::new(move || spawn_local(look(stores, newer, seen)));
    let ms = ms.clamp(1000.0, i32::MAX as f64) as i32;
    let timer = window().set_timeout_with_callback_and_timeout_and_arguments_0(then.as_ref().unchecked_ref(), ms);
    if let Ok(timer) = timer {
        TIMER.set(Some((timer, then)));
    }
}

/// That there is a newer release of the site, if there is, to load the page again for.
pub fn newer(newer: RwSignal<bool>) -> impl IntoView {
    let shown = move || {
        newer.get().then(|| {
            view! {
                <a class="badge rate-none" href="" title="There is a newer release of this site"
                    on:click=|event| {
                        event.prevent_default();
                        let _ = window().location().reload();
                    }>
                    "newer site: reload"
                </a>
            }
        })
    };
    view! { <div class="badges">{shown}</div> }
}

/// When the data was last updated, and how often it is, as the manifest says, once it is had.
pub fn updated_line(seen: RwSignal<Option<Manifest>>) -> impl IntoView {
    move || {
        seen.get().filter(|manifest| !manifest.updated.is_empty()).map(|manifest| {
            let cadence = manifest.cadence().map(|cadence| format!(" · updates about {cadence}")).unwrap_or_default();
            view! { <p class="updated">{format!("Data updated {} UTC{cadence}", crate::model::when(&manifest.updated))}</p> }
        })
    }
}
