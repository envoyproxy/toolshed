//! A button that opens a modal dialog (`Node::Dialog`).
//!
//! The dialog keeps no state of its own, but for what the reader pressed in it that is not to be in
//! the address (`ask`). The plugin says whether it is open, from the page's query. The button is a
//! link to the page with the dialog open, and the core adds to it, and to where closing goes, what
//! the page's tables keep in the query, which the plugin is not given (`sift::with_tables`).
//!
//! An open dialog is a native `<dialog>`, shown with `showModal`, so the browser keeps the focus
//! in it and dims what is behind it. It is drawn above the page, apart from the view it is in,
//! so that it stays the same dialog, open, as the plugin's views are drawn again: only what
//! changed of its title and of what is in it is. It goes once no view has it open.
//!
//! Opening it gives the focus to the first control in it, or to its close button if it has none. If
//! the control the reader is on goes as what is in it changes, the first one then has the focus
//! (`enter`).
//!
//! Its close button, Escape and a click on the backdrop close it, and the focus goes back to
//! its button. Opening it, what is changed in it, and closing it all stay in the history entry
//! the reader is on (`ui::go_to`, `ui::replace_to`), as the README says.
//!
//! A dialog and its button are known by their text and title. Two dialogs that say the same
//! are taken for one, so a page has only one of each at a time. An open one whose text or title
//! changes, as a count in it does, is still the same one (`claim`).
//!
//! What its handlers use is made under an owner of its own, or found from the event, so that it
//! lives as long as the dialog does, and not the view it was first drawn in.

use super::{press, render, sifted, ui};
use crate::rules;
use crate::sift;
use crate::view::{Icon, View};
use leptos::prelude::*;
use leptos::tachys::view::{Mountable, Render};
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use wasm_bindgen::JsCast;

/// What a button with no text and no title says.
const NO_TEXT: &str = "Open";

thread_local! {
    /// Counts the dialogs drawn and the claims on them, to number each.
    static COUNTED: Cell<u64> = const { Cell::new(0) };
    /// The dialogs that views have open, in the order they were drawn.
    static OPEN: RefCell<Vec<Open>> = const { RefCell::new(Vec::new()) };
    /// What was pressed in a dialog (`Link::asks`), with the dialog's number.
    static ASKED: ArcRwSignal<Option<(u64, String)>> = ArcRwSignal::new(None);
}

/// What the reader pressed in the open dialog (`Link::asks`), for its plugin. What reads it is drawn
/// again as it changes.
pub fn asked() -> Option<String> {
    ASKED.with(|asked| asked.with(|asked| asked.as_ref().map(|(_, word)| word.clone())))
}

/// Keeps a word that was pressed for as long as the dialog it is in is open. It is only here, and
/// never in the address.
pub fn ask(event: &web_sys::Event, word: &str) {
    let Some(element) = dialog_of(event) else { return };
    let id = OPEN.with_borrow(|open| open.iter().find(|shown| shown.element.as_ref() == Some(&element)).map(|shown| shown.id));
    if let Some(id) = id {
        ASKED.with(|asked| asked.set(Some((id, word.to_string()))));
    }
}

/// Forgets what was pressed, as the reader goes to another place.
pub fn forget() {
    forget_if(|_| true);
}

/// Forgets what was pressed if it was in such a dialog. What is drawn of it is not drawn again if
/// nothing was.
fn forget_if(of: impl Fn(u64) -> bool) {
    ASKED.with(|asked| {
        if asked.with_untracked(|asked| asked.as_ref().is_some_and(|(id, _)| of(*id))) {
            asked.set(None);
        }
    });
}

/// A dialog, and its button, as the view says, with links the core makes or none.
pub struct Dialog {
    pub text: String,
    pub title: String,
    pub href: Option<String>,
    pub open: bool,
    pub close: Option<String>,
    pub body: View,
    pub icon: Option<Icon>,
}

/// A dialog that a view has open: what is drawn in it, which a view that has it open again
/// changes, and the last view that had it open, so that it goes when that does. The reader may
/// have closed it, which the page gone to then follows.
struct Open {
    /// Its number, which its heading is known by.
    id: u64,
    /// What its button is kept as.
    keep: String,
    text: String,
    title: ArcRwSignal<String>,
    body: ArcRwSignal<View>,
    /// How many times the page was left as its body was last drawn (`sifted::pages`), as what
    /// is drawn of a page does not follow the next.
    page: ArcRwSignal<u64>,
    close: Option<String>,
    /// The number of the last claim on it.
    claim: u64,
    /// Whether the view that made the claim is still there.
    claimed: bool,
    element: Option<web_sys::HtmlDialogElement>,
    /// The page the reader closed it on, if they did.
    shut: Option<String>,
    drawn: leptos::tachys::view::any_view::AnyViewState,
    owner: Owner,
}

