//! A table the reader can sort, filter and search (`view::Table::sift`): its facets, its search
//! box, and its rows, sifted by the core as the URL says (`sift`).
//!
//! Sorting by a column and choosing a facet's option are links, which can be gone back through.
//! Changing only what tables keep in the URL is not going to another page (`super::go`): the
//! table is sifted again where it is, and its facets, headings and search box stay as they
//! are, with only what they say changed, so the one the reader is on keeps the focus. What is
//! searched for is put in the URL a moment after the reader stops typing, in place of what was
//! there, and the links have it from when it is typed.
//!
//! When the plugin's data changes, the table is drawn again, and the facet, heading or box the
//! reader was on is given the focus back, with the caret where it was.
//!
//! A paged table goes to its first page when it is sorted, filtered, searched or cleared, as
//! each of those links leaves its page out (`sift::Sieve`), and so does what is typed when it
//! is put in the URL. Going back, or following a link, shows the page the URL says.
//!
//! The focus is given back the same way to whatever else is drawn again and marked
//! `data-keep`: the bars of a paged table, the controls of a view, and a dialog's button.

use super::flash;
use super::render::{classes, heading, looked, names, rows, shade, trs};
use super::ui;
use crate::sift::{self, Paging, Sieve, Typing};
use crate::view::{Bars, Table, TableLook};
use leptos::prelude::*;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use wasm_bindgen::JsCast;

