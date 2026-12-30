//! Renders what plugins ask to be shown: a `View`, with the site's own components.

use super::controls::{self, send_with};
use super::ui;
use crate::chart::{self, Point};
use super::flash::{self, flash};
use super::plugin;
use crate::sift::{self, Paging, Sieve};
use crate::view::{Bars, Head};
use crate::view::{Cell, Dot, Fold, Grid, GridCell, Icon, Link, LinkLook, Marked, Node, Rate, State, Status, Tab, Table, TableLook, Tone, View, Week, Went, When, data_href, filled, safe_href};
use leptos::prelude::*;
use std::cell::RefCell;
use std::collections::BTreeSet;


thread_local! {
    /// The keys of the folds that are open on this page.
    static OPEN: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
    /// Whether a fold sync is already scheduled for this draw.
    static SYNCING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Counts the folds drawn without a key, to give each a key of its own.
    static UNKEYED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Forgets which folds were open, and why a download had no file.
/// Called when the page is left.
pub fn left_page() {
    OPEN.with_borrow_mut(BTreeSet::clear);
    super::sifted::left_page();
    super::download::left_page();
}

/// A value worked out from fetched data, for the parts of a page to read. It counts as
/// changed each time it is worked out, which is each time something it read changed. Use it
/// for a value that is large to compare, such as a report: comparing two reports costs more
/// than working out again the small views that read them, and those are compared.
pub fn derived<T: Send + Sync + 'static>(of: impl Fn() -> T + Send + Sync + 'static) -> Memo<T> {
    Memo::new_with_compare(move |_| of(), |_, _| true)
}

/// Renders one node.
pub fn one(of: Node) -> AnyView {
    node(of)
}

pub fn view(view: View) -> AnyView {
    view.into_iter().map(node).collect_view().into_any()
}

/// Renders what `of` returns, and asks it again when what it read changes. A node is drawn
/// again only when the node at its place in the view changes. The rest keep their state: a
/// flash is not cut short.
pub fn live(of: impl Fn() -> View + Send + Sync + 'static) -> AnyView {
    live_of(Box::new(of))
}

/// `live`, compiled once for every caller and not once for each.
fn live_of(of: Box<dyn Fn() -> View + Send + Sync>) -> AnyView {
    each(Memo::new(move |_| of())).into_any()
}

/// Renders a view that changes. Each place in the view is drawn on its own, and is kept when
/// places are added or removed after it. A row of controls is kept by its place among the rows
/// of controls, and stays as what it says changes, so that what the reader is typing in it stays
/// when a line is added before it. One in a section, or in anything else, is drawn with it.
pub fn each(all: Memo<View>) -> impl IntoView {
    let places = Memo::new(move |_| {
        let (mut rows, mut others) = (0.., 0..);
        all.with(|all| all.iter().filter_map(|node| if filters(node) { rows.next().map(|at| (true, at)) } else { others.next().map(|at| (false, at)) }).collect::<Vec<(bool, usize)>>())
    });
    view! {
        <For
            each=move || places.get()
            key=|place| *place
            children=move |(row, at)| {
                let one = Memo::new(move |_| all.with(|all| all.iter().filter(|node| filters(node) == row).nth(at).cloned()));
                if !row {
                    return (move || one.get().map(node)).into_any();
                }
                controls::row(Memo::new(move |_| one.with(|one| match one {
                    Some(Node::Filters { controls, query }) => (controls.clone(), query.clone()),
                    _ => Default::default(),
                })))
            }
        />
    }
}

fn filters(node: &Node) -> bool {
    matches!(node, Node::Filters { .. })
}

/// Opens and closes the folds on the page to match what is remembered of them. Leptos does
/// not render the `open` attribute, because the user changes it too. Leptos reuses an element
/// for another fold, and would then not know that the user had opened it.
fn sync_folds() {
    use wasm_bindgen::JsCast;
    let Ok(folds) = document().query_selector_all("details[data-fold]") else { return };
    for at in 0..folds.length() {
        let Some(fold) = folds.item(at).and_then(|fold| fold.dyn_into::<web_sys::Element>().ok()) else { continue };
        let open = fold.get_attribute("data-fold").is_some_and(|key| OPEN.with_borrow(|open| open.contains(&key)));
        if open != fold.has_attribute("open") {
            let _ = if open { fold.set_attribute("open", "") } else { fold.remove_attribute("open") };
        }
    }
}

fn dot(dot: Dot) -> AnyView {
    let class = match dot.went {
        Went::Passed => "run ok",
        Went::Failed => "run bad",
        Went::Cancelled => "run cancelled",
        Went::Pending => "run pending",
        Went::Other => "run other",
        Went::None => "run none",
    };
    match dot.href.filter(|href| linked(href)) {
        Some(href) => view! { <a class=class href=href title=dot.title></a> }.into_any(),
        None => view! { <span class=class title=dot.title></span> }.into_any(),
    }
}