impl Open {
    /// Shows it above the page, if it is not.
    fn show(&self) {
        if let Some(element) = self.element.as_ref().filter(|element| !element.open()) {
            forget_if(|id| id == self.id);
            // What the reader was on, as a control of the dialog this one is drawn in place
            // of, keeps the focus, and not the first control of this one.
            let _ = sifted::unnoted(|| element.show_modal());
        }
    }

    /// Whether the reader sees it: they have not closed it.
    fn shown(&self) -> bool {
        self.element.as_ref().is_some_and(|element| element.open())
    }

    /// What the plugin's view is drawn in.
    fn inside(&self) -> Option<web_sys::Element> {
        self.element.as_ref()?.query_selector(".modal-body").ok().flatten()
    }

    /// Takes it off the page, with what is drawn in it. If the reader was in it, as when they
    /// went back, the focus goes to its button.
    fn take_off(mut self) {
        forget_if(|id| id == self.id);
        if self.shown() {
            sifted::give_focus(&self.keep);
        }
        self.drawn.unmount();
        self.owner.cleanup();
    }
}

fn count() -> u64 {
    let next = COUNTED.get() + 1;
    COUNTED.set(next);
    next
}

/// What has the focus, if anything does.
fn active() -> Option<web_sys::Element> {
    let body = document().body().map(web_sys::Element::from);
    document().active_element().filter(|active| Some(active) != body.as_ref())
}

/// What in a dialog can have the focus.
const CONTROLS: &str = "a[href], button:enabled, input:enabled, select:enabled, textarea:enabled, [tabindex=\"0\"]";

/// Gives the focus to the first control in dialog `id` once what is in it is drawn, and the focus
/// was given back to what the reader was on if that is still there (`sifted::keep_focus`). Nothing if
/// the focus is on anything but the dialog's close button, which has it as the dialog is shown.
fn enter(id: u64) {
    request_animation_frame(move || {
        request_animation_frame(move || {
            let inside = OPEN.with_borrow(|open| open.iter().find(|shown| shown.id == id && shown.shown()).and_then(Open::inside));
            let close = |active: &web_sys::Element| active.class_name() == "modal-close";
            let Some(inside) = inside.filter(|_| active().is_none_or(|active| close(&active))) else { return };
            if let Some(first) = inside.query_selector(CONTROLS).ok().flatten().and_then(|first| first.dyn_into::<web_sys::HtmlElement>().ok()) {
                let _ = first.focus();
            }
        });
    });
}

/// Whether a link is to a place on the site, as `#…`, which is all a dialog links to.
fn fragment(href: &Option<String>) -> bool {
    href.as_deref().is_some_and(|href| href.starts_with('#'))
}

/// A button that opens a dialog, and the dialog if it is open. A button with no link, or one
/// that is not to a place on the site, is drawn disabled. A dialog with no such `close` only
/// closes.
pub fn dialog(of: Dialog) -> AnyView {
    let text = [&of.text, &of.title].into_iter().find(|text| !text.trim().is_empty()).cloned().unwrap_or_else(|| NO_TEXT.to_string());
    // A dialog with no title is named for its button.
    let title = if of.title.trim().is_empty() { text.clone() } else { of.title };
    // The dialog and its button are known by what they say, which stays as what the page's
    // query says changes, so that it stays the same dialog and the focus can be given back to
    // its button.
    let keep = sifted::kept(&["dialog", &text, &title]);
    sifted::keep_focus();
    let icon = of.icon.map(render::icon);
    let href = Some(of.href).filter(fragment).flatten();
    let close = Some(of.close).filter(fragment).flatten();
    // Opening it, or closing it, does not go to a page of another thing.
    if let Some(href) = &href {
        ui::opens_by(rules::opened_by(href, close.as_deref(), &ui::location_hash()));
    }
    let button = match href {
        Some(href) => {
            let here = sifted::links(sifted::page_hash());
            let to = move || sift::with_tables(&href, &here.try_get().unwrap_or_else(ui::location_hash));
            let pressed = keep.clone();
            let went = move |event: leptos::ev::MouseEvent| {
                if let Some((_, href)) = press::link(&event).filter(|_| ui::plain(&event)) {
                    event.prevent_default();
                    opens(&pressed, &href);
                }
            };
            view! { <a class="action opens" href=to aria-haspopup="dialog" data-keep=keep.clone() on:click=went on:keydown=sifted::space_presses>{icon}{text.clone()}</a> }.into_any()
        }
        None => view! { <span class="action opens locked" role="link" aria-disabled="true">{icon}{text.clone()}</span> }.into_any(),
    };
    if of.open {
        let claim = claim(&keep, text, title, of.body, close);
        on_cleanup(move || let_go(claim));
    }
    button
}

