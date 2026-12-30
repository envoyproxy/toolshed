//! What the pages have in common: the steps to a page, charts, links to the forge, and the
//! address and what is kept in it.

use crate::rules::{self, Go};
use super::fetch::Fetched;
use super::pages::Crumb;
use super::window;
use crate::model::{self, forge};
use crate::route;
use crate::view::Node;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

pub use crate::view::Shade;

/// A count or rate, shaded as deep as it is of the most in its column, unless it is none.
pub fn shaded(shade: Shade, text: String, value: f64, max: f64) -> impl IntoView + use<> {
    let class = match shade {
        _ if value <= 0.0 => "count",
        Shade::Passed => "count shaded passed",
        Shade::Failed => "count shaded failed",
        Shade::Cancelled => "count shaded cancelled",
    };
    let style = format!("--depth: {:.2}", model::depth(value, max));
    view! { <td class=class style=style>{text}</td> }
}


/// A chart, put in the page as it is.
pub fn svg(class: &'static str, svg: String) -> impl IntoView {
    view! { <div class=class inner_html=svg></div> }
}

/// What a link of on-call's is to, or does, as it is marked, from GitHub's Octicons: Copyright (c)
/// GitHub Inc., MIT licensed, as `git-pull-request`, `issue-opened` and `play` (now
/// `triangle-circle`) are, of the same size as the mark of the forge, which is `Forge::mark`.
pub const PULL_ICON: &str = r#"<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="currentColor" d="M1.5 3.25a2.25 2.25 0 1 1 3 2.122v5.256a2.251 2.251 0 1 1-1.5 0V5.372A2.25 2.25 0 0 1 1.5 3.25Zm5.677-.177L9.573.677A.25.25 0 0 1 10 .854V2.5h1A2.5 2.5 0 0 1 13.5 5v5.628a2.251 2.251 0 1 1-1.5 0V5a1 1 0 0 0-1-1h-1v1.646a.25.25 0 0 1-.427.177L7.177 3.427a.25.25 0 0 1 0-.354ZM3.75 2.5a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm0 9.5a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm8.25.75a.75.75 0 1 0 1.5 0 .75.75 0 0 0-1.5 0Z"/></svg>"#;
pub const ISSUE_ICON: &str = r#"<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="currentColor" d="M8 9.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3Z"/><path fill="currentColor" d="M8 0a8 8 0 1 1 0 16A8 8 0 0 1 8 0ZM1.5 8a6.5 6.5 0 1 0 13 0 6.5 6.5 0 0 0-13 0Z"/></svg>"#;

pub const PLAY_ICON: &str = r#"<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="currentColor" d="M8 0a8 8 0 1 1 0 16A8 8 0 0 1 8 0ZM1.5 8a6.5 6.5 0 1 0 13 0 6.5 6.5 0 0 0-13 0Zm4.879-2.773 4.264 2.559a.25.25 0 0 1 0 .428l-4.264 2.559A.25.25 0 0 1 6 10.559V5.442a.25.25 0 0 1 .379-.215Z"/></svg>"#;

pub const DOWNLOAD_ICON: &str = r#"<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="currentColor" d="M2.75 14A1.75 1.75 0 0 1 1 12.25v-2.5a.75.75 0 0 1 1.5 0v2.5c0 .138.112.25.25.25h10.5a.25.25 0 0 0 .25-.25v-2.5a.75.75 0 0 1 1.5 0v2.5A1.75 1.75 0 0 1 13.25 14Z"/><path fill="currentColor" d="M7.25 7.689V2a.75.75 0 0 1 1.5 0v5.689l1.97-1.969a.749.749 0 1 1 1.06 1.06l-3.25 3.25a.749.749 0 0 1-1.06 0L4.22 6.78a.749.749 0 1 1 1.06-1.06l1.97 1.969Z"/></svg>"#;

/// An icon, before what it marks: one of those above, or the mark of the forge. It is put in
/// the page as it is, and not escaped, so it must never be made from data. A plugin's icon is
/// a `view::Icon`, which `render` builds.
pub fn icon(svg: &'static str) -> impl IntoView + use<> {
    view! { <span class="icon" inner_html=svg></span> }
}

/// A link to the forge, with its mark, which says where it goes.
pub fn forge_link(class: &'static str, href: String, what: &str, text: String) -> impl IntoView + use<> {
    let title = format!("{what}{}", forge().name());
    view! { <a class=class href=href title=title>{icon(forge().mark())}{text}</a> }
}

/// Someone's picture, as the forge has it for their login, if that could be one.
pub fn avatar(login: &str) -> Option<impl IntoView + use<>> {
    let src = forge().avatar(login.trim())?;
    Some(view! { <img class="avatar" src=src alt="" width="20" height="20" loading="lazy" referrerpolicy="no-referrer" /> })
}

