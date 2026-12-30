//! What CI has in the bar at the top of every page: the search for a commit, and the badges.

use crate::app::flash::{self, flash};
use crate::app::pages::Search;
use crate::app::{fetch, window};
use crate::model::rate_class;
use crate::route::{self, Route, Window};
use leptos::prelude::*;
use wasm_bindgen::JsCast;

/// A magnifying glass, for the search.
const LENS: &str = r#"<svg viewBox="0 0 16 16" width="14" height="14"><circle cx="6.5" cy="6.5" r="4.75" fill="none" stroke="currentColor" stroke-width="1.6"/><path d="M10 10l4.5 4.5" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>"#;

/// Where commits are searched for, from any page. The button shows the form over the page,
/// just below the bar, and hides it. Searching, Escape, going to another page, and clicking
/// or tabbing out of the form also hide it.
pub fn search(route: RwSignal<Route>) -> Search {
    let input: NodeRef<leptos::html::Input> = NodeRef::new();
    let button: NodeRef<leptos::html::Button> = NodeRef::new();
    let form: NodeRef<leptos::html::Form> = NodeRef::new();
    let open = RwSignal::new(false);
    // What the box holds: what a page of results was searched for, or nothing. A memo, so that
    // the route being set again, as it is when a plugin arrives or another day starts, does not
    // empty the box while it is typed in.
    let searched = Memo::new(move |_| match route.get() {
        Route::Search { query } => query,
        _ => String::new(),
    });
    // Going to another page hides the form, and empties the box unless the page is a search.
    // Only the reader goes to another page: the site setting the route again, as it does when
    // a plugin arrives, does neither.
    let _ = window_event_listener(leptos::ev::hashchange, move |_| {
        open.set(false);
        if let Some(input) = input.get_untracked() {
            input.set_value(&searched.get_untracked());
        }
    });
    let back_to_button = move || {
        if let Some(button) = button.get_untracked() {
            let _ = button.focus();
        }
    };
    let toggle = move |_| {
        if open.get_untracked() {
            open.set(false);
            back_to_button();
            return;
        }
        // Shown and focused here, in the click, as a phone raises its keyboard only for focus
        // given while the reader acts.
        if let Some(form) = form.get_untracked() {
            form.set_hidden(false);
        }
        if let Some(input) = input.get_untracked() {
            let _ = input.focus();
            input.select();
        }
        open.set(true);
    };
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let query = input.get_untracked().map(|i| i.value()).unwrap_or_default();
        // A search of fewer than `search::SHORTEST` characters goes to the page that says what
        // can be searched for.
        let href = Route::Search { query: query.trim().to_string() }.href();
        let _ = window().location().set_hash(&href);
        // The search may be the one already shown, which changes no page.
        open.set(false);
        back_to_button();
    };
    // The form is hidden when the focus leaves it for anything but the button, which hides
    // it itself. Focus that leaves the window, as to another window, does not hide it.
    let left = move |ev: leptos::ev::FocusEvent| {
        if !window().document().and_then(|document| document.has_focus().ok()).unwrap_or(true) {
            return;
        }
        let to = ev.related_target().and_then(|to| to.dyn_into::<web_sys::Node>().ok());
        let inside = form.get_untracked().is_some_and(|form| AsRef::<web_sys::Node>::as_ref(&*form).contains(to.as_ref()));
        let on_button = to.is_some() && to.as_ref() == button.get_untracked().as_deref().map(AsRef::as_ref);
        if !inside && !on_button {
            open.set(false);
        }
    };
    // On the form, so that Escape works whether the box or the form has the focus.
    let escape = move |ev: leptos::ev::KeyboardEvent| {
        if ev.key() == "Escape" {
            // A search box empties itself on Escape. What was typed stays, as it does when the
            // reader clicks out.
            ev.prevent_default();
            open.set(false);
            back_to_button();
        }
    };
    Search {
        button: view! {
            <button class="find" type="button" node_ref=button title="Find a commit" aria-label="Find a commit" aria-controls="search"
                aria-expanded=move || open.get().to_string()
                // Pressing the button must not take the focus from the form, which would hide
                // it before the click shows it again.
                on:mousedown=|ev| ev.prevent_default()
                on:click=toggle inner_html=LENS></button>
        }
        .into_any(),
        form: view! {
            // It can take the focus, so that a click on it but not on the box keeps it open.
            <form id="search" class="search" role="search" tabindex="-1" node_ref=form hidden=move || !open.get() on:submit=submit on:focusout=left on:keydown=escape>
                <span class="lens" aria-hidden="true" inner_html=LENS></span>
                <input
                    type="search"
                    node_ref=input
                    aria-label="Find a commit"
                    placeholder="Find a commit: sha, title, failing job or test"
                    prop:value=move || searched.get()
                />
            </form>
        }
        .into_any(),
    }
}

/// Whether CI is passing on a branch, and its pass rate over the last 7 and 30 days, from the
/// badges the badges workflow writes. Those there are not are left out.
pub fn badges(branch: String) -> impl IntoView {
    let shown = move || {
        ["status", "week", "month"]
            .into_iter()
            .filter_map(|name| {
                let at = format!("badge {branch} {name}");
                let fetched = fetch::badge(&branch, name);
                let Some(badge) = fetched.loaded().cloned() else {
                    // Noted as none, once that is known, so the first to come flashes.
                    if !fetched.is_loading() {
                        flash::value(&at, "");
                    }
                    return None;
                };
                let (text, class, href) = match name {
                    "status" => (
                        format!("CI ({}) {}", branch.trim_start_matches("release/"), badge.message),
                        if badge.message == "passing" { "rate-100" } else { "rate-0" },
                        route::this_month_runs_href(&branch),
                    ),
                    // Of the 7 and 30 days to today, as the badges are, and as the date changes.
                    "week" => (
                        format!("last week {}", badge.message),
                        rate_class(badge.rate()),
                        Window::Week.today_href(&branch),
                    ),
                    _ => (
                        format!("last month {}", badge.message),
                        rate_class(badge.rate()),
                        Window::Days30.today_href(&branch),
                    ),
                };
                let changed = flash::value(&at, &text);
                Some(view! { <a class=format!("badge {class}") href=href title=badge.label.clone() use:flash=changed>{text}</a> })
            })
            .collect_view()
    };
    view! { <div class="badges">{shown}</div> }
}