pub(super) fn icon(icon: Icon) -> impl IntoView {
    let paths = icon.paths.into_iter().map(|d| view! { <path fill="currentColor" d=d></path> }).collect_view();
    view! {
        <span class="icon">
            <svg viewBox=icon.view_box width=icon.width.to_string() height=icon.height.to_string() aria-hidden="true">{paths}</svg>
        </span>
    }
}

/// Whether the core makes a link to this: if it is safe, or is to the site's own data, which
/// the site's configuration may put at another address.
fn linked(href: &str) -> bool {
    safe_href(href) || data_href(href, &super::files::data(""))
}

/// The CSS class that colours a column heading by the column's state.
pub(super) fn hued(state: Option<State>) -> &'static str {
    match state {
        Some(State::Good) => "passed",
        Some(State::Bad) => "failed",
        Some(State::Warn) => "cancelled",
        Some(State::Quiet) | None => "",
    }
}

/// The heading's text, as a link if the heading has an href.
pub(super) fn head_text(head: &Head) -> AnyView {
    let Some(drawn) = &head.icon else {
        return match &head.href {
            Some(href) => link(Link { href: Some(href.clone()), text: head.text.clone(), ..Link::default() }),
            None => head.text.clone().into_any(),
        };
    };
    let drawn = view! { {icon(drawn.clone())}<span class="visually-hidden">{head.text.clone()}</span> };
    match head.href.as_deref().filter(|href| linked(href)) {
        Some(href) => view! { <a href=href.to_string()>{drawn}</a> }.into_any(),
        None => drawn.into_any(),
    }
}

/// The heading's hover text: its title, or its text when an icon is drawn in its place.
pub(super) fn head_title(head: &Head) -> Option<String> {
    head.title.clone().or_else(|| head.icon.as_ref().map(|_| head.text.clone()))
}

fn link(link: Link) -> AnyView {
    let class = match link.look {
        LinkLook::Pill => Some("log"),
        LinkLook::Action => Some("action"),
        LinkLook::Beside => Some("beside"),
        LinkLook::Id => Some("link-id"),
        LinkLook::Quiet => Some("link-quiet"),
        LinkLook::Plain | LinkLook::Code => None,
    };
    // The core does not link there. A pill is only a link, so nothing is drawn for it. An id
    // or a quiet link keeps its look, which is only of its text. Other links are drawn as
    // their text.
    if link.href.as_ref().is_some_and(|href| !linked(href)) {
        return match link.look {
            LinkLook::Pill => ().into_any(),
            LinkLook::Id | LinkLook::Quiet => view! { <span class=class>{link.text}</span> }.into_any(),
            _ => link.text.into_any(),
        };
    }
    let mark = match (link.look, link.mark) {
        (LinkLook::Action, _) => Some(ui::icon(ui::PLAY_ICON)),
        (_, Some(Marked::Pull)) => Some(ui::icon(ui::PULL_ICON)),
        (_, Some(Marked::Issue)) => Some(ui::icon(ui::ISSUE_ICON)),
        (_, Some(Marked::Forge)) => Some(ui::icon(crate::model::forge().mark())),
        _ => None,
    };
    let text = if link.look == LinkLook::Code { view! { <code>{link.text}</code> }.into_any() } else { link.text.into_any() };
    if let Some(why) = link.locked {
        let class = format!("{} locked", class.unwrap_or_default());
        return view! { <span class=class role="link" aria-disabled="true" title=why>{mark}{link.icon.map(icon)}{text}</span> }.into_any();
    }
    if let Some(word) = link.asks {
        let pressed = move |event: web_sys::MouseEvent| super::dialog::ask(&event, &word);
        return view! { <button type="button" class="action" title=link.title on:click=pressed>{mark}{link.icon.map(icon)}{text}</button> }.into_any();
    }
    // A short link beside another says only what it is, so a screen reader gets its title.
    let label = (link.look == LinkLook::Beside).then(|| link.title.clone()).flatten();
    let Some(act) = link.act else {
        // One that is drawn as a button is pressed as one.
        if link.look == LinkLook::Action {
            return view! { <a class=class href=link.href title=link.title on:keydown=super::sifted::space_presses>{mark}{link.icon.map(icon)}{text}</a> }.into_any();
        }
        return view! { <a class=class href=link.href title=link.title aria-label=label>{mark}{link.icon.map(icon)}{text}</a> }.into_any();
    };
    // The reader follows the link in this tab, or with the middle button in a new one. The
    // right button only opens a menu.
    let again = act.clone();
    view! {
        <a
            class=class
            href=link.href
            title=link.title
            aria-label=label
            on:click=move |_| plugin::send(&act.name, &act.args)
            on:auxclick=move |event: web_sys::MouseEvent| {
                if event.button() == 1 {
                    plugin::send(&again.name, &again.args);
                }
            }
        >
            {mark}
            {link.icon.map(icon)}
            {text}
        </a>
    }
    .into_any()
}

/// The words of a name that can be classes: lowercase letters, digits and `-`.
pub(super) fn names(name: &str) -> String {
    let word = |word: &&str| !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    name.split(' ').filter(word).collect::<Vec<_>>().join(" ")
}