/// Someone, linked to where they are on the forge, with their picture, or its mark if they have
/// a login which could not be one.
pub fn person(login: &str) -> AnyView {
    let login = login.trim();
    let href = forge().person(login);
    match avatar(login) {
        Some(avatar) => view! { <a class="person" href=href title=format!("On {}", forge().name())>{avatar}{login.to_string()}</a> }.into_any(),
        None => forge_link("person", href, "On ", login.to_string()).into_any(),
    }
}

/// A link to a commit on the forge, by the start of its sha.
pub fn sha_link(href: String, sha: &str) -> impl IntoView + use<> {
    forge_link("sha", href, "The commit, on ", sha.chars().take(10).collect())
}

/// A link to a run on the forge, as it calls one.
pub fn run_link(href: String) -> impl IntoView + use<> {
    let run = forge().words().run;
    forge_link("to-run", href, &format!("The {run}, on "), run.into())
}

/// What a page is of, in the middle, between links to the period before and after it.
pub fn title_bar(title: String, before: Option<(String, String)>, after: Option<(String, String)>) -> impl IntoView + use<> {
    view! {
        <div class="title-bar">
            <span class="before">{before.map(|(href, text)| view! { <a href=href>{format!("← {text}")}</a> })}</span>
            <h1>{title}</h1>
            <span class="after">{after.map(|(href, text)| view! { <a href=href>{format!("{text} →")}</a> })}</span>
        </div>
    }
}

/// That something is being fetched.
pub fn fetching(what: String) -> AnyView {
    view! { <p class="note">{format!("Fetching {what}…")}</p> }.into_any()
}

/// The fragment of the URL, as it is now.
pub fn location_hash() -> String {
    window().location().hash().unwrap_or_default()
}

/// Whether a click follows a link here, and not elsewhere, as in a new tab.
pub fn plain(event: &web_sys::MouseEvent) -> bool {
    event.button() == 0 && !(event.ctrl_key() || event.meta_key() || event.shift_key() || event.alt_key())
}

/// What is after the `?` of the URL, which is how a page is filtered.
pub fn query() -> Vec<(String, String)> {
    route::query(&location_hash())
}

thread_local! {
    /// The fragment of the URL, for what makes links from it.
    static HASH: std::cell::RefCell<Option<ArcRwSignal<String>>> = const { std::cell::RefCell::new(None) };
}

/// The fragment of the URL, as the site last knew it. It is set when the reader goes to another
/// (`set_hash`), and when it is replaced (`replace_hash`), so a link made from it keeps what
/// was put in it, and what it was before a `hashchange` is known.
pub fn hash() -> ArcRwSignal<String> {
    HASH.with_borrow_mut(|hash| hash.get_or_insert_with(|| ArcRwSignal::new(location_hash())).clone())
}

/// Notes that the reader went to another fragment.
pub fn set_hash(now: &str) {
    let hash = hash();
    if hash.get_untracked() != now {
        hash.set(now.to_string());
    }
}

/// Replaces the fragment of the URL, which is not navigating: there is no `hashchange`, and
/// nothing to go back through. Everything that replaces it does so here, so that `hash` is
/// as it is.
pub fn replace_hash(wanted: &str) {
    if wanted != location_hash()
        && let Ok(history) = window().history()
    {
        let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(wanted));
    }
    set_hash(wanted);
}

/// What draws the page for the fragment it is on now, given the one it was.
type Draw = Box<dyn Fn(String)>;

thread_local! {
    /// What draws the page for a fragment the core went to (`gone_to`).
    static ON_GONE_TO: std::cell::RefCell<Option<Draw>> = const { std::cell::RefCell::new(None) };
}

/// Says what draws the page for a fragment the core went to, given the one it was.
pub fn on_gone_to(draw: impl Fn(String) + 'static) {
    ON_GONE_TO.set(Some(Box::new(draw)));
}

/// Draws the page for the fragment the core just went to from `was`, so that a click that a
/// field's change waited for (`press`) is told of the page as it is after the change.
fn gone_to(was: String) {
    ON_GONE_TO.with_borrow(|draw| {
        if let Some(draw) = draw {
            draw(was);
        }
    });
}

/// Replaces the fragment of the URL, as `replace_hash` does, and draws the page for it as
/// though it were gone to, without a place in history of its own.
pub fn replace_to(wanted: &str) {
    let was = hash().get_untracked();
    replace_hash(wanted);
    gone_to(was);
}

/// Whether an element is in a dialog that is open.
pub fn in_open_dialog(element: &web_sys::Element) -> bool {
    element.closest("dialog[open]").ok().flatten().is_some()
}

