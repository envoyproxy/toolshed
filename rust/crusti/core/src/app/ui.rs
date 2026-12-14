//! What the pages have in common: the header, the steps between periods, tabs, the days of a
//! month, charts, links to the forge, and how many of a list are shown.

use crate::rules::{self, Go};
use super::fetch::{self, Fetched, has_report};
use super::flash::{self, flash};
use super::{this_year, today, window};
use crate::chart::Point;
use crate::model::{self, Tally, forge, month_name, period_name, rate_class, rate_text};
use crate::route::{self, Route, Window, month_href, runs_href};
use crate::view::{self, Node, Rate};
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

/// A magnifying glass, for the search.
const LENS: &str = r#"<svg viewBox="0 0 16 16" width="14" height="14"><circle cx="6.5" cy="6.5" r="4.75" fill="none" stroke="currentColor" stroke-width="1.6"/><path d="M10 10l4.5 4.5" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>"#;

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

/// Where a link of a branch in a month goes, which is to the same view of another.
pub type Link = fn(&str, Option<&str>, &str) -> String;

pub fn link_of(runs: bool) -> Link {
    if runs { runs_href } else { month_href }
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

/// The day or month before and after, in the same view, leaving out those there are no reports
/// of, or which have not come yet.
pub fn month_steps(title: String, month: &str, day: Option<&str>, branch: &str, link: Link) -> Node {
    let today = today();
    let step = |to: String, day: bool| -> Option<(String, String)> {
        let month = to[..7].to_string();
        let day = day.then_some(to.as_str());
        let come = to.as_str() <= &today[..to.len()];
        (come && has_report(&month)).then(|| (link(&month, day, branch), period_name(&month, day)))
    };
    let (before, after) = match day {
        Some(day) => (step(model::day_step(day, -1), true), step(model::day_step(day, 1), true)),
        None => (step(model::month_step(month, -1), false), step(model::month_step(month, 1), false)),
    };
    Node::Steps { title, before, after }
}

/// The tabs of a year: all the branches together, then each. Every page of a year has them.
pub fn year_tabs(year: i32, rows: &[model::YearRow], current: Option<&str>) -> Node {
    let tabs = rows.iter().map(|row| branch_tab(&row.branch, Some(row.total), Route::Branch { year, branch: row.branch.clone() }.href(), current == Some(row.branch.as_str())));
    tab_bar(Route::Year(Some(year)).href(), current.is_none(), tabs)
}

/// A branch as a tab, coloured by how it went.
pub fn branch_tab(name: &str, tally: Option<Tally>, href: String, current: bool) -> view::Tab {
    let title = match tally.filter(|t| t.with_ci > 0) {
        Some(t) => format!("{}: {}", rate_text(t.rate()), t.title()),
        None => "CI did not run".to_string(),
    };
    view::Tab { text: name.to_string(), href, current, title: Some(title), rate: Some(Rate::of(tally.and_then(|t| t.rate()))), ..view::Tab::default() }
}

/// The tab for all the branches, then the tab of each.
pub fn tab_bar(all: String, all_current: bool, tabs: impl IntoIterator<Item = view::Tab>) -> Node {
    let all = view::Tab { text: "All branches".into(), href: all, current: all_current, rate: Some(Rate::All), ..view::Tab::default() };
    Node::Tabs(std::iter::once(all).chain(tabs).collect())
}

/// Notes that a page has no headline, so that the first it has flashes.
pub fn no_headline() {
    flash::value(&flash::on_page("headline"), "");
}

/// The headline of a page: the pass rate of its commits, and how many there were.
pub fn headline(tally: Tally, any_branch: bool) -> Node {
    let rest = format!(
        " of the {} commits that CI ran on{} fully passed, and {} had a failed or cancelled workflow.",
        tally.with_ci,
        if any_branch { ", on any branch," } else { "" },
        tally.not_green
    );
    Node::Headline(vec![Node::Rate { text: rate_text(tally.rate()), rate: Rate::of(tally.rate()), flash: Some("headline".into()) }, Node::Text(rest)])
}

/// The days of a month, each coloured by how it went. A day links to itself, and the chosen
/// day links back to the month.
pub fn day_strip(month: &str, day: Option<&str>, branch: &str, link: Link, tally_of: &dyn Fn(&str) -> Tally) -> Node {
    days_strip(&model::days_of(month), day, &|date, selected| link(month, (!selected).then_some(date), branch), tally_of)
}

/// Some days, each coloured by how it went. `href` says where a day links to, given the day
/// and whether it is the chosen one.
pub fn days_strip(dates: &[String], day: Option<&str>, href: &dyn Fn(&str, bool) -> String, tally_of: &dyn Fn(&str) -> Tally) -> Node {
    // Read here, so that a page left open into the next day says so.
    let today = super::day();
    let days = dates.iter().map(|date| {
        let on = Some(tally_of(date)).filter(|t| t.with_ci > 0);
        let selected = day == Some(date.as_str());
        view::Tab {
            text: date[8..].to_string(),
            href: href(date, selected),
            current: selected,
            title: Some(Tally::describe_day(on, date, date, &today)),
            rate: Some(Rate::of(on.and_then(|t| t.rate()))),
            flash: Some(format!("day-strip {date}")),
            // How the day went, and not whether it is still to come, which changes each day.
            shows: Some(Tally::describe(on, date)),
            ..view::Tab::default()
        }
    });
    Node::Days(days.collect())
}

/// A rate to compare a line with, named for its period: "this month 74.3%", or "the month" if
/// the period is over. `class` sets its dashes. It is coloured by its rate. There is none if
/// the rate is not known.
fn mark(period: &str, now: bool, rate: Option<f64>, class: &str) -> Option<view::Mark> {
    let value = rate.filter(|v| v.is_finite())?;
    let said = if now { "this" } else { "the" };
    Some(view::Mark { name: format!("{said} {period} {}", rate_text(Some(value))), value, class: format!("{class} {}", rate_class(Some(value))) })
}

/// The rates of a branch's badges, the last week and the last month, once they are fetched.
fn badge_marks(branch: &str) -> Vec<view::Mark> {
    if branch.is_empty() {
        return Vec::new();
    }
    let mut marks = Vec::new();
    for (name, said, class) in [("week", "last week", "compare-week"), ("month", "last month", "compare-days30")] {
        let fetched = fetch::badge(branch, name);
        let Some(badge) = fetched.loaded() else { continue };
        if let Some(value) = badge.rate().filter(|v| v.is_finite()) {
            let class = format!("{class} {}", rate_class(Some(value)));
            // As the header's badge says it, so the two show the same number.
            marks.push(view::Mark { name: format!("{said} {}", badge.message), value, class });
        }
    }
    marks
}

/// Adds the rates of a branch's badges to each line chart of a page of the current year
/// (`by_week`). It is apart from the chart so that the page, which is costly to work out, is
/// not worked out again when a badge arrives: only this is.
pub fn with_badge_marks(mut page: view::View, branch: &str) -> view::View {
    let badges = badge_marks(branch);
    if badges.is_empty() {
        return page;
    }
    for node in &mut page {
        if let Node::Trend { marks, .. } = node {
            marks.splice(0..0, badges.iter().cloned());
        }
    }
    page
}

/// How each day of a month went, as a line chart under its heading. The line is compared with
/// the month's own rate, `rate`, and with the rate of its year, `year`, when that is known.
pub fn by_day(month: &str, branch: &str, link: Link, tally_of: &dyn Fn(&str) -> Tally, rate: Option<f64>, year: Option<f64>) -> Vec<Node> {
    let dates = model::days_of(month);
    // Read here, so that a page left open into the next day says so.
    let today = super::day();
    let points = dates.iter().map(|date| {
        let on = Some(tally_of(date)).filter(|t| t.with_ci > 0);
        Point { value: on.and_then(|t| t.rate()), tip: Tally::describe_day(on, date, date, &today), href: on.map(|_| link(month, Some(date.as_str()), branch)) }
    });
    let labels = dates.iter().enumerate().filter(|(i, _)| i % 5 == 0).map(|(i, date)| (i, date[8..].to_string())).collect();
    let name = "Commits which fully passed, by day";
    let marks = [mark("month", today.get(..7) == Some(month), rate, "compare-own"), mark("year", today.get(..4) == month.get(..4), year, "compare-year")];
    let marks = marks.into_iter().flatten().collect();
    vec![Node::Heading { text: name.into(), tone: view::Tone::Plain, state: None, why: None, href: None }, Node::Trend { name: name.into(), points: points.collect(), labels, marks }]
}

/// How each week of a year went, as a line chart under its heading. A week links to the month
/// it starts in. The line is compared with the year's own rate, `rate`. In the current year,
/// `with_badge_marks` adds the last week and the last month.
pub fn by_week(weeks: &[model::Week], branch: &str, year: i32, rate: Option<f64>) -> Vec<Node> {
    let labels = model::month_labels(weeks.iter().map(|week| week.start.as_str()));
    let now = super::day().get(..4) == Some(year.to_string().as_str());
    let count = weeks.len();
    let points = weeks.iter().enumerate().map(|(i, week)| Point {
        value: week.tally.rate(),
        href: has_report(week.month()).then(|| month_href(week.month(), None, branch)),
        tip: match week.tally.rate() {
            Some(rate) => format!("Week of {}: {} of {} commits fully passed", week.start, rate_text(Some(rate)), week.tally.with_ci),
            // The last week of this year is not over yet.
            None => Tally::describe_so_far(None, &format!("Week of {}", week.start), now && i + 1 == count),
        },
    });
    let name = "Commits which fully passed, by week";
    let marks = mark("year", now, rate, "compare-own").into_iter().collect();
    vec![Node::Heading { text: name.into(), tone: view::Tone::Plain, state: None, why: None, href: None }, Node::Trend { name: name.into(), points: points.collect(), labels, marks }]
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

/// Where a page is, each step up a link: the year, the branch over it, the month, the day.
pub fn crumbs(route: &Route) -> AnyView {
    let mut steps: Vec<(String, Option<String>)> = Vec::new();
    match route {
        Route::Year(year) => steps.push((year.unwrap_or_else(this_year).to_string(), None)),
        Route::Branch { year, branch } => {
            steps.push((year.to_string(), Some(Route::Year(Some(*year)).href())));
            steps.push((branch.clone(), None));
        }
        Route::Month { month, day, branch, runs } => {
            let year: i32 = month[..4].parse().unwrap_or_else(|_| this_year());
            steps.push((year.to_string(), Some(Route::Year(Some(year)).href())));
            if !branch.is_empty() {
                steps.push((branch.clone(), Some(Route::Branch { year, branch: branch.clone() }.href())));
            }
            match day {
                Some(day) => {
                    steps.push((month_name(month).to_string(), Some(link_of(*runs)(month, None, branch))));
                    steps.push((day[8..].to_string(), None));
                }
                None => steps.push((month_name(month).to_string(), None)),
            }
            if *runs {
                steps.push(("commits and runs".into(), None));
            }
        }
        Route::Days { window, end, branch } => {
            let (month, year) = (&end[..7], end[..4].parse().unwrap_or_else(|_| this_year()));
            steps.push((year.to_string(), Some(Route::Year(Some(year)).href())));
            steps.push((branch.clone(), Some(Route::Branch { year, branch: branch.clone() }.href())));
            steps.push((month_name(month).to_string(), Some(month_href(month, None, branch))));
            steps.push((window.to(end), None));
        }
        Route::Search { .. } => steps.push(("commits found".into(), None)),
        Route::Section { name, rest } => steps = super::pages::crumbs(name, rest),
    }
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

/// The search of the top bar: a button, and the form the button drops down below the bar.
pub struct Search {
    pub button: AnyView,
    pub form: AnyView,
}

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