thread_local! {
    /// What is searched for in the tables with `sift`, by their key.
    static SEARCHES: RefCell<HashMap<String, Search>> = RefCell::new(HashMap::new());
    /// Counts what was typed in any search box, for the links that keep it (`with_typed`).
    static TYPING: ArcRwSignal<u64> = ArcRwSignal::new(0);
    /// Changes after each fragment gone to (`followed`).
    static FOLLOWED: ArcRwSignal<u64> = ArcRwSignal::new(0);
    /// What the reader is on of a sifted table, so that it is given the focus back when it is
    /// drawn again: what it is (`kept`), its place among those that are the same on the page,
    /// and in a search box where the caret is.
    static FOCUSED: RefCell<Option<Focused>> = const { RefCell::new(None) };
    /// What is given the focus on the next page: the button of a dialog the reader closed, or
    /// none for whatever they are on as the page is left, and when that was asked for.
    static CARRIED: RefCell<Option<(Option<Focused>, f64)>> = const { RefCell::new(None) };
    /// How many times the page was left (`left_page`).
    static PAGES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Whether giving the focus back is due at the next frame.
    static RESTORING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether where the focus goes is not what the reader is on, as a dialog being shown
    /// gives it to its first control.
    static UNNOTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Marks what is drawn around the page rather than in it, as the header is, whose sifted
/// tables are not let go of when the page is left.
#[derive(Clone, Copy)]
pub struct OutsidePage;

/// What the reader is on (`kept`), its place among those that are the same on the page, and
/// in a search box where the caret is.
type Focused = (String, usize, Option<(u32, u32)>);

/// What is searched for in the tables under a key.
struct Search {
    /// What the boxes hold, as it is typed.
    typed: ArcRwSignal<String>,
    /// What the rows are searched for: what was typed, once it is in the URL.
    q: ArcRwSignal<String>,
    typing: Typing,
    /// The paging keys of the tables under the key, which go to their first page when what
    /// is searched for changes.
    paged: BTreeSet<String>,
}

/// How long what is carried to the next page waits for it, in milliseconds.
const CARRY_FOR: f64 = 3000.0;

/// Forgets what the reader was on, so that nothing of the next page is given the focus, unless
/// it was carried to it (`carry_focus`). Called when the page is left.
pub fn left_page() {
    match CARRIED.take().filter(|(_, at)| js_sys::Date::now() - at < CARRY_FOR) {
        Some((None, _)) => {}
        carried => FOCUSED.set(carried.and_then(|(focused, _)| focused)),
    }
    PAGES.set(PAGES.get() + 1);
}

/// Gives the focus, once it is drawn again, to what is kept as `id`, whether or not the page is
/// left first. None carries what the reader is on as the page is left, which may be what they
/// went to from what they changed.
pub(super) fn carry_focus(id: Option<String>) {
    let focused = id.map(|id| (id, 0, None));
    CARRIED.set(Some((focused.clone(), js_sys::Date::now())));
    if focused.is_some() {
        FOCUSED.set(focused);
    }
}

/// Gives the focus, once it is there, to what is kept as `id`, if the reader is on nothing.
pub(super) fn give_focus(id: &str) {
    FOCUSED.set(Some((id.to_string(), 0, None)));
    restore_soon();
}

/// Has what reads this told once another fragment was gone to and the page has followed it. That
/// is after any click that went there, which a browser ticks a box before telling.
pub(super) fn followed() {
    FOLLOWED.with(|followed| followed.track());
}

/// How many times the page was left, to tell what was drawn of one from what is of the next.
pub(super) fn pages() -> u64 {
    PAGES.get()
}

/// What the boxes of the tables under a key hold, and what their rows are searched for, as
/// the URL says when they are first drawn. A table that is paged notes its paging key.
fn search(key: &str, paged: Option<&str>) -> (ArcRwSignal<String>, ArcRwSignal<String>) {
    listen();
    SEARCHES.with_borrow_mut(|searches| {
        let search = searches.entry(key.to_string()).or_insert_with(|| {
            let q = sift::state(&ui::location_hash(), key, &[]).q;
            Search { typed: ArcRwSignal::new(q.clone()), q: ArcRwSignal::new(q), typing: Typing::default(), paged: BTreeSet::new() }
        });
        if let Some(paged) = paged {
            search.paged.insert(paged.to_string());
        }
        (search.typed.clone(), search.q.clone())
    })
}

/// Notes that another fragment was gone to, before anything is drawn for it. What was typed
/// and is not in the URL yet is dropped, as it was of the history entry left, and each search
/// is as the fragment says.
pub fn navigated(hash: &str) {
    let searches: Vec<(String, ArcRwSignal<String>, ArcRwSignal<String>)> = SEARCHES.with_borrow_mut(|searches| {
        searches
            .iter_mut()
            .map(|(key, search)| {
                search.typing.navigated();
                (key.clone(), search.typed.clone(), search.q.clone())
            })
            .collect()
    });
    for (key, typed, q) in searches {
        let said = sift::state(hash, &key, &[]).q;
        if typed.get_untracked() != said {
            typed.set(said.clone());
        }
        if q.get_untracked() != said {
            q.set(said);
        }
    }
    TYPING.with(|typing| typing.update(|typing| *typing += 1));
    set_timeout(|| FOLLOWED.with(|followed| followed.update(|followed| *followed += 1)), std::time::Duration::ZERO);
}

/// The fragment with what is typed in every search box, which links are made from, so that a
/// link followed before what was typed is in the URL keeps it. A paged table whose search
/// changes with that is on its first page in it.
pub(super) fn with_typed(hash: String) -> String {
    TYPING.with(|typing| typing.track());
    SEARCHES.with_borrow(|searches| {
        searches.iter().fold(hash, |hash, (key, search)| sift::searched_href(&hash, key, &search.typed.get_untracked(), &search.paged.iter().cloned().collect::<Vec<_>>()))
    })
}

/// The fragment links are made from, as `with_typed`, following `hash`.
pub(super) fn links(hash: Memo<String>) -> Memo<String> {
    Memo::new(move |_| with_typed(hash.get()))
}

/// The fragment of the URL, for what is drawn on the page, which stays as it was once the page
/// is left, so that what is drawn of it is not drawn again for the next page as it goes. What
/// is drawn around the page, as in the header, follows it (`OutsidePage`).
pub(super) fn page_hash() -> Memo<String> {
    let drawn_on = use_context::<OutsidePage>().is_none().then(|| PAGES.get());
    let hash = ui::hash();
    Memo::new(move |was: Option<&String>| {
        let now = hash.get();
        match was {
            Some(was) if drawn_on.is_some_and(|drawn_on| PAGES.get() != drawn_on) => was.clone(),
            _ => now,
        }
    })
}

/// Gives the focus back to what is kept (`data-keep`) once it is drawn again, as `restore_soon`
/// does, and notes from now on what the reader is on. Whatever draws what is kept calls it.
pub(super) fn keep_focus() {
    listen();
    restore_soon();
}

/// Listens, once, for what puts what was typed in the URL other than a pause, and for where
/// the reader's focus is. A click puts what was typed in the URL first, so that the history
/// entry it leaves keeps it, to go back to.
fn listen() {
    thread_local!(static LISTENING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    if LISTENING.replace(true) {
        return;
    }
    let _ = window_event_listener(leptos::ev::click, |event| {
        flush_all();
        note(event.target());
    });
    let _ = window_event_listener(leptos::ev::focusin, |event| note(event.target()));
    let _ = window_event_listener(leptos::ev::keyup, |event| note(event.target()));
    let _ = window_event_listener(leptos::ev::input, |event| note(event.target()));
    let _ = window_event_listener(leptos::ev::select, |event| note(event.target()));
    let _ = window_event_listener(leptos::ev::focusout, |event| left(event.target()));
}

/// Notes what was typed in a box of the tables under a key, which is put in the URL and
/// searched for once the reader stops typing.
fn type_in(key: &str, text: String) {
    let Some((typing, typed)) = SEARCHES.with_borrow_mut(|searches| {
        let search = searches.get_mut(key)?;
        Some((search.typing.typed(), search.typed.clone()))
    }) else {
        return;
    };
    typed.set(text);
    TYPING.with(|typing| typing.update(|typing| *typing += 1));
    let key = key.to_string();
    set_timeout(move || flush(&key, Some(typing)), std::time::Duration::from_millis(250));
}

/// Puts what was typed in a box of the tables under a key in the URL, and searches their rows
/// for it, if it is due (`Typing::take`). Not once another fragment is in the URL and not yet
/// told (`super::go`), as it would be put in that history entry: what was typed is dropped.
fn flush(key: &str, typing: Option<u64>) {
    if ui::location_hash() != ui::hash().get_untracked() {
        SEARCHES.with_borrow_mut(|searches| searches.get_mut(key).map(|search| search.typing.navigated()));
        return;
    }
    let Some((typed, q, paged)) = SEARCHES.with_borrow_mut(|searches| {
        let search = searches.get_mut(key)?;
        search.typing.take(typing).then(|| (search.typed.clone(), search.q.clone(), search.paged.iter().cloned().collect::<Vec<_>>()))
    }) else {
        return;
    };
    let text = typed.get_untracked();
    // The tables go to their first page as what they are searched for changes, in the same
    // place in history, as typing goes to no other place.
    ui::replace_hash(&sift::searched_href(&ui::location_hash(), key, &text, &paged));
    let text = text.trim().to_string();
    if q.get_untracked() != text {
        // Rows the search reveals are not new.
        flash::quiet();
        q.set(text);
    }
}

/// `flush`, for every table with something typed that is not in the URL yet.
pub(super) fn flush_all() {
    let keys: Vec<String> = SEARCHES.with_borrow(|searches| searches.iter().filter(|(_, search)| search.typing.pending()).map(|(key, _)| key.clone()).collect());
    for key in keys {
        flush(&key, None);
    }
}

/// What a facet's option, a heading, a search box or a clear link of a table, a control of a
/// bar or a view, or a dialog's button is, for its focus to be given back: `data-keep` on it.
pub(super) fn kept(parts: &[&str]) -> String {
    serde_json::to_string(parts).unwrap_or_default()
}

/// Does what moves the focus without the reader, as showing a dialog does, without taking it
/// for what they are on, so that what they were on is given the focus back.
pub(super) fn unnoted<T>(moves: impl FnOnce() -> T) -> T {
    let was = UNNOTED.replace(true);
    let done = moves();
    UNNOTED.set(was);
    done
}

/// The elements the reader can be on that are `kept` as this, in order: those in the dialog
/// on top, while one is open, as nothing else can have the focus, else those on the page.
fn same(id: &str) -> Vec<web_sys::HtmlElement> {
    let open = document().query_selector_all("dialog[open]").ok().and_then(|open| open.item(open.length().checked_sub(1)?));
    let all = match open.and_then(|top| top.dyn_into::<web_sys::Element>().ok()) {
        Some(top) => top.query_selector_all("[data-keep]"),
        None => document().query_selector_all("[data-keep]"),
    };
    let Ok(all) = all else { return Vec::new() };
    (0..all.length())
        .filter_map(|at| all.item(at).and_then(|node| node.dyn_into::<web_sys::HtmlElement>().ok()))
        .filter(|element| element.get_attribute("data-keep").as_deref() == Some(id))
        .collect()
}

/// What a kept element is, and its place among those that are the same.
fn place(element: &web_sys::HtmlElement) -> Option<(String, usize)> {
    let id = element.get_attribute("data-keep")?;
    let at = same(&id).iter().position(|other| other == element)?;
    Some((id, at))
}

/// Notes that the reader is on a kept element, if this is one and it has the focus, and where
/// the caret is in it.
fn note(target: Option<web_sys::EventTarget>) {
    if UNNOTED.get() {
        return;
    }
    let Some(element) = target.and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok()) else { return };
    if document().active_element().as_ref() != Some(element.as_ref()) {
        return;
    }
    let Some((id, at)) = place(&element) else { return };
    let caret = element.dyn_ref::<web_sys::HtmlInputElement>().and_then(|input| Some((input.selection_start().ok()??, input.selection_end().ok()??)));
    FOCUSED.set(Some((id, at, caret)));
}

/// Notes that the reader left a kept element, unless it lost the focus by being taken off the
/// page to be drawn again. That is told at the next frame, as a browser may say the focus left
/// before the element is taken off.
fn left(target: Option<web_sys::EventTarget>) {
    let Some(element) = target.and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok()) else { return };
    if element.get_attribute("data-keep").is_none() {
        return;
    }
    request_animation_frame(move || {
        if !element.is_connected() || document().active_element().as_ref() == Some(element.as_ref()) {
            return;
        }
        let was = place(&element);
        FOCUSED.with_borrow_mut(|focused| {
            if focused.as_ref().map(|(id, at, _)| (id.clone(), *at)) == was {
                *focused = None;
            }
        });
    });
}

