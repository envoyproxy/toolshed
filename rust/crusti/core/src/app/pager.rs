//! The bars of a paged table (`view::Table::paged`): first and previous page at the left,
//! next and last at the right, and between them "Showing page [1] of 4   [20] items per page": the
//! page it is on, which can be typed in, of how many, and how many rows a page shows, which
//! the reader can choose.
//!
//! The page is in the query of the URL (`sift::page_href`), so going to another is a link
//! that can be gone back through, and going back or following a link shows the page it says.
//! How many rows a page shows is kept in the browser, by the table's key, so it stays as the
//! reader chose it. All the rows is kept only while the tab is open.
//!
//! A bar is drawn once, and what it says follows the page, so what is typed in its page box
//! stays as the data is drawn again. A step that cannot be taken any more, as next on the last
//! page, is drawn again, and gives the focus to the page box of its bar (`data-keep`).

use super::{files, flash, sifted, theme, ui};
use crate::rules;
use crate::sift::{self, ALL_ROWS, PAGE_SIZES, Paging};
use leptos::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use wasm_bindgen::JsCast;

thread_local! {
    /// How many rows a page of each paged table shows, by its key.
    static SIZES: RefCell<HashMap<String, ArcRwSignal<usize>>> = RefCell::new(HashMap::new());
}

/// What all the rows is kept as for the tab, in place of a size.
const ALL: &str = "all";

/// What the page size of the tables with `key` is kept under in the browser.
fn stored(key: &str) -> String {
    sift::size_key(&files::site().prefix, key)
}

/// Where all the rows is kept while the tab is open, if it can be.
fn session() -> Option<web_sys::Storage> {
    window().session_storage().ok().flatten()
}

/// How many rows a page of the tables with `key` shows: as the reader chose in this tab, or
/// before in this browser, else as the table says.
pub fn size(key: &str, said: Option<usize>) -> ArcRwSignal<usize> {
    SIZES.with_borrow_mut(|sizes| {
        sizes
            .entry(key.to_string())
            .or_insert_with(|| {
                let all = session().and_then(|storage| storage.get_item(&stored(key)).ok().flatten()).is_some_and(|kept| kept == ALL);
                let kept = theme::storage().and_then(|storage| storage.get_item(&stored(key)).ok().flatten()).and_then(|kept| sift::kept_size(&kept));
                ArcRwSignal::new(if all { ALL_ROWS } else { kept.unwrap_or_else(|| sift::page_size(said)) })
            })
            .clone()
    })
}

/// Keeps how many rows a page of the tables with `key` shows: a size for this browser, and all
/// the rows only for this tab, so the next visit shows a page again. One that cannot be kept
/// is kept only while the page is.
fn keep(key: &str, size: usize) {
    let at = stored(key);
    if size == ALL_ROWS {
        if let Some(storage) = session() {
            let _ = storage.set_item(&at, ALL);
        }
        return;
    }
    if let Some(storage) = session() {
        let _ = storage.remove_item(&at);
    }
    if let Some(storage) = theme::storage() {
        let _ = storage.set_item(&at, &size.to_string());
    }
}

/// From a bar below a table, the start of the table's block: its filters, search and bar
/// above, if it has them, else the table. What is hidden between them is passed over.
fn start_above(bar: &web_sys::Element) -> Option<web_sys::Element> {
    let mut start = None;
    let mut at = bar.previous_element_sibling();
    while let Some(element) = at {
        let hidden = element.has_attribute("hidden");
        if !hidden && !element.matches("table, .scroll, .pager, .sift, .filters").unwrap_or(false) {
            break;
        }
        if !hidden {
            start = Some(element.clone());
        }
        at = element.previous_element_sibling();
    }
    start
}

/// Scrolls the start of the table above the bar an element is in into view, if it is the bar
/// below, so that the page gone to is read from its start with what sifts it in view.
fn to_top(from: &web_sys::Element) {
    let bar = from.closest(".pager.bottom").ok().flatten();
    if let Some(start) = bar.as_ref().and_then(start_above) {
        start.scroll_into_view_with_bool(true);
    }
}

/// The element an event came from.
fn from(event: &web_sys::Event) -> Option<web_sys::Element> {
    event.target().and_then(|target| target.dyn_into::<web_sys::Element>().ok())
}

/// What a bar's navigation is called, for screen readers: which table it pages, and where it
/// is, so that the bars of several tables are told apart.
fn called(name: &str, bottom: bool) -> String {
    format!("Pages of {name}, {} the table", if bottom { "below" } else { "above" })
}

