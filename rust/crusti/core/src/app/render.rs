//! Renders what plugins ask to be shown: a `View`, with the site's own components.

use super::ui;
use crate::chart::{self, Point};
use super::flash::{self, flash};
use super::plugin;
use crate::view::{Cell, Fold, Icon, Link, LinkLook, Marked, Node, State, Status, Tab, Table, TableLook, Tone, View, data_href, safe_href};
use leptos::prelude::*;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

/// Draws a widget from the arguments its `Node::Widget` carries.
pub type Draw = fn(&serde_json::Value) -> AnyView;

thread_local! {
    /// The keys of the folds that are open on this page.
    static OPEN: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
    /// Whether a fold sync is already scheduled for this draw.
    static SYNCING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Counts the folds drawn without a key, to give each a key of its own.
    static UNKEYED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// How many rows of each paged table are shown on this page, by its key.
    static SHOWN: RefCell<HashMap<String, ArcRwSignal<usize>>> = RefCell::new(HashMap::new());
    /// The widgets plugins draw themselves, by name.
    static WIDGETS: RefCell<HashMap<&'static str, Draw>> = RefCell::new(HashMap::new());
}

/// Registers a widget. `plugin::register` calls this for each one a plugin lists, after
/// checking that its name starts with the plugin's. Panics if the name is taken.
pub fn widget(name: &'static str, draw: Draw) {
    WIDGETS.with_borrow_mut(|widgets| assert!(widgets.insert(name, draw).is_none(), "{name} is a widget already"));
}

/// Forgets which folds were open and how many rows were shown. Called when the page is left.
pub fn left_page() {
    OPEN.with_borrow_mut(BTreeSet::clear);
    SHOWN.with_borrow_mut(HashMap::clear);
}

/// How many rows are shown of what is paged under a key, while the page is shown. A widget
/// that pages its own rows uses this too, so that they survive it being drawn again.
pub fn shown(key: &str) -> ArcRwSignal<usize> {
    SHOWN.with_borrow_mut(|shown| shown.entry(key.to_string()).or_insert_with(|| ArcRwSignal::new(ui::PAGE)).clone())
}

pub fn view(view: View) -> AnyView {
    view.into_iter().map(node).collect_view().into_any()
}

/// Renders what `of` returns, and asks it again when what it read changes. A node is drawn
/// again only when the node at its place in the view changes. The rest keep their state: a
/// widget is not started again, and a flash is not cut short.
pub fn live(of: impl Fn() -> View + Send + Sync + 'static) -> impl IntoView {
    each(Memo::new(move |_| of()))
}