/// Whether an element was in a dialog that is closed, or is off the page: what the reader did
/// in it and did not send is dropped, as closing a dialog is giving up what is in it.
pub fn in_closed_dialog(element: &web_sys::Element) -> bool {
    !element.is_connected() || element.closest("dialog").ok().flatten().is_some_and(|dialog| !dialog.has_attribute("open"))
}

thread_local! {
    /// What changes how the page in view is shown, and not what it is of.
    static WITHIN: std::cell::RefCell<rules::Within> = std::cell::RefCell::default();
}

/// Notes the query names that the page's controls keep their values in.
pub fn filters_by(params: impl Iterator<Item = String>) {
    WITHIN.with_borrow_mut(|within| within.params.extend(params));
}

/// Notes the query names that one of the page's dialogs is open by.
pub fn opens_by(names: impl IntoIterator<Item = String>) {
    WITHIN.with_borrow_mut(|within| within.dialogs.extend(names));
}

/// Forgets what changes how the page is shown, as another path is gone to.
pub fn left_path() {
    WITHIN.take();
}

/// Whether a page is of the same thing as `page` (`rules::same_item`).
pub fn same_item_as(page: &str) -> impl Fn(&str) -> bool + '_ {
    move |other| WITHIN.with_borrow(|within| rules::same_item(page, other, within))
}

/// Goes to a place on the site, as the core does for what the reader uses: a link, a control
/// with a `param`, a step or page of a bar. For a dialog's button, or something in an open
/// dialog (`in_open_dialog`), it goes in place of the entry in history, on the same path
/// (`rules::going`).
pub fn go_to(to: &str, dialog: bool) {
    match rules::going(&location_hash(), to, dialog) {
        Some(Go::Push) => {
            // What is typed in a search stays in the entry left.
            super::sifted::flush_all();
            let was = hash().get_untracked();
            super::dialog::forget();
            let _ = window().location().set_hash(to.trim_start_matches('#'));
            gone_to(was);
        }
        Some(Go::Replace) => replace_to(to),
        None => {}
    }
}

/// Keeps the URL as a filter is, so that it can be linked to. Only the filter's own names are
/// set: the rest of the query, such as what a table keeps (`sift`), stays. When the filter
/// changes, the list paged under `paged` goes to its first page in the same URL, as what it
/// shows changes. As the page is drawn, its page stays as the URL says.
pub fn keep_in_url(paged: &'static str, pairs: impl Fn() -> Vec<(&'static str, String)> + 'static) {
    let page = format!("{paged}.page");
    Effect::new(move |was: Option<Vec<(&'static str, String)>>| {
        let now = pairs();
        let mut pairs: Vec<(&str, String)> = now.clone();
        if was.is_some_and(|was| was != now) {
            pairs.push((page.as_str(), String::new()));
        }
        let hash = location_hash();
        replace_hash(&route::with_params(&hash, &pairs));
        now
    });
}

/// Says which months' files could not be fetched or read, as a node.
pub fn problems_note(what: &str, months: &[String]) -> Node {
    Node::problem(format!("The {what} of {} could not be fetched or read, so are left out.", months.join(", ")))
}

/// That what a page is of could not be had, and why.
pub fn not_had<T>(fetched: &Fetched<T>, what: &str) -> impl IntoView + use<T> {
    let said = match fetched {
        Fetched::Missing => format!("There is no report of {what}."),
        Fetched::Unreadable => format!("The report of {what} could not be read."),
        _ => format!("The report of {what} could not be fetched. Going to it again tries again."),
    };
    view! { <p class="note">{said}</p> }
}

/// The steps to a page, each up a link.
pub fn crumbs(steps: Vec<Crumb>) -> AnyView {
    steps
        .into_iter()
        // A plugin may have given the steps, so a link is only made if it is safe.
        .map(|(text, href)| match href.filter(|href| crate::view::safe_href(href)) {
            Some(href) => view! { <span class="crumb"><a href=href>{text}</a></span> }.into_any(),
            None => view! { <span class="crumb">{text}</span> }.into_any(),
        })
        .collect_view()
        .into_any()
}

/// Links which leave the site, to the forge and to what is kept in the bucket, open in a tab of their
/// own, so that where on the site they were followed from is still there. The site's own are all
/// `#` links.
pub fn open_elsewhere() {
    let on_click = Closure::<dyn Fn(web_sys::Event)>::new(|event: web_sys::Event| {
        let Some(link) = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
            .and_then(|element| element.closest("a[href]").ok().flatten())
        else {
            return;
        };
        if !link.get_attribute("href").unwrap_or_default().starts_with('#') {
            let _ = link.set_attribute("target", "_blank");
            let _ = link.set_attribute("rel", "noopener");
        }
    });
    if let Some(document) = window().document() {
        let _ = document.add_event_listener_with_callback("click", on_click.as_ref().unchecked_ref());
    }
    on_click.forget();
}
