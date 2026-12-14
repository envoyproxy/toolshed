//! What the reader does with one press of the mouse, as two things: a press takes the focus
//! from a field, which changes what was typed in it, and then clicks what it is on.
//!
//! What a field's change does waits until the press is over (`settled`), as it may draw again
//! what is being pressed, which would then not be clicked. The click is told after it. A link
//! that was made before the change goes where it would if it were made after it
//! (`rules::carried`), so that both are done. The link itself is left as it is.

use super::{sifted, ui, window};
use crate::rules;
use leptos::prelude::{queue_microtask, set_timeout, window_event_listener};
use std::cell::{Cell, RefCell};
use std::time::Duration;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

thread_local! {
    /// Whether the mouse is pressed, so far as is known.
    static PRESSED: Cell<bool> = const { Cell::new(false) };
    static WAITING: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
    /// Where the page was before and after what waited for the click being told, if any did.
    static CHANGED: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
}

/// Does what a field's change does: once what told it is done, when a field that was taken off
/// is off, or, if the mouse is pressed, once it is let go.
pub fn settled(does: impl FnOnce() + 'static) {
    WAITING.with_borrow_mut(|waiting| waiting.push(Box::new(does)));
    if !PRESSED.get() {
        queue_microtask(finish);
    }
}

/// Whether a field's change waited for the click being told, and was done before it.
pub fn changed() -> bool {
    CHANGED.with_borrow(Option::is_some)
}

/// The link that a click is on, and where it goes: as it says, or, for one on the page itself to
/// the same path, as it would if made after the change that waited for the click.
pub fn link(event: &web_sys::Event) -> Option<(web_sys::Element, String)> {
    let link = event.target()?.dyn_into::<web_sys::Element>().ok()?.closest("a[href]").ok()??;
    let href = link.get_attribute("href")?;
    let around = link.closest("header").ok().flatten().is_some();
    let carried = CHANGED.with_borrow(|changed| changed.as_ref().filter(|_| !around).map(|(was, now)| rules::carried(&href, was, now)));
    Some((link, carried.unwrap_or(href)))
}

/// Does what waited, in order.
fn finish() {
    for does in WAITING.take() {
        does();
    }
}

/// Notes that the press is over, or may be. If it was a click, that is told before anything else
/// is, and does what waited first (`clicked`).
fn over() {
    if PRESSED.replace(false) {
        set_timeout(finish, Duration::ZERO);
    }
}

/// Does what waited, as a click is told and before what it is on is told of it.
fn clicked() {
    PRESSED.set(false);
    CHANGED.set(None);
    if WAITING.with_borrow(Vec::is_empty) {
        return;
    }
    let was = sifted::with_typed(ui::location_hash());
    finish();
    CHANGED.set(Some((was, sifted::with_typed(ui::location_hash()))));
}

/// Follows a link whose place the change changed, if nothing it is in has.
fn follow(event: &web_sys::MouseEvent) {
    if !changed() {
        return;
    }
    if let Some((link, href)) = link(event)
        && link.get_attribute("href").is_some_and(|says| says != href)
        && rules::taken_over(ui::plain(event), event.default_prevented(), &href, link.get_attribute("target").as_deref())
    {
        event.prevent_default();
        ui::go_to(&href, ui::in_open_dialog(&link));
    }
}

/// Listens for the mouse, once, as the site starts. Not every press is told it was let go, as
/// one on a scroll bar or that opens a menu, so whatever says that it was is listened for.
pub fn listen() {
    let told = |name: &str, does: fn(web_sys::MouseEvent)| {
        let does = Closure::<dyn Fn(web_sys::MouseEvent)>::new(does);
        // Told before anything on the page is.
        let _ = window().add_event_listener_with_callback_and_bool(name, does.as_ref().unchecked_ref(), true);
        does.forget();
    };
    told("mousedown", |event| {
        finish();
        // A list opens as it is pressed, and is not told it was let go.
        let list = event.target().is_some_and(|target| target.has_type::<web_sys::HtmlSelectElement>() || target.has_type::<web_sys::HtmlOptionElement>());
        PRESSED.set(rules::presses(event.button(), list));
    });
    told("mousemove", |event| {
        // Neither the first button nor the middle one is down.
        if event.buttons() & 0b101 == 0 {
            over();
        }
    });
    told("click", |_| clicked());
    // A press that becomes a drag, or opens a menu, is not told it was let go.
    for name in ["mouseup", "auxclick", "contextmenu", "dragstart", "pointercancel", "keydown", "visibilitychange"] {
        told(name, |_| over());
    }
    let _ = window_event_listener(leptos::ev::blur, |_| over());
    let _ = window_event_listener(leptos::ev::click, |event| follow(&event));
}