/// Opens the dialog kept as `keep` for its button, which goes to `to`. If a view still has it
/// open after the reader closed it, as it has no `close` or one that changed nothing, it is
/// only shown again.
fn opens(keep: &str, to: &str) {
    ui::go_to(to, true);
    OPEN.with_borrow(|open| {
        if let Some(shown) = open.iter().find(|shown| shown.keep == keep) {
            shown.show();
        }
    });
}

/// Has the dialog kept as `keep` open, with this text, title, body and close, drawing it if it
/// is not open already. One that a view has just let go of, with the same text or the same
/// title, is this one with the other changed (`rules::renamed`). One the reader closed is not
/// shown again. Gives the number of this claim on it.
fn claim(keep: &str, text: String, title: String, body: View, close: Option<String>) -> u64 {
    let (claim, page) = (count(), sifted::pages());
    let here = sift::page(&ui::location_hash());
    let body = OPEN.with_borrow_mut(|open| {
        let same = open.iter().position(|shown| shown.keep == keep);
        let alike = |shown: &Open| shown.text == text || shown.title.with_untracked(|was| *was == title);
        let renamed = || open.iter().rposition(|shown| !shown.claimed && alike(shown) && rules::renamed(shown.shown(), shown.shut.as_deref(), &here));
        let Some(shown) = same.or_else(renamed).map(|at| &mut open[at]) else { return Some(body) };
        (shown.claim, shown.claimed, shown.close) = (claim, true, close.clone());
        (shown.keep, shown.text) = (keep.to_string(), text.clone());
        if shown.title.with_untracked(|was| *was != title) {
            shown.title.set(title.clone());
        }
        if shown.page.get_untracked() != page {
            shown.page.set(page);
        }
        if shown.body.with_untracked(|was| *was != body) {
            if shown.inside().is_some_and(|inside| inside.contains(active().as_deref())) {
                enter(shown.id);
            }
            shown.body.set(body);
        }
        None
    });
    if let Some(body) = body {
        let mut shown = open(title, page);
        (shown.keep, shown.text, shown.close, shown.claim) = (keep.to_string(), text, close, claim);
        shown.show();
        // What is in it is drawn once it is shown, so that a dialog in it is shown above it.
        shown.body.set(body);
        enter(shown.id);
        OPEN.with_borrow_mut(|open| open.push(shown));
    }
    claim
}

/// Takes the dialog that a claim is on off the page, once no view drawn since has it open. That
/// is told after the views are drawn again, as a view drawn again lets go of it first.
fn let_go(claim: u64) {
    OPEN.with_borrow_mut(|open| {
        if let Some(shown) = open.iter_mut().find(|shown| shown.claim == claim) {
            shown.claimed = false;
        }
    });
    set_timeout(
        move || {
            let gone = OPEN.with_borrow_mut(|open| open.iter().position(|shown| shown.claim == claim).map(|at| open.remove(at)));
            if let Some(gone) = gone {
                gone.take_off();
            }
        },
        Duration::ZERO,
    );
}

/// Goes to where dialog `id` closes to, as the reader closed it, with what the tables keep and
/// what is typed in their searches. The focus goes back to its button. Nothing if the page no
/// longer has it open, as when the dialog it was in closed too, or if it was shown again, or if
/// another page is being gone to.
fn closed(id: u64) {
    if !OPEN.with_borrow(|open| open.iter().any(|shown| shown.id == id && shown.shown())) {
        forget_if(|of| of == id);
    }
    let here = ui::location_hash();
    let left = here != ui::hash().get_untracked();
    let of = OPEN.with_borrow_mut(|open| {
        let shown = open.iter_mut().find(|shown| shown.id == id && shown.claimed && !shown.shown())?;
        shown.shut = Some(sift::page(&here));
        (!left).then(|| (shown.keep.clone(), shown.close.clone(), shown.element.clone()))
    });
    let Some((keep, close, element)) = of else { return };
    // What has the focus in it may keep it until the page is next drawn, though it is not shown,
    // and would be taken for what the reader is on.
    if let Some(active) = active().filter(|active| element.is_some_and(|element| element.contains(Some(active)))).and_then(|active| active.dyn_into::<web_sys::HtmlElement>().ok()) {
        let _ = active.blur();
    }
    sifted::carry_focus(Some(keep));
    sifted::keep_focus();
    if let Some(to) = rules::closes_to(close.as_deref(), &sifted::with_typed(here)) {
        ui::replace_to(&to);
    }
}