/// Classes, without those that are empty.
pub(super) fn classes(of: &[&str]) -> Option<String> {
    let classes = of.iter().filter(|class| !class.is_empty()).copied().collect::<Vec<_>>().join(" ");
    (!classes.is_empty()).then_some(classes)
}

/// The points, without any link that could run script.
fn safe(points: Vec<Point>) -> Vec<Point> {
    points.into_iter().map(|point| Point { href: point.href.filter(|href| safe_href(href)), ..point }).collect()
}

fn tone(base: &'static str, tone: Tone) -> String {
    match tone {
        Tone::Plain => base.to_string(),
        Tone::Failed => format!("{base} failed").trim_start().to_string(),
        Tone::Problem => format!("{base} problem").trim_start().to_string(),
        Tone::Nothing => format!("{base} nothing").trim_start().to_string(),
        Tone::Aside => format!("{base} aside").trim_start().to_string(),
    }
}

/// A cell, in a column with this name.
fn cell(cell: Cell, name: &str) -> AnyView {
    match cell {
        Cell::Of(of) => view! { <td class=classes(&[name])>{view(of)}</td> }.into_any(),
        Cell::Name(text) => view! { <th scope="row" class=classes(&[name])>{text}</th> }.into_any(),
        Cell::Head(of) => view! { <th scope="row" class=classes(&[name])>{view(of)}</th> }.into_any(),
        Cell::Muted(text) => view! { <td class=classes(&[name, "muted"])>{text}</td> }.into_any(),
        Cell::Rate { text, rate, title } => {
            // The title is said on hover of the text, and after it to a screen reader, which
            // then reads it once. It is not copied with the text.
            let said = title.filter(|title| !title.trim().is_empty()).map(|title| {
                view! { <span title=title.clone()>{text.clone()}</span><span class="visually-hidden rate-said">{format!(": {title}")}</span> }.into_any()
            });
            view! { <td class=classes(&[name, "cell", rated(rate)])>{said.unwrap_or_else(|| text.into_any())}</td> }.into_any()
        }
        Cell::Count { text, shade: None, .. } => view! { <td class=classes(&[name, "count"])>{text}</td> }.into_any(),
        Cell::Count { text, shade: Some(shade), value, most } => ui::shaded(shade, text, value, most).into_any(),
        Cell::Said { of, title, step, head } => {
            let step = step.map(|step| format!("step-{}", step.min(3))).unwrap_or_default();
            let class = classes(&[name, &step]);
            if head {
                view! { <th scope="row" class=class title=title>{view(of)}</th> }.into_any()
            } else {
                view! { <td class=class title=title>{view(of)}</td> }.into_any()
            }
        }
    }
}

fn table(table: Table) -> AnyView {
    if let Some(sieve) = Sieve::new(&table) {
        return super::sifted::table(table, sieve);
    }
    // A key that cannot be in the query is not a paging key: the table is drawn whole.
    let Some(key) = table.paged.clone().filter(|key| sift::named(key)) else { return rows(table, usize::MAX) };
    let count = table.rows.len();
    let size = super::pager::size(&key, table.per_page);
    // Drawn again only as its page or its size changes, and not once the page is left.
    let hash = super::sifted::page_hash();
    let page = {
        let key = key.clone();
        Memo::new(move |_| sift::page_number(&hash.get(), &key))
    };
    let here = super::sifted::links(hash);
    // A table without `sift` has its bar below it, unless it says.
    let top = table.bars == Bars::Both;
    let paging = {
        let size = size.clone();
        Memo::new(move |_| Some(Paging::of(count, size.get(), page.get())))
    };
    let name = if table.name.trim().is_empty() { key.clone() } else { table.name.clone() };
    let bar = |bottom: bool| super::pager::bars(&key, &name, paging, Signal::stored(count), here.into(), bottom, size.clone());
    let rows = move || paging.get().map(|paging| rows_from(table.clone(), paging.start(), paging.shown()));
    view! { {top.then(|| bar(false))} {rows} {bar(true)} }.into_any()
}

/// How many of a list are shown, and buttons to show more of them. `show` takes how many to
/// show, or `None` for all of them, however many there come to be.
pub(super) fn more(shown: usize, count: usize, step: usize, show: impl Fn(Option<usize>) + Clone + 'static) -> AnyView {
    let showing = shown.min(count);
    let left = count - showing;
    // A step of none would be a button that does nothing.
    let step = step.max(1);
    let all = show.clone();
    view! {
        <p class="more">
            <span class="muted">{format!("{showing} of {count}")}</span>
            {(left > 0).then(|| view! {
                <button on:click=move |_| show(Some(showing.saturating_add(step).min(count)))>{format!("{} more", left.min(step))}</button>
                <button on:click=move |_| all(None)>"All"</button>
            })}
        </p>
    }
    .into_any()
}

pub(super) fn looked(look: TableLook) -> &'static str {
    match look {
        TableLook::Plain | TableLook::Wide => "list",
        TableLook::Trends => "list trends",
        TableLook::Events => "list occurrences",
        TableLook::Spans => "list shifts",
    }
}

