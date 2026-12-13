//! A button that saves a file a plugin builds (`Node::Download`).
//!
//! Pressing it asks the plugin for the file (`plugin::save`). Until the plugin has answered,
//! the button says the file is being prepared, and pressing it again does nothing. It keeps
//! the focus meanwhile. The file is then saved from memory, by a link that is not on the page,
//! so nothing navigates. Beside the button, a status says that the file is being prepared,
//! for a screen reader, and why there is no file if there is none, until it is pressed again.
//! Leaving the page drops a file that is being prepared, and nothing is saved
//! (`saving::Downloads`).

use super::plugin;
use crate::file::Ready;
use crate::saving::{self, Doing, Downloads};
use crate::view::Action;
use leptos::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// How long a saved file is kept in memory, for the browser to take it, in milliseconds. A
/// browser that asks the reader where to save it reads it only once they have said.
const KEPT: u64 = 60_000;

/// What a download with no text says, and is called.
const NO_TEXT: &str = "Download";

/// What the reader is told when the browser would not save a file.
const UNSAVED: &str = "The browser would not save the file.";

thread_local! {
    /// The downloads on the page.
    static DOWNLOADS: RefCell<Downloads> = RefCell::new(Downloads::default());
    /// Counts the changes to `DOWNLOADS`, for whatever shows them to be drawn again.
    static CHANGED: ArcRwSignal<u64> = ArcRwSignal::new(0);
    /// Counts the buttons drawn, to give the status of each an id of its own.
    static DRAWN: Cell<u64> = const { Cell::new(0) };
}

fn changed() {
    CHANGED.with(|changed| changed.update(|changed| *changed += 1));
}

/// What the download of a key is doing. Whatever reads this is drawn again when it changes.
fn doing(key: &str) -> Doing {
    CHANGED.with(|changed| changed.track());
    DOWNLOADS.with_borrow(|downloads| downloads.doing(key))
}

/// Forgets every download. A file that is being prepared is dropped, and nothing is saved.
/// Called when the page is left.
pub fn left_page() {
    if DOWNLOADS.with_borrow_mut(Downloads::leave) {
        changed();
    }
}

/// Saves a file, from memory, without leaving the page.
fn save(ready: Ready) -> Result<(), String> {
    use wasm_bindgen::JsCast;
    let unsaved = |_| UNSAVED.to_string();
    let Ready { name, mime, bytes } = ready;
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes.as_slice()));
    // Only one copy of the file is held at a time, after this.
    drop(bytes);
    let typed = web_sys::BlobPropertyBag::new();
    typed.set_type(&mime);
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &typed).map_err(unsaved)?;
    drop(parts);
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(unsaved)?;
    // A link that is not on the page, which only saves what it links to.
    let link = document().create_element("a").ok().and_then(|link| link.dyn_into::<web_sys::HtmlAnchorElement>().ok());
    let Some(link) = link else {
        let _ = web_sys::Url::revoke_object_url(&url);
        return Err(UNSAVED.into());
    };
    link.set_href(&url);
    link.set_download(&name);
    link.set_rel("noopener");
    link.click();
    set_timeout(move || drop(web_sys::Url::revoke_object_url(&url)), std::time::Duration::from_millis(KEPT));
    Ok(())
}

/// A button that saves the file a plugin builds for an action, and its status beside it. It is
/// disabled if the plugin is not there or does not take the action. One with no text says
/// `NO_TEXT`, so that it has a name.
pub fn button(text: String, title: Option<String>, act: Action) -> AnyView {
    let text = if text.trim().is_empty() { NO_TEXT.to_string() } else { text };
    let key = saving::key(&act.name, &act.args);
    let (name, args) = (act.name, act.args);
    let id = format!("download-{}", DRAWN.replace(DRAWN.get() + 1));
    let usable = {
        let name = name.clone();
        move || !name.is_empty() && plugin::takes(&name)
    };
    let preparing = {
        let key = key.clone();
        move || doing(&key) == Doing::Preparing
    };
    let press = {
        let usable = usable.clone();
        let key = key.clone();
        move |_| {
            // The reader did this, so nothing that is read here is drawn.
            let Some(ticket) = untrack(|| usable().then(|| DOWNLOADS.with_borrow_mut(|downloads| downloads.press(&key))).flatten()) else { return };
            changed();
            let (key, name, args) = (key.clone(), name.clone(), args.clone());
            wasm_bindgen_futures::spawn_local(async move {
                let wanted: plugin::Wanted = {
                    let key = key.clone();
                    Rc::new(move || DOWNLOADS.with_borrow(|downloads| downloads.wanted(&key, ticket)))
                };
                let ready = plugin::save(&name, &args, wanted.clone()).await;
                // The page was left: it is dropped, and nothing is said.
                if !wanted() {
                    return;
                }
                let saved = ready.and_then(save);
                if DOWNLOADS.with_borrow_mut(|downloads| downloads.done(&key, ticket, saved)) {
                    changed();
                }
            });
        }
    };
    let (busy, said) = (preparing.clone(), preparing.clone());
    let status = move || match doing(&key) {
        Doing::Nothing => ().into_any(),
        Doing::Preparing => view! { <span class="visually-hidden">"Preparing…"</span> }.into_any(),
        Doing::Failed(why) => view! { <span class="download-error">{why}</span> }.into_any(),
    };
    view! {
        <span class="download">
            // Not disabled while it is being prepared, so that it keeps the focus: pressing it
            // again does nothing.
            <button
                type="button"
                class="action"
                title=title
                disabled=move || !usable()
                aria-disabled=move || preparing().then_some("true")
                aria-busy=move || busy().then_some("true")
                aria-describedby=id.clone()
                on:click=press
            >
                {super::ui::icon(super::ui::DOWNLOAD_ICON)}
                {move || if said() { "Preparing…".to_string() } else { text.clone() }}
            </button>
            // Always there, so that a screen reader says what comes to be in it.
            <span id=id class="download-status" role="status" aria-live="polite">{status}</span>
        </span>
    }
    .into_any()
}