/// A bar of a paged table with `key`, called `name`, at the top or the bottom. `total` is how
/// many rows it has before filters, said when filters leave fewer. `here` is the fragment its
/// links are made from, which they follow as it changes. The bar is drawn once: where it is in
/// the pages changes only what it says, so that what is typed in its page box stays as the
/// data is drawn again.
pub fn bar(key: &str, name: &str, paging: Signal<Paging>, total: Signal<usize>, here: Signal<String>, bottom: bool, size: ArcRwSignal<usize>) -> AnyView {
    sifted::keep_focus();
    let place = if bottom { "bottom" } else { "top" };
    let kept = {
        let key = key.to_string();
        move |what: &str| sifted::kept(&["pager", &key, place, what])
    };
    let page = Memo::new(move |_| paging.get().page);
    let pages = Memo::new(move |_| paging.get().pages);
    let all = Memo::new(move |_| paging.get().size == ALL_ROWS);
    let steps = Memo::new(move |_| !all.get() && pages.get() > 1);
    // A step, which is a link while it can be taken. One that cannot be, as next on the last
    // page, gives the focus to the page box, or the size.
    let step = |to: fn(usize, usize) -> usize, text: &'static str, said: &'static str, what: &'static str, can: fn(usize, usize) -> bool| {
        let can = Memo::new(move |_| can(page.get(), pages.get()));
        let (key, kept) = (key.to_string(), kept.clone());
        move || {
            if all.get() {
                return None;
            }
            // The step the reader took may be one that can no longer be.
            sifted::keep_focus();
            Some(if can.get() {
                let key = key.clone();
                view! {
                    <a
                        class="pager-step"
                        href=move || sift::page_href(&here.get(), &key, to(page.get(), pages.get()))
                        title=said
                        aria-label=said
                        data-keep=kept(what)
                        on:click=move |event: leptos::ev::MouseEvent| {
                            if ui::plain(&event) {
                                flash::quiet();
                                if let Some(from) = from(&event) {
                                    to_top(&from);
                                }
                            }
                        }
                    >
                        {text}
                    </a>
                }
                .into_any()
            } else {
                let instead = kept(if steps.get_untracked() { "page" } else { "size" });
                view! { <span class="pager-step off" aria-hidden="true" data-keep=kept(what) data-keep-else=instead>{text}</span> }.into_any()
            })
        }
    };
    // The page it is on, which can be typed in: going there on Enter, or when the focus leaves
    // it for anything but a link or a control that goes somewhere, which drops it. One that is
    // not a page, or is the page it is on, puts the page back in the box.
    let jump = {
        let (key, kept) = (key.to_string(), kept.clone());
        move || {
            if !steps.get() {
                return None;
            }
            let key = key.clone();
            let commit = move |input: &web_sys::HtmlInputElement| {
                let Some(pages) = pages.try_get_untracked() else { return };
                let now = sift::page_number(&ui::location_hash(), &key).clamp(1, pages);
                match rules::page_typed(&input.value(), now, pages) {
                    Some(wanted) => {
                        flash::quiet();
                        to_top(input);
                        ui::go_to(&sift::page_href(&here.try_get_untracked().unwrap_or_else(ui::location_hash), &key, wanted), ui::in_open_dialog(input.unchecked_ref()));
                    }
                    None => input.set_value(&now.to_string()),
                }
            };
            let entered = commit.clone();
            let keyed = move |event: leptos::ev::KeyboardEvent| {
                let Some(input) = event.target().and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok()) else { return };
                match event.key().as_str() {
                    "Enter" => {
                        event.prevent_default();
                        entered(&input);
                    }
                    "Escape" => input.set_value(&page.get_untracked().to_string()),
                    _ => {}
                }
            };
            let left = move |event: leptos::ev::FocusEvent| {
                let Some(input) = event.target().and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok()) else { return };
                // A link, or a control that goes somewhere, is where the reader goes, and what
                // was typed is not.
                let to_navigating = event
                    .related_target()
                    .and_then(|to| to.dyn_into::<web_sys::Element>().ok())
                    .is_some_and(|to| to.closest("a[href], [data-navigates]").ok().flatten().is_some());
                // Told once the focus has settled, as a box taken off the page, or in a dialog
                // that closed, may say it lost it first.
                let commit = commit.clone();
                set_timeout(
                    move || {
                        let on_page = !ui::in_closed_dialog(&input);
                        let still = document().active_element().is_some_and(|active| active.is_same_node(Some(&input)));
                        match rules::page_box_left(on_page, document().has_focus().unwrap_or(false), still, to_navigating) {
                            rules::Left::Goes => commit(&input),
                            rules::Left::Drops => {
                                if let Some(page) = page.try_get_untracked() {
                                    input.set_value(&page.to_string());
                                }
                            }
                            rules::Left::Stays => {}
                        }
                    },
                    std::time::Duration::ZERO,
                );
            };
            Some(view! {
                <span class="pager-jump">
                    "page "
                    <input type="number" min="1" max=move || pages.get().to_string() prop:value=move || page.get().to_string() aria-label="Page" data-keep=kept("page") on:keydown=keyed on:blur=left />
                    {move || format!(" of {}", pages.get())}
                </span>
            })
        }
    };
    // How many rows a page shows, which the reader can choose. The page they go to has the
    // first row of the one they were on.
    let choose = {
        let key = key.to_string();
        move |event: leptos::ev::Event| {
            let Some(select) = event.target().and_then(|target| target.dyn_into::<web_sys::HtmlSelectElement>().ok()) else { return };
            let chosen = if select.value() == ALL { ALL_ROWS } else { select.value().parse().unwrap_or(sift::PAGE_SIZE) };
            keep(&key, chosen);
            flash::quiet();
            let at = paging.get_untracked().resized(chosen);
            size.set(chosen);
            ui::replace_hash(&sift::page_href(&ui::location_hash(), &key, at));
        }
    };
    let options = PAGE_SIZES
        .iter()
        .map(|choice| (choice.to_string(), *choice))
        .chain(std::iter::once((ALL.to_string(), ALL_ROWS)))
        .map(|(value, choice)| view! { <option value=value.clone() prop:selected=move || paging.get().size == choice>{value.clone()}</option> })
        .collect_view();
    // On one page, or all of them, how many are shown, and how many in all when filters leave
    // fewer. The size says "all" when that is chosen.
    let every = move || {
        let (paging, total) = (paging.get(), total.get());
        (!steps.get()).then(|| if total > paging.count { format!("{} of {total}", paging.count) } else { paging.count.to_string() })
    };
    view! {
        <nav class=if bottom { "pager bottom" } else { "pager top" } aria-label=called(name, bottom)>
            <span class="pager-end">
                {step(|_, _| 1, "«", "First page", "first", |page, _| page > 1)}
                {step(|page, _| page.saturating_sub(1), "‹", "Previous page", "previous", |page, _| page > 1)}
            </span>
            <span class="pager-said">
                <span>"Showing " {jump} {every}</span>
                <span class="pager-size"><select aria-label="Items per page" data-keep=kept("size") data-navigates="" on:change=choose>{options}</select> " items per page"</span>
            </span>
            <span class="pager-end right">
                {step(|page, _| page + 1, "›", "Next page", "next", |page, pages| page < pages)}
                {step(|_, pages| pages, "»", "Last page", "last", |page, pages| page < pages)}
            </span>
        </nav>
    }
    .into_any()
}