/// A table whose rows are each worked out on their own. `shell` gives the table's look,
/// name and headings. `keys` says which rows there are, in order. `row` gives the cells of
/// one. A row's cells are worked out and drawn again only when something they read changes.
/// Use this for a table of many rows that each wait on something of their own, such as a
/// fetch for each row: as one view, every row would be worked out again each time one of
/// them changed.
///
/// `flashes` says whether a row flashes, as `Some` of a number. The row flashes when it is
/// first drawn with `Some`, and again each time the number changes. Its cells changing does
/// not start or stop a flash. A key given twice is drawn once.
pub fn live_rows(
    shell: Table,
    keys: impl Fn() -> Vec<String> + Send + Sync + 'static,
    row: impl Fn(&str) -> Option<Vec<Cell>> + Clone + Send + Sync + 'static,
    flashes: impl Fn(&str) -> Option<u32> + Clone + Send + Sync + 'static,
) -> impl IntoView {
    let keys = move || {
        let mut seen = std::collections::HashSet::new();
        keys().into_iter().filter(|key| seen.insert(key.clone())).collect::<Vec<_>>()
    };
    let columns: std::sync::Arc<Vec<String>> = std::sync::Arc::new(shell.head.iter().map(|head| names(&head.name)).collect());
    let head = shell.head.iter().zip(columns.iter()).map(|(head, name)| heading(head, name)).collect_view();
    view! {
        <table class=classes(&[looked(shell.look), &names(&shell.name)])>
            <thead><tr>{head}</tr></thead>
            <tbody>
                <For
                    each=keys
                    key=|key| key.clone()
                    children=move |key| {
                        let (row, flashes, columns) = (row.clone(), flashes.clone(), columns.clone());
                        let of = key.clone();
                        let cells = Memo::new(move |_| row(&of));
                        let flashing = Memo::new(move |_| flashes(&key));
                        // The row itself is drawn again only to flash, so that its cells
                        // changing does not cut a flash short.
                        move || {
                            let columns = columns.clone();
                            let drawn = move || {
                                let cells = cells.get().unwrap_or_default();
                                cells.into_iter().enumerate().map(|(at, of)| cell(of, columns.get(at).map_or("", String::as_str))).collect_view()
                            };
                            view! { <tr use:flash=flashing.get().is_some()>{drawn}</tr> }
                        }
                    }
                />
            </tbody>
        </table>
    }
}

/// A table, of its first rows.
pub(super) fn rows(table: Table, shown: usize) -> AnyView {
    rows_from(table, 0, shown)
}

/// A table, of `shown` of its rows from the one at `start`.
fn rows_from(table: Table, start: usize, shown: usize) -> AnyView {
    let look = looked(table.look);
    // The rows are noted even when there are none, so that the first to come flashes. A row
    // is noted only as it is shown, so that one on another page that changes is told from how
    // it was when it was last shown.
    let end = start.saturating_add(shown);
    let changed = table
        .flash
        .as_ref()
        .map(|key| flash::rows_shown(&flash::on_page(key), table.keys.iter().enumerate().map(|(at, (key, print))| (key.clone(), *print, (start..end).contains(&at)))))
        .unwrap_or_default();
    if let (true, Some(empty)) = (table.rows.is_empty(), &table.empty) {
        return view! { <p class="note">{empty.clone()}</p> }.into_any();
    }
    let columns: Vec<String> = table.head.iter().map(|head| names(&head.name)).collect();
    let head = table.head.iter().zip(&columns).map(|(head, name)| heading(head, name)).collect_view();
    let order: Vec<usize> = (start.min(table.rows.len())..table.rows.len()).collect();
    let headed = !columns.is_empty();
    let drawn = view! {
        <table class=classes(&[look, &names(&table.name)])>
            {headed.then(|| view! { <thead><tr>{head}</tr></thead> })}
            <tbody>{trs(&table, &order, shown, &changed, &columns)}</tbody>
        </table>
    };
    if table.look == TableLook::Wide { view! { <div class="scroll">{drawn}</div> }.into_any() } else { drawn.into_any() }
}

/// The heading cell of a column, coloured by the column's state.
pub(super) fn heading(head: &Head, name: &str) -> AnyView {
    view! { <th scope="col" class=classes(&[name, if head.number { "num" } else { "" }, hued(head.state)]) title=head_title(head)>{head_text(head)}</th> }.into_any()
}