/// Renders a view that changes. Each place in the view is drawn on its own, and is kept when
/// places are added or removed after it.
pub fn each(all: Memo<View>) -> impl IntoView {
    let count = Memo::new(move |_| all.with(Vec::len));
    view! {
        <For
            each=move || 0..count.get()
            key=|at| *at
            children=move |at| {
                let one = Memo::new(move |_| all.with(|all| all.get(at).cloned()));
                move || one.get().map(node)
            }
        />
    }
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

fn icon(icon: Icon) -> impl IntoView {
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

fn link(link: Link) -> AnyView {
    // The core does not link there. A pill is only a link, so nothing is drawn for it. Other
    // links are drawn as their text.
    if link.href.as_ref().is_some_and(|href| !linked(href)) {
        return if link.look == LinkLook::Pill { ().into_any() } else { link.text.into_any() };
    }
    let class = match link.look {
        LinkLook::Pill => Some("log"),
        LinkLook::Action => Some("action"),
        LinkLook::Beside => Some("beside"),
        LinkLook::Plain | LinkLook::Code => None,
    };
    let mark = match (link.look, link.mark) {
        (LinkLook::Action, _) => Some(ui::icon(ui::PLAY_ICON)),
        (_, Some(Marked::Pull)) => Some(ui::icon(ui::PULL_ICON)),
        (_, Some(Marked::Issue)) => Some(ui::icon(ui::ISSUE_ICON)),
        _ => None,
    };
    let text = if link.look == LinkLook::Code { view! { <code>{link.text}</code> }.into_any() } else { link.text.into_any() };
    if let Some(why) = link.locked {
        let class = format!("{} locked", class.unwrap_or_default());
        return view! { <span class=class role="link" aria-disabled="true" title=why>{mark}{link.icon.map(icon)}{text}</span> }.into_any();
    }
    // A short link beside another says only what it is, so a screen reader gets its title.
    let label = (link.look == LinkLook::Beside).then(|| link.title.clone()).flatten();
    let Some(act) = link.act else {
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
fn names(name: &str) -> String {
    let word = |word: &&str| !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    name.split(' ').filter(word).collect::<Vec<_>>().join(" ")
}

/// Classes, without those that are empty.
fn classes(of: &[&str]) -> Option<String> {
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
    }
}

/// A cell, in a column with this name.
fn cell(cell: Cell, name: &str) -> AnyView {
    match cell {
        Cell::Of(of) => view! { <td class=classes(&[name])>{view(of)}</td> }.into_any(),
        Cell::Name(text) => view! { <th scope="row" class=classes(&[name])>{text}</th> }.into_any(),
        Cell::Head(of) => view! { <th scope="row" class=classes(&[name])>{view(of)}</th> }.into_any(),
        Cell::Muted(text) => view! { <td class=classes(&[name, "muted"])>{text}</td> }.into_any(),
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
    let Some(key) = table.paged.clone() else { return rows(table, usize::MAX) };
    let (count, shown) = (table.rows.len(), RwSignal::from(shown(&key)));
    // The buttons are there while there are more rows to show.
    (move || view! { {rows(table.clone(), shown.get())} {(count > shown.get()).then(|| ui::more(shown, count))} }).into_any()
}

/// A table, of its first rows.
fn rows(table: Table, shown: usize) -> AnyView {
    let look = match table.look {
        TableLook::Plain | TableLook::Wide => "list",
        TableLook::Trends => "list trends",
        TableLook::Events => "list occurrences",
        TableLook::Spans => "list shifts",
    };
    // The rows are noted even when there are none, so that the first to come flashes.
    let changed = table.flash.as_ref().map(|key| flash::rows(&flash::on_page(key), table.keys.iter().cloned())).unwrap_or_default();
    if let (true, Some(empty)) = (table.rows.is_empty(), table.empty) {
        return view! { <p class="note">{empty}</p> }.into_any();
    }
    let columns: Vec<String> = table.head.iter().map(|head| names(&head.name)).collect();
    let head = table
        .head
        .into_iter()
        .zip(&columns)
        .map(|(head, name)| view! { <th scope="col" class=classes(&[name, if head.number { "num" } else { "" }]) title=head.title>{head.text}</th> })
        .collect_view();
    let (current, keys) = (table.current, table.keys);
    let rows = table
        .rows
        .into_iter()
        .enumerate()
        .take(shown)
        .map(|(at, row)| {
            let flashes = keys.get(at).is_some_and(|(key, _)| changed.contains(key));
            let cells = row.into_iter().enumerate().map(|(column, of)| cell(of, columns.get(column).map_or("", String::as_str))).collect_view();
            view! { <tr class=(current == Some(at)).then_some("now") use:flash=flashes>{cells}</tr> }
        })
        .collect_view();
    let drawn = view! {
        <table class=classes(&[look, &names(&table.name)])>
            <thead><tr>{head}</tr></thead>
            <tbody>{rows}</tbody>
        </table>
    };
    if table.look == TableLook::Wide { view! { <div class="scroll">{drawn}</div> }.into_any() } else { drawn.into_any() }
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
fn counted(count: Option<String>, said: Option<String>, key: Option<String>) -> (Option<impl IntoView>, Option<impl IntoView>) {
    let count = count.map(|count| {
        let changed = key.as_ref().is_some_and(|key| flash::value(&flash::on_page(key), &count));
        view! { " (" <span use:flash=changed>{count}</span> ")" }
    });
    (count, said.map(|said| view! { <span class="visually-hidden">{format!(": {said}")}</span> }))
}

/// Tabs as a row of chips, each outlined in the colour of how what it leads to is going.
fn chips(tabs: Vec<Tab>) -> AnyView {
    let chips = tabs
        .into_iter()
        .map(|tab| {
            let shade = match tab.state {
                Some(State::Good) => "rate-100",
                Some(State::Warn) => "rate-80",
                Some(State::Bad) => "rate-0",
                Some(State::Quiet) | None => "",
            };
            let class = classes(&["tab", shade, if tab.current { "current" } else { "" }]);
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

fn tabs(tabs: Vec<Tab>) -> AnyView {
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

fn node(node: Node) -> AnyView {
    match node {
        Node::Text(text) => text.into_any(),
        Node::Muted(text) => view! { <span class="muted">{text}</span> }.into_any(),
        Node::Tag { text, title } => view! { <span class="tag" title=title>{text}</span> }.into_any(),
        Node::Message(message) => view! { <div class="message">{message}</div> }.into_any(),
        Node::Link(of) => link(of),
        Node::Commit { href, sha } if !href.is_empty() && safe_href(&href) => ui::sha_link(href, &sha).into_any(),
        Node::Commit { sha, .. } => sha.chars().take(10).collect::<String>().into_any(),
        Node::Run { href } if !href.is_empty() && safe_href(&href) => ui::run_link(href).into_any(),
        Node::Run { .. } => ().into_any(),
        Node::Person(login) => ui::person(&login),
        Node::Strong(text) => view! { <strong>{text}</strong> }.into_any(),
        Node::Mark { state, why } => {
            let class = format!("mark {}", going(state));
            view! { <span class=class title=why.clone()></span><span class="visually-hidden">{format!("{why}: ")}</span> }.into_any()
        }
        Node::Said { text, title, state } => view! { <span class=format!("said {}", going(state)) title=title>{text}</span> }.into_any(),
        Node::Line(of) => view! { <div>{view(of)}</div> }.into_any(),
        Node::Fit(of) => view! { <span class="fit">{view(of)}</span> }.into_any(),
        Node::Section { name, of } => view! { <section class=names(&name)>{view(of)}</section> }.into_any(),
        Node::Badge(of) => view! { <span class="badge rate-100">{view(of)}</span> }.into_any(),
        Node::Headline(of) => view! { <p class="headline">{view(of)}</p> }.into_any(),
        Node::About(of) => view! { <p class="note">{view(of)}</p> }.into_any(),
        Node::Tabs(of) => tabs(of),
        Node::Status(of) => status(of),
        Node::Group(of) => view(of),
        Node::Title { text, code: true } => view! { <h1 class="target"><code>{text}</code></h1> }.into_any(),
        Node::Title { text, code: false } => view! { <h1>{text}</h1> }.into_any(),
        Node::Heading { text, tone: of } => {
            let class = tone("", of);
            view! { <h2 class=(!class.is_empty()).then_some(class)>{text}</h2> }.into_any()
        }
        Node::Note { text, tone: of } => view! { <p class=tone("note", of)>{text}</p> }.into_any(),
        Node::Fetching(what) => ui::fetching(what),
        Node::Table(of) => table(of),
        Node::Bars { name, points, most } => ui::svg("spark", chart::bars(&name, &safe(points), most)).into_any(),
        Node::Columns { name, points, labels } => ui::svg("chart", chart::columns(&name, &safe(points), &labels)).into_any(),
        Node::Fold(of) => fold(of),
        Node::Widget { name, args } => match WIDGETS.with_borrow(|widgets| widgets.get(name.as_str()).copied()) {
            // Untracked, so a signal the widget reads while it starts does not draw it again.
            Some(draw) => untrack(|| draw(&args)),
            None => view! { <p class="note problem">{format!("There is no widget named {name}.")}</p> }.into_any(),
        },
    }
}
