//! Keeping up with the data which is kept as files, as it is updated, without the page being
//! loaded again, which is how the source of them says what changed: the manifest
//! is looked at as soon as the page is, then every `LOOK_MS`, as the data may be updated whenever.
//! What changed, of what the page has, is fetched again, and shown in place of what was, and what
//! could not be is tried again each time it is looked at. A newer release of the site can only be
//! had by loading the page again, so it is said that there is one.
//!
//! A page not shown looks too, as its icon may still be seen, though browsers may let it look
//! less often then. It looks at once when it is shown again, and what was drawn changed while
//! it was not, and has not been drawn again since, flashes then.

use super::fetch::Stores;
use super::source::{Got, Tell, Told};
use super::window;
use super::{files, flash};
use crate::model::Manifest;
use leptos::prelude::*;
use leptos::task::spawn_local;
use std::cell::{Cell, RefCell};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

/// A timeout, and what it calls.
type Timer = (i32, Closure<dyn FnMut()>);

/// How long it is until it is looked at again, in milliseconds: often, as the data may be updated
/// whenever, not only when it is due. Each time, the manifest is fetched, as a small file which
/// is checked with where it is kept, and what it says changed, and what failed before.
const LOOK_MS: i32 = 30_000;

thread_local! {
    /// The manifest as it was last looked at.
    static LAST: RefCell<Option<Manifest>> = const { RefCell::new(None) };
    /// The timeout until it is next looked for, and what it calls, which is kept until it is
    /// replaced, or cancelled, as it is freed then.
    static TIMER: RefCell<Option<Timer>> = const { RefCell::new(None) };
    /// Whether it is looked for, which it is not if there is none.
    static KEEPING_UP: Cell<bool> = const { Cell::new(true) };
    /// Whether it is being looked at.
    static LOOKING: Cell<bool> = const { Cell::new(false) };
    /// Told when the manifest is first read and each time it changes, for those that read it
    /// with `last_tracked`.
    static SEEN: ArcTrigger = ArcTrigger::new();
}

/// Starts keeping up, once which months there are reports of is found, so that it is kept up with
/// from then.
pub fn keep_up(tell: Tell) {
    let shown = tell.clone();
    let on_shown = Closure::<dyn Fn()>::new(move || {
        if !hidden() {
            flash::shown();
        }
        if !hidden() && KEEPING_UP.get() && !LOOKING.get() {
            cancel();
            spawn_local(look(shown.clone()));
        }
    });
    if let Some(document) = window().document() {
        let _ = document.add_event_listener_with_callback("visibilitychange", on_shown.as_ref().unchecked_ref());
    }
    on_shown.forget();
    spawn_local(look(tell));
}

/// Whether the page is not shown, as the browser says.
pub(super) fn hidden() -> bool {
    window().document().is_some_and(|document| document.hidden())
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

/// Reads the manifest as it was last looked at, if it has been.
pub(super) fn last<T>(read: impl FnOnce(&Manifest) -> T) -> Option<T> {
    LAST.with_borrow(|last| last.as_ref().map(read))
}

/// Reads the manifest as `last` does, and has whatever reads it worked out again when the
/// manifest is first read or changes.
pub(super) fn last_tracked<T>(read: impl FnOnce(&Manifest) -> T) -> Option<T> {
    SEEN.with(|seen| seen.track());
    last(read)
}

async fn look(tell: Tell) {
    let Some(_looking) = Looking::start() else { return };
    tell(Told::Looking);
    let manifest = files::manifest().await;
    let last = LAST.with(|last| last.borrow().is_some());
    let manifest = match (manifest, last) {
        (Got::Text(text), _) => Manifest::parse(&text),
        // There is none, so there is nothing to keep up with.
        (Got::Missing, false) => {
            KEEPING_UP.set(false);
            return;
        }
        _ => None,
    };
    // It could not be had, or read, so it is looked for again.
    let Some(manifest) = manifest else {
        tell(Told::Looked);
        return wait(tell);
    };
    let before = LAST.replace(Some(manifest.clone()));
    if before.as_ref() != Some(&manifest) {
        SEEN.with(|seen| seen.notify());
    }
    match before {
        Some(before) if before != manifest => {
            flash::went_live();
            tell(Told::Listed(files::whats(manifest.listed_since(&before))));
            tell(Told::Changed(files::changes(&manifest, &before)));
            if !before.site.is_empty() && before.site != manifest.site {
                tell(Told::NewerSite);
            }
        }
        Some(_) => {}
        // What the page fetched before this may be of before it.
        None => tell(Told::All(files::whats(manifest.files.keys().map(String::as_str)))),
    }
    tell(Told::Looked);
    tell(Told::Updated { when: manifest.updated.clone(), every: manifest.every });
    wait(tell);
}

fn cancel() {
    if let Some((timer, _then)) = TIMER.take() {
        window().clear_timeout_with_handle(timer);
    }
}

/// Looks again after a while, `LOOK_MS`, and not before then, unless the page is shown again
/// meanwhile.
fn wait(tell: Tell) {
    cancel();
    // What it calls is not freed by itself, as it is running then, but when it is replaced, by the
    // look it starts, which is after.
    let then = Closure::<dyn FnMut()>::new(move || spawn_local(look(tell.clone())));
    let timer = window().set_timeout_with_callback_and_timeout_and_arguments_0(then.as_ref().unchecked_ref(), LOOK_MS);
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

/// When the data was last updated, and how often it is, as the source of it which was last
/// updated says, once one has.
pub fn updated_line(stores: Stores) -> impl IntoView {
    move || {
        stores.last_updated().filter(|(when, _)| !when.is_empty()).map(|(when, every)| {
            let cadence = crate::model::cadence(every).map(|cadence| format!(" · updates about {cadence}")).unwrap_or_default();
            view! { <p class="updated">{format!("Data updated {} UTC{cadence}", crate::model::when(&when))}</p> }
        })
    }
}