/// The first `shown` rows of a table, by their places in `order`. `changed` are the keys of
/// those that flash, and `columns` the names of the columns.
pub(super) fn trs(table: &Table, order: &[usize], shown: usize, changed: &BTreeSet<String>, columns: &[String]) -> AnyView {
    order
        .iter()
        .take(shown)
        .filter_map(|at| Some((table.rows.get(*at)?.clone(), sift::marks(table, *at))))
        .map(|(row, marks)| {
            let flashes = marks.key.as_ref().is_some_and(|key| changed.contains(key));
            let cells = row.into_iter().enumerate().map(|(column, of)| cell(of, columns.get(column).map_or("", String::as_str))).collect_view();
            let pick = marks.pick;
            let class = match (marks.current, &pick, marks.picked) {
                (true, ..) => Some("now"),
                (_, Some(_), true) => Some("pick picked"),
                (_, Some(_), false) => Some("pick"),
                _ => marks.faded.then_some("quiet"),
            };
            let title = pick.as_ref().and(table.pick_title.clone());
            // Only a row that can be picked listens for a click.
            match pick {
                Some(pick) => view! { <tr class=class title=title on:click=move |_| plugin::send(&pick.name, &pick.args) use:flash=flashes>{cells}</tr> }.into_any(),
                None => view! { <tr class=class title=title use:flash=flashes>{cells}</tr> }.into_any(),
            }
        })
        .collect_view()
        .into_any()
}

fn fold(fold: Fold) -> AnyView {
    // A fold without a key gets one that no other draw has, so it starts closed even when
    // Leptos reuses an open element for it. It starts with a space, which no plugin's key does.
    let key = fold.key.unwrap_or_else(|| format!(" {}", UNKEYED.replace(UNKEYED.get() + 1)));
    // Sync once, after everything in this draw is on the page.
    if !SYNCING.replace(true) {
        wasm_bindgen_futures::spawn_local(async {
            SYNCING.set(false);
            sync_folds();
        });
    }
    let named = key.clone();
    let key = Some(key);
    let toggled = move |event: leptos::ev::Event| {
        use wasm_bindgen::JsCast;
        let now = event.target().and_then(|target| target.dyn_into::<web_sys::Element>().ok()).is_some_and(|details| details.has_attribute("open"));
        if let Some(key) = &key {
            OPEN.with_borrow_mut(|open| if now { open.insert(key.clone()); } else { open.remove(key); });
        }
    };
    let items = fold
        .items
        .into_iter()
        .map(|item| {
            let lines = item.lines.into_iter().map(|line| view! { <div class="muted">{line}</div> }).collect_view();
            view! {
                <li>
                    <div class="failed-test">{view(item.head)}</div>
                    {lines}
                    {item.message.map(|message| view! { <div class="message">{message}</div> })}
                </li>
            }
        })
        .collect_view();
    let more = fold.more.map(|more| view! { <li class="muted">{more}</li> });
    view! {
        <details class="failed-tests" data-fold=named on:toggle=toggled>
            <summary class=(fold.tone == Tone::Failed).then_some("tests-failed")>{fold.summary}</summary>
            <ul class="tests">{items}{more}</ul>
        </details>
    }
    .into_any()
}

/// What follows a tab's text: its count, which flashes when it changes, and its state in
/// words for readers who do not see colour. Only the count flashes, because a chip's colour
/// already says how it is going.
pub(super) fn counted(count: Option<String>, said: Option<String>, key: Option<String>) -> (Option<impl IntoView>, Option<impl IntoView>) {
    let count = count.map(|count| {
        let changed = key.as_ref().is_some_and(|key| flash::value(&flash::on_page(key), &count));
        view! { " (" <span use:flash=changed>{count}</span> ")" }
    });
    (count, said.map(|said| view! { <span class="visually-hidden">{format!(": {said}")}</span> }))
}

/// The class that outlines a chip in the colour of a state.
pub(super) fn shade(state: Option<State>) -> &'static str {
    match state {
        Some(State::Good) => "rate-100",
        Some(State::Warn) => "rate-80",
        Some(State::Bad) => "rate-0",
        Some(State::Quiet) | None => "",
    }
}

/// Tabs as a row of chips, each outlined in the colour of how what it leads to is going.
fn chips(tabs: Vec<Tab>) -> AnyView {
    let chips = tabs
        .into_iter()
        .map(|tab| {
            let class = classes(&["tab", shade(tab.state), if tab.current { "current" } else { "" }]);
            let (count, said) = counted(tab.count, tab.said, tab.flash);
            view! {
                <a class=class href=Some(tab.href).filter(|href| safe_href(href)) title=tab.title aria-current=tab.current.then_some("page")>
                    {tab.text}
                    {count}
                    {said}
                </a>
            }
        })
        .collect_view();
    view! { <nav class="tabs">{chips}</nav> }.into_any()
}

fn rated(rate: Rate) -> &'static str {
    match rate {
        Rate::All => "all",
        Rate::None => "rate-none",
        Rate::Low => "rate-0",
        Rate::Fair => "rate-80",
        Rate::Good => "rate-90",
        Rate::Full => "rate-100",
    }
}

/// Tabs filled in the colour of each one's rate. A tab without a rate is for all of them.
fn rates(tabs: Vec<Tab>) -> AnyView {
    let tabs = tabs
        .into_iter()
        .map(|tab| {
            let class = classes(&["tab", rated(tab.rate.unwrap_or(Rate::All)), if tab.current { "current" } else { "" }]);
            let (count, said) = counted(tab.count, tab.said, tab.flash);
            view! {
                <a class=class title=tab.title href=Some(tab.href).filter(|href| safe_href(href)) aria-current=tab.current.then_some("page")>
                    {tab.text}
                    {count}
                    {said}
                </a>
            }
        })
        .collect_view();
    view! { <nav class="tabs">{tabs}</nav> }.into_any()
}