/// Gives the focus back, at the next frame, to what the reader was on, if it was drawn again.
/// It may have been drawn as a new element, and the focus is then on nothing, or the element
/// it was may now be another, as when an option is added before it, and the focus is on that.
/// If the focus is on anything else, the reader went there, and it stays.
fn restore_soon() {
    if RESTORING.replace(true) {
        return;
    }
    request_animation_frame(|| {
        RESTORING.set(false);
        restore(true);
    });
}

/// Gives the focus back, as `restore_soon` says, and tries once more at the next frame if
/// what it is given to cannot take it yet, as a dialog that has only just been shown.
fn restore(again: bool) {
    {
        let Some((id, at, caret)) = FOCUSED.with_borrow(Clone::clone) else { return };
        let body = document().body().map(web_sys::Element::from);
        let active = document().active_element().filter(|active| Some(active) != body.as_ref());
        if let Some(active) = &active {
            let kept = active.dyn_ref::<web_sys::HtmlElement>().filter(|active| active.has_attribute("data-keep"));
            if kept.is_none_or(|active| place(active) == Some((id.clone(), at))) {
                return;
            }
        }
        let Some(element) = same(&id).into_iter().nth(at) else { return };
        let _ = element.focus();
        // What cannot take the focus now, as a step past the last page, gives it to what it
        // says of those around it (`data-keep-else`).
        let element = match (focused(&element), element.get_attribute("data-keep-else")) {
            (false, Some(other)) => match instead(&element, &other) {
                Some(other) => {
                    let _ = other.focus();
                    other
                }
                None => return,
            },
            _ => element,
        };
        if !focused(&element) {
            if again {
                request_animation_frame(|| restore(false));
            }
            return;
        }
        if let (Some(input), Some((start, end))) = (element.dyn_ref::<web_sys::HtmlInputElement>(), caret) {
            let _ = input.set_selection_range(start, end);
        }
    }
}

