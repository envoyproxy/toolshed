//! Flashing what changed when the data was updated live, as a price ticker does: a value or row
//! drawn just after new data arrived, which differs from how it was drawn before, is given the
//! `flash` class, which `style.css` animates. What changes is worked out by `model::Changes`.

use crate::model::Changes;
use leptos::prelude::*;
use std::cell::RefCell;
use std::collections::BTreeSet;

const MARK: &str = "data-flash";

thread_local! {
    /// Whether the data has been updated live since the page was loaded. Not owned by any part
    /// of the page, so it lasts as long as the page does.
    static SINCE_LOAD: ArcRwSignal<bool> = ArcRwSignal::new(false);
    static CHANGES: RefCell<Changes> = RefCell::new(Changes::default());
    /// What is to flash, as it was drawn, until the flashes are started together.
    static QUEUED: RefCell<Vec<web_sys::Element>> = const { RefCell::new(Vec::new()) };
    /// What was to flash while the page was not shown, as a flash then would not be seen, until
    /// it is shown again.
    static HELD: RefCell<Vec<web_sys::Element>> = const { RefCell::new(Vec::new()) };
}

/// Whether the data has been updated live since the page was loaded. It becomes true with the
/// first update after the page loads, so nothing flashes before then.
pub fn since_load() -> ArcRwSignal<bool> {
    SINCE_LOAD.with(Clone::clone)
}

/// Notes that the data has been updated live.
pub fn went_live() {
    let since_load = since_load();
    if !since_load.get_untracked() {
        since_load.set(true);
    }
}

/// Notes that data from a live update arrived, so what it changes as it is drawn flashes.
pub fn arrived() {
    if since_load().get_untracked() {
        CHANGES.with_borrow_mut(|changes| changes.arrived(js_sys::Date::now()));
    }
}

/// Notes that the page is about to be redrawn for another reason, such as going to another page
/// or the clock moving on, so that nothing flashes.
pub fn quiet() {
    CHANGES.with_borrow_mut(Changes::quiet);
}

/// Notes that the page in view is being left, so that what is drawn on the next is drawn for the
/// first time, and nothing drawn next flashes.
pub fn left_page() {
    CHANGES.with_borrow_mut(Changes::left_page);
}

/// The key of something drawn `at` somewhere on the page in view, rather than around it.
pub fn on_page(at: &str) -> String {
    crate::model::on_page(at, &super::window().location().hash().unwrap_or_default())
}

/// Whether the value drawn `at` somewhere changed with the data that just arrived.
pub fn value(at: &str, value: &str) -> bool {
    CHANGES.with_borrow_mut(|changes| changes.value(at, value, js_sys::Date::now()))
}

/// The rows of a list which changed with the data that just arrived, by their keys, given with
/// the fingerprints of what they show.
pub fn rows<K: Into<String>>(list: &str, rows: impl IntoIterator<Item = (K, u64)>) -> BTreeSet<String> {
    CHANGES.with_borrow_mut(|changes| changes.rows(list, rows, js_sys::Date::now()))
}

/// `rows`, for a list of which only some rows are shown, each given with whether it is.
pub fn rows_shown<K: Into<String>>(list: &str, rows: impl IntoIterator<Item = (K, u64, bool)>) -> BTreeSet<String> {
    CHANGES.with_borrow_mut(|changes| changes.rows_shown(list, rows, js_sys::Date::now()))
}

/// Flashes an element as it is drawn, if `on`, as `use:flash=on`. It is started with the others
/// drawn at the same time, once they are, by `start`, or, if the page is not shown, once it is.
pub fn flash(element: web_sys::Element, on: bool) {
    if !on {
        return;
    }
    let first = QUEUED.with_borrow_mut(|queued| {
        queued.push(element);
        queued.len() == 1
    });
    if first {
        wasm_bindgen_futures::spawn_local(async { start() });
    }
}

/// Starts the flashes of what was drawn, or, if the page is not shown, holds them until it is.
fn start() {
    let queued = QUEUED.take();
    if super::live::hidden() {
        HELD.with_borrow_mut(|held| {
            held.retain(|element| element.is_connected());
            held.extend(queued);
        });
    } else {
        play(&queued);
    }
}

/// Starts the flashes of what was drawn changed while the page was not shown, and is still on
/// it, as it is shown again. What changed, and was drawn again since, as a list is, is
/// not among them.
pub fn shown() {
    let held: Vec<web_sys::Element> = HELD.take().into_iter().filter(|element| element.is_connected()).collect();
    if !held.is_empty() {
        play(&held);
    }
}

/// Flashes elements, by an attribute that the styles animate. It is an attribute of its own,
/// and not a class, because Leptos writes an element's `class` again when it draws the element
/// again in place, which would take a class away and cut the flash short.
///
/// An element drawn again in place may still have the attribute from before, so all of them
/// have it taken away, then the layout is read, once for all of them, so that the browser
/// sees it go, then it is put back, which starts the animation.
fn play(queued: &[web_sys::Element]) {
    for element in queued {
        let _ = element.remove_attribute(MARK);
    }
    if let Some(root) = super::window().document().and_then(|document| document.document_element()) {
        let _ = root.client_width();
    }
    for element in queued {
        let _ = element.set_attribute(MARK, "");
    }
}