fn grid(grid: Grid) -> AnyView {
    // A new row flashes in each of its cells too, because each has its own background.
    let key = grid.flash.as_ref().map(|key| flash::on_page(key));
    let new = key.as_ref().map(|key| flash::rows(key, grid.rows.iter().map(|row| (row.name.as_str(), 0)))).unwrap_or_default();
    let changed = |row: &str, at: &str, cell: &GridCell| {
        // A dot has no text, so it flashes when what it shows changes, or else its title.
        let says = match (cell.text.trim().is_empty(), &cell.shows) {
            (true, Some(shows)) => shows,
            (true, None) => &cell.title,
            (false, _) => &cell.text,
        };
        key.as_ref().is_some_and(|key| flash::value(&format!("{key} {row} {at}"), says)) || new.contains(row)
    };
    let (current, dots) = (grid.current, grid.dots);
    let head = grid
        .head
        .into_iter()
        .enumerate()
        .map(|(at, (text, href))| {
            let class = (current == Some(at)).then_some("selected");
            match href.filter(|href| safe_href(href)) {
                Some(href) => view! { <th class=class><a href=href>{text}</a></th> }.into_any(),
                None => view! { <th class=class>{text}</th> }.into_any(),
            }
        })
        .collect_view();
    let rows = grid
        .rows
        .into_iter()
        .map(|row| {
            let cells = row
                .cells
                .iter()
                .enumerate()
                .map(|(at, cell)| {
                    let flashes = changed(&row.name, &at.to_string(), cell);
                    let class = classes(&["cell", if dots { "dot" } else { "" }, rated(cell.rate), if current == Some(at) { "selected" } else { "" }]);
                    match cell.href.clone().filter(|href| safe_href(href)) {
                        Some(href) => view! { <td class=class use:flash=flashes><a href=href title=cell.title.clone()>{if dots { " ".to_string() } else { cell.text.clone() }}</a></td> }.into_any(),
                        None => view! { <td class=class title=Some(cell.title.clone()).filter(|title| !title.is_empty()) use:flash=flashes>{cell.text.clone()}</td> }.into_any(),
                    }
                })
                .collect_view();
            let flashes = changed(&row.name, "total", &row.total);
            let name = match row.href.filter(|href| safe_href(href)) {
                Some(href) => view! { <a href=href>{row.name.clone()}</a> }.into_any(),
                None => row.name.clone().into_any(),
            };
            view! {
                <tr use:flash=new.contains(&row.name)>
                    <th class="branch">{name}</th>
                    {cells}
                    <td class=classes(&["cell", "total", rated(row.total.rate)]) title=row.total.title use:flash=flashes>{row.total.text}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <table class=if dots { "year month-grid" } else { "year" }>
            <thead><tr><th></th>{head}<th>{grid.total}</th></tr></thead>
            <tbody>{rows}</tbody>
        </table>
    }
    .into_any()
}

fn days(days: Vec<Tab>, months: bool) -> AnyView {
    let days = days
        .into_iter()
        .map(|day| {
            let class = classes(&["day", if months { "month" } else { "" }, rated(day.rate.unwrap_or_default()), if day.current { "selected" } else { "" }]);
            // The day shows how it went only by its colour, so it flashes when what it shows
            // changes, or else its title.
            let says = day.shows.as_deref().or(day.title.as_deref()).unwrap_or_default();
            let changed = day.flash.as_ref().is_some_and(|key| flash::value(&flash::on_page(key), says));
            // One that goes nowhere is not a link.
            match Some(day.href).filter(|href| !href.is_empty() && safe_href(href)) {
                Some(href) => view! { <a class=class href=href title=day.title use:flash=changed>{day.text}</a> }.into_any(),
                None => view! { <span class=class title=day.title use:flash=changed>{day.text}</span> }.into_any(),
            }
        })
        .collect_view();
    view! { <div class="days">{days}</div> }.into_any()
}

fn tabs(tabs: Vec<Tab>) -> AnyView {
    if tabs.iter().any(|tab| tab.rate.is_some()) {
        return rates(tabs);
    }
    if tabs.iter().any(|tab| tab.state.is_some()) {
        return chips(tabs);
    }
    let tabs = tabs
        .into_iter()
        .map(|tab| {
            let (count, said) = counted(tab.count, tab.said, tab.flash);
            view! {
                <a class=tab.current.then_some("current") href=Some(tab.href).filter(|href| safe_href(href)) title=tab.title aria-current=tab.current.then_some("page")>
                    {tab.text}
                    {count}
                    {said}
                </a>
            }
        })
        .collect_view();
    view! { <nav class="views tabs">{tabs}</nav> }.into_any()
}

fn status(status: Status) -> AnyView {
    let changed = status.flash.as_ref().is_some_and(|key| flash::value(key, &status.person));
    if status.person.is_empty() {
        return ().into_any();
    }
    let class = match status.state {
        None => "state",
        Some((State::Quiet, _)) => "state",
        Some((State::Good, _)) => "state clear",
        Some((State::Warn, _)) => "state soon",
        Some((State::Bad, _)) => "state overdue",
    };
    let said = status.state.map(|(_, said)| said);
    // The label with a capital, as a sentence starts.
    let mut label = status.label.chars();
    let named: String = label.next().into_iter().flat_map(char::to_uppercase).chain(label).collect();
    let title = said.as_ref().map(|said| format!("{named}: {said}"));
    view! {
        <a class="badge rate-none" href=Some(status.href).filter(|href| safe_href(href)) title=status.title use:flash=changed>
            <span class=class title=title>{status.label}</span>
            <span class="visually-hidden">{said.map(|said| format!(": {said}"))}</span>
            " " {ui::avatar(&status.person)} {status.person}
        </a>
    }
    .into_any()
}

/// The class that colours something by how it is going.
fn going(state: State) -> &'static str {
    match state {
        State::Good => "clear",
        State::Warn => "soon",
        State::Bad => "overdue",
        State::Quiet => "quiet",
    }
}

/// How far something is: a bar, filled as far as `percent`, then what is said of it. The bar
/// itself is not said, as the words are, or the percentage if there are none. That is rounded
/// down, so that 100% is all of it.
fn progress(text: String, percent: f64, state: State, title: Option<String>) -> AnyView {
    let bar = view! { <span class="bar" aria-hidden="true"><span style=format!("width: {percent:.1}%")></span></span> };
    let said = if text.trim().is_empty() {
        view! { <span class="visually-hidden">{format!("{:.0}%", percent.floor())}</span> }.into_any()
    } else {
        view! { <span class="text">{text}</span> }.into_any()
    };
    view! { <span class=format!("progress {}", going(state)) title=title>{bar}{said}</span> }.into_any()
}

/// A calendar: the names of the days, then each week with what lasts some of its days under
/// them.
fn calendar(weeks: Vec<Week>) -> AnyView {
    let weekdays = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"].map(|name| view! { <span>{name}</span> }).collect_view();
    let weeks = weeks
        .into_iter()
        .map(|week| {
            let days = week
                .days
                .into_iter()
                .take(7)
                .map(|day| {
                    let class = match (day.today, day.other) {
                        (true, _) => "date today",
                        (false, false) => "date",
                        (false, true) => "date other",
                    };
                    view! { <span class=class title=day.title>{day.text}</span> }
                })
                .collect_view();
            let spans = week
                .spans
                .into_iter()
                // Only what starts on a day of the week, and no more of it than is in the week.
                .filter(|span| (1..=7).contains(&span.from) && span.days > 0)
                .map(|span| {
                    let when = match span.when {
                        When::Past => " past",
                        When::Now => " now",
                        When::Coming => "",
                    };
                    let hue = span.hue.filter(|hue| (1..=8).contains(hue)).map(|hue| format!(" hue-{hue}")).unwrap_or_default();
                    let class = format!("shift{when}{}{hue}", if span.marked { " overridden" } else { "" });
                    let days = span.days.min(8 - span.from);
                    view! {
                        <span class=class style=format!("grid-column: {} / span {days}", span.from) title=span.title role="group" aria-label=span.said>
                            {view(span.of)}
                        </span>
                    }
                })
                .collect_view();
            view! { <div class="week">{days}{spans}</div> }
        })
        .collect_view();
    view! {
        <div class="calendar">
            <div class="week weekdays">{weekdays}</div>
            {weeks}
        </div>
    }
    .into_any()
}

fn node(node: Node) -> AnyView {
    match node {
        Node::Text(text) => text.into_any(),
        Node::Muted(text) => view! { <span class="muted">{text}</span> }.into_any(),
        // A colour is used only if it is six hex digits, so it cannot be anything else in the
        // style. It is written on in dark or light, whichever can be read on it.
        Node::Tag { text, title, color } => {
            let style = color.and_then(|color| Some(format!("--tag: #{color}; --tag-ink: {}", crate::labels::ink(&color)?)));
            let hued = style.is_some();
            view! { <span class="tag" class:hued=hued style=style title=title>{text}</span> }.into_any()
        }
        Node::Message(message) => view! { <div class="message">{message}</div> }.into_any(),
        Node::Link(of) => link(of),
        Node::Commit { href, sha } if !href.is_empty() && safe_href(&href) => ui::sha_link(href, &sha).into_any(),
        Node::Commit { sha, .. } => sha.chars().take(10).collect::<String>().into_any(),
        Node::Run { href } if !href.is_empty() && safe_href(&href) => ui::run_link(href).into_any(),
        Node::Run { .. } => ().into_any(),
        Node::Person(login) => ui::person(&login),
        Node::Strong(text) => view! { <strong>{text}</strong> }.into_any(),
        // A `<strong>` holds only what is in a line, so bold blocks are in a `<div>`.
        Node::Bold(of) if of.iter().all(Node::is_inline) => view! { <strong class="bold">{view(of)}</strong> }.into_any(),
        Node::Bold(of) => view! { <div class="bold">{view(of)}</div> }.into_any(),
        Node::Mark { state, why } => {
            let class = format!("mark {}", going(state));
            view! { <span class=class title=why.clone()></span><span class="visually-hidden">{format!("{why}: ")}</span> }.into_any()
        }
        Node::Said { text, title, state } => view! { <span class=format!("said {}", going(state)) title=title>{text}</span> }.into_any(),
        Node::Progress { text, value, most, state, title } => progress(text, filled(value, most), state, title),
        Node::Days(of) => days(of, false),
        Node::Months(of) => days(of, true),
        Node::Grid(of) => grid(of),
        Node::Rate { text, rate, flash: key } => {
            let changed = key.is_some_and(|key| flash::value(&flash::on_page(&key), &text));
            view! { <span class=format!("badge {}", rated(rate)) use:flash=changed>{text}</span> }.into_any()
        }
        Node::Dots(dots) => dots.into_iter().map(dot).collect_view().into_any(),
        Node::Filters { controls, query } => controls::row(Memo::new(move |_| (controls.clone(), query.clone()))),
        // Without an action the buttons would do nothing, so all is said to be shown.
        Node::More { shown, of, step, act } => more(if act.is_none() { of } else { shown }, of, step, move |to| {
            if let Some(act) = &act {
                send_with(act, to.map_or(serde_json::Value::Null, Into::into));
            }
        }),
        // A line of tags alone, such as labels, is set out as one (`tags`).
        Node::Line(of) if !of.is_empty() && of.iter().all(|node| matches!(node, Node::Tag { .. })) => view! { <div class="tags">{view(of)}</div> }.into_any(),
        Node::Line(of) => view! { <div>{view(of)}</div> }.into_any(),
        Node::Fit(of) => view! { <span class="fit">{view(of)}</span> }.into_any(),
        Node::Section { name, of } => view! { <section class=names(&name)>{view(of)}</section> }.into_any(),
        Node::Badge(of) => view! { <span class="badge rate-100">{view(of)}</span> }.into_any(),
        Node::Headline(of) => view! { <p class="headline">{view(of)}</p> }.into_any(),
        Node::About(of) => view! { <p class="note">{view(of)}</p> }.into_any(),
        Node::Tabs(of) => tabs(of),
        Node::Status(of) => status(of),
        Node::Group(of) => view(of),
        Node::Title { text, code, literal } => {
            let literal = literal.filter(|literal| !literal.trim().is_empty()).map(|literal| view! { ": "<code class="literal">{literal}</code> });
            if code {
                view! { <h1 class="target"><code>{text}</code>{literal}</h1> }.into_any()
            } else {
                view! { <h1>{text}{literal}</h1> }.into_any()
            }
        }
        Node::Heading { text, tone: of, state, why, href } => {
            let class = tone("", of);
            // A square before the heading, coloured by how what it heads is going, and said, as
            // why or as what the state is.
            let square = state.map(|state| {
                let said = why.filter(|why| !why.trim().is_empty()).unwrap_or_else(|| state.words().to_string());
                view! { <span class=classes(&["status", hued(Some(state))]) title=said.clone()></span><span class="visually-hidden">{format!("{said}: ")}</span> }
            });
            let text = match href.filter(|href| safe_href(href)) {
                Some(href) => view! { <a href=href>{text}</a> }.into_any(),
                None => text.into_any(),
            };
            view! { <h2 class=(!class.is_empty()).then_some(class)>{square}{text}</h2> }.into_any()
        }
        Node::Note { text, tone: of } => view! { <p class=tone("note", of)>{text}</p> }.into_any(),
        Node::Fetching(what) => ui::fetching(what),
        Node::Table(of) => table(of),
        Node::Bars { name, points, most } => ui::svg("spark", chart::bars(&name, &safe(points), most)).into_any(),
        Node::Trend { name, points, labels, marks } => ui::svg("chart", chart::line(&name, &safe(points), &labels, &marks)).into_any(),
        Node::Columns { name, points, labels } => ui::svg("chart", chart::columns(&name, &safe(points), &labels)).into_any(),
        Node::Fold(of) => fold(of),
        Node::Steps { title, before, after } => {
            let safe = |step: Option<(String, String)>| step.filter(|(href, _)| safe_href(href));
            ui::title_bar(title, safe(before), safe(after)).into_any()
        }
        Node::Calendar(weeks) => calendar(weeks),
        Node::Download { text, title, act } => super::download::button(text, title, act),
        Node::Dialog { text, title, href, open, close, body, icon } => {
            let linked = |href: Option<String>| href.filter(|href| linked(href));
            super::dialog::dialog(super::dialog::Dialog { text, title, href: linked(href), open, close: linked(close), body, icon })
        }
    }
}