/// What is kept as `id` in the bar or group an element is in.
fn instead(element: &web_sys::HtmlElement, id: &str) -> Option<web_sys::HtmlElement> {
    let around = element.closest(".pager, .filters").ok().flatten()?;
    let all = around.query_selector_all("[data-keep]").ok()?;
    (0..all.length())
        .filter_map(|at| all.item(at).and_then(|node| node.dyn_into::<web_sys::HtmlElement>().ok()))
        .find(|other| other.get_attribute("data-keep").as_deref() == Some(id))
}

/// Whether the reader is on this element.
fn focused(element: &web_sys::Element) -> bool {
    document().active_element().as_ref() == Some(element)
}

/// Presses a link that is drawn as a button with Space, as a button is. Enter follows it, as
/// it does any link.
pub(super) fn space_presses(event: leptos::ev::KeyboardEvent) {
    if event.key() != " " {
        return;
    }
    event.prevent_default();
    if let Some(element) = event.target().and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok()) {
        element.click();
    }
}

/// A sifted table. A table with no rows is drawn as any other is.
pub fn table(table: Table, sieve: Sieve) -> AnyView {
    if table.rows.is_empty() {
        return rows(table, usize::MAX);
    }
    let key = sieve.key().to_string();
    let paged = sieve.paged().map(str::to_string);
    let sieve = std::sync::Arc::new(sieve);
    let (typed, q) = search(&key, paged.as_deref());
    // A table drawn in the page is of it. Once that is left, it is not sifted again as it goes,
    // so that its rows are not noted for their flash as of the next page. One drawn around the
    // page, as in the header, stays (`OutsidePage`).
    let drawn_on = use_context::<OutsidePage>().is_none().then(|| PAGES.get());
    let gone = move || drawn_on.is_some_and(|drawn_on| PAGES.get() != drawn_on);
    let hash = page_hash();
    let sifted = {
        let (sieve, q) = (sieve.clone(), q.clone());
        Memo::new(move |was: Option<&sift::Sifted>| {
            let mut state = sieve.state(&hash.get());
            if sieve.searches() {
                state.q = q.get();
            }
            match was {
                Some(was) if gone() => was.clone(),
                _ => sieve.sift(&state),
            }
        })
    };
    // The links keep what is typed, which may not be in the URL yet, in this table's box or
    // any other's.
    let here = links(hash);
    let tabs = {
        let sieve = sieve.clone();
        Memo::new(move |_| sifted.with(|sifted| here.with(|here| sieve.tabs(here, sifted))))
    };
    let clear = {
        let sieve = sieve.clone();
        Memo::new(move |_| here.with(|here| sieve.clear_href(here)))
    };
    // Something typed and not in the URL yet is put there before the table goes. Once another
    // fragment is gone to, nothing is (`navigated`).
    {
        let key = key.clone();
        on_cleanup(move || flush(&key, None));
    }
    restore_soon();
    let facets = facets(&key, &sieve, tabs);
    let search = table.search.clone().map(|placeholder| {
        let input: NodeRef<leptos::html::Input> = NodeRef::new();
        // The box shows what is typed in any box of the tables under the key, or what the URL
        // says when it is gone to. It is written only when it is not that already, so the
        // caret stays where it is.
        let shows = typed.clone();
        Effect::new(move |_| {
            let text = shows.get();
            let Some(input) = input.get() else { return };
            if input.value() != text {
                let (start, end) = (input.selection_start().ok().flatten(), input.selection_end().ok().flatten());
                input.set_value(&text);
                // Setting where the caret is may give a box the focus, in some browsers.
                if let (true, Some(start), Some(end)) = (focused(&input), start, end) {
                    let most = text.encode_utf16().count() as u32;
                    let _ = input.set_selection_range(start.min(most), end.min(most));
                }
            }
        });
        let typing = key.clone();
        view! {
            <input
                node_ref=input
                type="search"
                class="sift-search"
                data-keep=kept(&[&key, "q"])
                value=typed.get_untracked()
                placeholder=placeholder.clone()
                aria-label=placeholder
                on:input=move |event| type_in(&typing, event_target_value(&event))
            />
        }
    });
    // The clear link is hidden once it is followed, and the focus is then given to what is
    // first of what it cleared: the search box, the first facet's first option, or the table.
    let (controls, drawn_table) = (NodeRef::<leptos::html::Div>::new(), NodeRef::<leptos::html::Table>::new());
    let cleared: StoredValue<Option<String>> = StoredValue::new(None);
    Effect::new(move |_| {
        let now = hash.get();
        if cleared.with_value(|cleared| cleared.as_deref() != Some(now.as_str())) {
            return;
        }
        cleared.set_value(None);
        request_animation_frame(move || {
            let active = document().active_element();
            let body = document().body().map(web_sys::Element::from);
            let on_link = active.as_ref().is_none_or(|active| Some(active) == body.as_ref() || active.matches(".sift .clear").unwrap_or(false));
            if !on_link {
                return;
            }
            let within = |selector: &str| controls.get_untracked().and_then(|controls| controls.query_selector(selector).ok().flatten());
            let first = within("input.sift-search").or_else(|| within(".facet .tab"));
            let first = first.or_else(|| drawn_table.get_untracked().map(web_sys::Element::from));
            if let Some(first) = first.and_then(|first| first.dyn_into::<web_sys::HtmlElement>().ok()) {
                let _ = first.focus();
            }
        });
    });
    let sifts = facets.is_some() || search.is_some();
    let clearing = view! {
        <a
            class="clear"
            href=move || clear.get().unwrap_or_default()
            hidden=move || clear.with(Option::is_none)
            data-keep=kept(&[&key, "clear"])
            on:click=move |event: leptos::ev::MouseEvent| {
                // Not when it is opened elsewhere, as in a new tab.
                if event.button() == 0 && !(event.ctrl_key() || event.meta_key() || event.shift_key() || event.alt_key()) {
                    cleared.set_value(clear.get_untracked());
                }
            }
        >
            "Clear filters"
        </a>
    };
    // A table that is only sorted has nothing above it.
    let controls = sifts.then(|| {
        view! {
            <div class="sift" node_ref=controls>
                {facets}
                <div class="sift-line">{search}{clearing}</div>
            </div>
        }
    });
    // The headings are drawn once. Those that sort say how the rows are sorted, and link to
    // sorting them otherwise, as what is chosen changes.
    let columns: Vec<String> = table.head.iter().map(|head| names(&head.name)).collect();
    let head = table
        .head
        .iter()
        .zip(&columns)
        .enumerate()
        .map(|(column, (head, name))| {
            if !sieve.sorts(column) {
                return heading(head, name);
            }
            let sieve = sieve.clone();
            let href = move || sifted.with(|sifted| here.with(|here| sieve.sort_href(here, column, sifted))).unwrap_or_default();
            let way = move || sifted.with(|sifted| sifted.sort.filter(|(at, _)| *at == column).map(|(_, down)| down));
            let said = move || match way() {
                Some(false) => Some("ascending"),
                Some(true) => Some("descending"),
                None => None,
            };
            let mark = move || match way() {
                Some(false) => "▲",
                Some(true) => "▼",
                None => "↕",
            };
            view! {
                <th scope="col" class=classes(&[name, if head.number { "num" } else { "" }, "sorts", super::render::hued(head.state)]) title=super::render::head_title(head) aria-sort=said>
                    <a class="sort" href=href data-keep=kept(&[&key, "sort", &head.name])>
                        {super::render::head_text(head)}
                        <span class=move || if way().is_some() { "sort-mark" } else { "sort-mark idle" } aria-hidden="true">{mark}</span>
                    </a>
                </th>
            }
            .into_any()
        })
        .collect_view();
    let headed = !columns.is_empty();
    let size = paged.as_deref().map(|paged| super::pager::size(paged, table.per_page));
    let count = Memo::new(move |_| sifted.with(|sifted| sifted.rows.len()));
    // Where the table is in its pages, as the URL says, if it is paged: the page it says, or
    // the nearest there is. Nothing else takes it to another page, so going back shows the
    // page that was left.
    let paging = {
        let (paged, size) = (paged.clone(), size.clone());
        Memo::new(move |_| {
            let (paged, size) = (paged.as_ref()?, size.as_ref()?);
            Some(Paging::of(count.get(), size.get(), sift::page_number(&hash.get(), paged)))
        })
    };
    let body = {
        let (table, columns) = (table.clone(), columns.clone());
        move || {
            let order = sifted.with(|sifted| sifted.rows.clone());
            let (start, showing) = paging.get().map_or((0, usize::MAX), |paging| (paging.start(), paging.shown()));
            let order: Vec<usize> = order.into_iter().skip(start).collect();
            // A row is noted for its flash only as it is shown, so that one that changes while
            // it is hidden is told from how it was when it was last shown.
            let seen: BTreeSet<usize> = order.iter().take(showing).copied().collect();
            let changed = table
                .flash
                .as_ref()
                .map(|key| flash::rows_shown(&flash::on_page(key), table.keys.iter().enumerate().map(|(at, (key, print))| (key.clone(), *print, seen.contains(&at)))))
                .unwrap_or_default();
            trs(&table, &order, showing, &changed, &columns)
        }
    };
    let none = move || count.get() == 0;
    let drawn = view! {
        <table class=classes(&[looked(table.look), &names(&table.name)]) hidden=none node_ref=drawn_table tabindex="-1">
            {headed.then(|| view! { <thead><tr>{head}</tr></thead> })}
            <tbody>{body}</tbody>
        </table>
    };
    let drawn = if table.look == TableLook::Wide { view! { <div class="scroll">{drawn}</div> }.into_any() } else { drawn.into_any() };
    // What a table with no rows says (`empty`) is not said here, as it may not be what is meant
    // of rows that are hidden.
    let nothing = view! { <p class="note" hidden=move || !none()>"Nothing matches."</p> };
    // The bars, while there is more than one page or more rows than the smallest page has. A
    // table with `sift` has one above it too, unless it says.
    let total = table.rows.len();
    let top = table.bars != Bars::Bottom;
    let name = if table.name.trim().is_empty() { paged.clone().unwrap_or_default() } else { table.name.clone() };
    let bar = move |bottom: bool| {
        let (paged, size) = (paged.as_ref()?, size.clone()?);
        Some(super::pager::bars(paged, &name, paging, Signal::stored(total), here.into(), bottom, size))
    };
    let (above, below) = (top.then(|| bar(false)), bar(true));
    view! { {controls} {above} {drawn} {nothing} {below} }.into_any()
}