/// The dialog an event on it or in it is in.
fn dialog_of(event: &web_sys::Event) -> Option<web_sys::HtmlDialogElement> {
    let target = event.target()?.dyn_into::<web_sys::Element>().ok()?;
    target.closest("dialog").ok().flatten()?.dyn_into().ok()
}

/// Draws a dialog above the page, with nothing in it yet, and no view that has it open.
/// Everything its handlers use is made under its own owner, under the app's, or found from the
/// event, so that none of it goes before the dialog does, as the view it was first drawn in is
/// drawn again.
fn open(title: String, page: u64) -> Open {
    let owner = super::within(Owner::new);
    let (title, body, page) = (ArcRwSignal::new(title), ArcRwSignal::new(View::new()), ArcRwSignal::new(page));
    let number = count();
    let id = format!("dialog-{number}");
    // A click on the dialog itself, which has no padding, is on the backdrop. It closes the
    // dialog only if it also started and ended there: a drag from one to the other is told as a
    // click on the dialog too.
    let on_itself = |event: &web_sys::MouseEvent| event.target().is_some_and(|target| event.current_target().is_some_and(|on| on == target));
    let pressed = Arc::new(AtomicBool::new(false));
    let down = {
        let pressed = pressed.clone();
        move |event: web_sys::MouseEvent| {
            let itself = on_itself(&event);
            pressed.store(itself, Ordering::Relaxed);
            // A press on the backdrop does not take the focus from what the reader was typing
            // in, which would send it before the dialog closes.
            if itself {
                event.prevent_default();
            }
        }
    };
    let up = {
        let pressed = pressed.clone();
        move |event: web_sys::MouseEvent| {
            pressed.fetch_and(on_itself(&event), Ordering::Relaxed);
        }
    };
    let clicked = move |event: web_sys::MouseEvent| {
        // A link in the dialog to a place on the site is gone to as `ui::go_to` says.
        if let Some((link, href)) = press::link(&event) {
            if rules::taken_over(ui::plain(&event), event.default_prevented(), &href, link.get_attribute("target").as_deref()) {
                event.prevent_default();
                ui::go_to(&href, true);
            }
            return;
        }
        if pressed.swap(false, Ordering::Relaxed)
            && on_itself(&event)
            && let Some(shown) = dialog_of(&event)
        {
            shown.close();
        }
    };
    let shut = |event: web_sys::MouseEvent| {
        if let Some(shown) = dialog_of(&event) {
            shown.close();
        }
    };
    let close_kept = sifted::kept(&["dialog-close", &id]);
    let labelled = id.clone();
    let found = format!("dialog[aria-labelledby={id}]");
    let heading = title.clone();
    let (drawn_body, drawn_on) = (body.clone(), page.clone());
    let drawn = owner.with(move || {
        let of = Memo::new(move |_| drawn_body.get());
        let drawn = view! {
            <dialog class="modal" aria-labelledby=labelled on:close=move |_: leptos::ev::Event| closed(number) on:mousedown=down on:mouseup=up on:click=clicked>
                <div class="modal-box">
                    <div class="modal-head">
                        <h2 id=id>{move || heading.get()}</h2>
                        <button type="button" class="modal-close" aria-label="Close" data-keep=close_kept on:mousedown=|event: web_sys::MouseEvent| event.prevent_default() on:click=shut>"×"</button>
                    </div>
                    <div class="modal-body">
                        {move || {
                            drawn_on.track();
                            render::each(of)
                        }}
                    </div>
                </div>
            </dialog>
        };
        let mut drawn = drawn.into_any().build();
        if let Some(page) = document().body() {
            drawn.mount(&page, None);
        }
        drawn
    });
    let element = document().query_selector(&found).ok().flatten().and_then(|shown| shown.dyn_into().ok());
    Open { id: number, keep: String::new(), text: String::new(), title, body, page, close: None, claim: 0, claimed: true, element, shut: None, drawn, owner }
}