/// The bars of a paged table, as `bar`, while where it is in its pages has one: while there is
/// more than one page, or more rows than the smallest page has, and any rows. The bar is drawn
/// again only as that changes.
pub fn bars(key: &str, name: &str, paging: Memo<Option<Paging>>, total: Signal<usize>, here: Signal<String>, bottom: bool, size: ArcRwSignal<usize>) -> impl IntoView + use<> {
    let barred = Memo::new(move |_| paging.get().is_some_and(|paging| paging.barred() && paging.count > 0));
    let (key, name) = (key.to_string(), name.to_string());
    move || {
        barred.get().then(|| {
            let paging = Signal::derive(move || paging.get().unwrap_or(Paging::of(0, sift::PAGE_SIZE, 1)));
            bar(&key, &name, paging, total, here, bottom, size.clone())
        })
    }
}

/// The page a list the core pages itself under `key` is on, as the URL says, worked out again
/// only when that changes, and not once the page is left (`sifted::page_hash`). While its
/// filters, as `pairs`, are not yet what the URL says, it is on its first page, which they are
/// about to be put in it with (`ui::keep_in_url`), so that the page left is not shown for them.
pub fn page_of(key: &'static str, pairs: impl Fn() -> Vec<(&'static str, String)> + Send + Sync + 'static) -> Memo<usize> {
    let hash = sifted::page_hash();
    Memo::new(move |_| rules::page_after(&hash.get(), key, &pairs()))
}

/// Where a list the core pages itself under `key` is, of `count` rows, on `page` as the URL
/// says, with the chosen size.
pub fn paging(key: &str, count: usize, page: usize) -> Paging {
    Paging::of(count, size(key, None).get(), page)
}

/// A bar of a list the core pages itself under `key`, which follows the page, the size and
/// how many rows there are. `count` is how many rows the filters leave, and `total` how many
/// there are.
pub fn live_bar(key: &'static str, page: Memo<usize>, count: impl Fn() -> usize + Send + Sync + 'static, total: impl Fn() -> usize + Send + Sync + 'static, bottom: bool) -> impl IntoView {
    let here = sifted::links(sifted::page_hash());
    let paging = Memo::new(move |_| Some(paging(key, count(), page.get())));
    bars(key, key, paging, Signal::derive(total), here.into(), bottom, size(key, None))
}