/// The facets of a table: a row of chips for each, under its label, in one group. Each chip is
/// a link that chooses what it says, drawn as a button that is pressed if that is chosen. The
/// chips are drawn once: where they link, whether they are pressed, and their counts change as
/// what is chosen does. A chip with no rows is dimmed, and can still be chosen.
fn facets(key: &str, sieve: &Sieve, tabs: Memo<Vec<(String, Vec<crate::view::Tab>)>>) -> Option<AnyView> {
    let drawn = tabs.get_untracked();
    if drawn.is_empty() {
        return None;
    }
    let rows = drawn
        .into_iter()
        .zip(sieve.facets())
        .enumerate()
        .map(|(place, ((label, of), facet))| {
            let values: Vec<&str> = facet.any.iter().map(|_| "*").chain(facet.options.iter().map(|option| option.value.as_str())).collect();
            let chips = of
                .into_iter()
                .enumerate()
                .map(|(at, tab)| {
                    let read = move |of: fn(&crate::view::Tab) -> String| tabs.with(|tabs| tabs.get(place).and_then(|(_, tabs)| tabs.get(at)).map(of).unwrap_or_default());
                    let pressed = move || tabs.with(|tabs| tabs.get(place).and_then(|(_, tabs)| tabs.get(at)).is_some_and(|tab| tab.current));
                    let count = move || read(|tab| tab.count.clone().unwrap_or_default());
                    let state = shade(tab.state);
                    let class = move || classes(&["tab", state, if pressed() { "current" } else { "" }, if count() == "0" { "none" } else { "" }]);
                    view! {
                        <a
                            class=class
                            href=move || read(|tab| tab.href.clone())
                            title=tab.title
                            role="button"
                            aria-pressed=move || if pressed() { "true" } else { "false" }
                            data-keep=kept(&[key, "facet", &facet.name, values.get(at).copied().unwrap_or_default()])
                            on:keydown=space_presses
                        >
                            {tab.text}
                            " (" {count} ")"
                        </a>
                    }
                })
                .collect_view();
            let shown = (!label.is_empty()).then(|| view! { <span class="facet-label" aria-hidden="true">{label.clone()}</span> });
            view! { <div class="facet" role="group" aria-label=Some(label).filter(|label| !label.is_empty())>{shown}<span class="tabs">{chips}</span></div> }
        })
        .collect_view();
    Some(view! { <div class="facets" role="group" aria-label="Filters">{rows}</div> }.into_any())
}
