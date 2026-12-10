//! What the pages have in common: the header, the steps between periods, tabs, the days of a
//! month, charts, links to the forge, and how many of a list are shown.

use super::fetch::{self, Fetched, has_report, has_year};
use super::flash::{self, flash};
use super::{day, this_year, today, window};
use crate::chart::{self, Point};
use crate::model::{self, Tally, forge, month_name, period_name, rate_class, rate_text};
use crate::route::{self, Route, Window, month_href, runs_href};
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

/// A magnifying glass, for the search box.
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

/// How many of a list are shown at first, and how many more each time more are asked for.
pub const PAGE: usize = 25;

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
pub fn month_steps(title: String, month: &str, day: Option<&str>, branch: &str, link: Link) -> impl IntoView + use<> {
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
    title_bar(title, before, after)
}

pub fn year_steps<F: Fn(i32) -> String>(year: i32, href: F) -> impl IntoView + use<F> {
    let before = has_year(year - 1).then(|| (href(year - 1), (year - 1).to_string()));
    let after = (year < this_year() && has_year(year + 1)).then(|| (href(year + 1), (year + 1).to_string()));
    title_bar(year.to_string(), before, after)
}

/// All the branches together, then each, over a year: the same on each page of a year.
pub fn year_tabs(year: i32, rows: &[model::YearRow], current: Option<&str>) -> impl IntoView + use<> {
    let tabs = rows
        .iter()
        .map(|row| {
            let tab = Tab { name: row.branch.clone(), tally: Some(row.total), href: Route::Branch { year, branch: row.branch.clone() }.href() };
            tab.view(current == Some(row.branch.as_str()))
        })
        .collect_view();
    tab_bar(Route::Year(Some(year)).href(), current.is_none(), tabs)
}

/// A branch, as a tab, coloured by how it went.
pub struct Tab {
    pub name: String,
    pub tally: Option<Tally>,
    pub href: String,
}

impl Tab {
    pub fn view(self, current: bool) -> impl IntoView {
        let rate = self.tally.and_then(|t| t.rate());
        let class = format!("tab {}{}", rate_class(rate), if current { " current" } else { "" });
        let title = match self.tally.filter(|t| t.with_ci > 0) {
            Some(t) => format!("{}: {}", rate_text(t.rate()), t.title()),
            None => "CI did not run".to_string(),
        };
        view! { <a class=class title=title href=self.href>{self.name}</a> }
    }
}

/// The tab of all the branches, then those of each.
pub fn tab_bar(all: String, all_current: bool, tabs: impl IntoView) -> impl IntoView {
    view! {
        <nav class="tabs">
            <a class=if all_current { "tab all current" } else { "tab all" } href=all>"All branches"</a>
            {tabs}
        </nav>
    }
}

/// Notes that a page has no headline, so that the first it has flashes.
pub fn no_headline() {
    flash::value(&flash::on_page("headline"), "");
}

/// How the commits went, which pass rate is the headline of a page.
pub fn headline(tally: Tally, any_branch: bool) -> impl IntoView {
    let rate = rate_text(tally.rate());
    let changed = flash::value(&flash::on_page("headline"), &rate);
    view! {
        <p class="headline">
            <span class=format!("badge {}", rate_class(tally.rate())) use:flash=changed>{rate}</span>
            " of the " {tally.with_ci} " commits that CI ran on"
            {any_branch.then_some(", on any branch,")}
            " fully passed, and " {tally.not_green} " had a failed or cancelled workflow."
        </p>
    }
}

/// The days of a month, each coloured by how it went and linked to it, or to the month from the
/// day which is chosen.
pub fn day_strip(month: &str, day: Option<&str>, branch: &str, link: Link, tally_of: &dyn Fn(&str) -> Tally) -> impl IntoView + use<> {
    days_strip(&model::days_of(month), day, &|date, selected| link(month, (!selected).then_some(date), branch), tally_of)
}

/// Some days, each coloured by how it went and linked to `href` of it and whether it is the one
/// chosen.
pub fn days_strip(dates: &[String], day: Option<&str>, href: &dyn Fn(&str, bool) -> String, tally_of: &dyn Fn(&str) -> Tally) -> impl IntoView + use<> {
    // Read here, so that the strip is drawn again when the day changes, as the chart is.
    let today = super::day();
    let days = dates
        .iter()
        .map(|date| {
            let on = Some(tally_of(date)).filter(|t| t.with_ci > 0);
            let selected = day == Some(date.as_str());
            let class = format!("day {}{}", rate_class(on.and_then(|t| t.rate())), if selected { " selected" } else { "" });
            let href = href(date, selected);
            let title = Tally::describe_day(on, date, date, &today);
            // It flashes when how the day went changes. The day shows that only by its colour.
            // Not when the title changes because it is another day.
            let changed = flash::value(&flash::on_page(&format!("day-strip {date}")), &Tally::describe(on, date));
            view! { <a class=class href=href title=title use:flash=changed>{date[8..].to_string()}</a> }
        })
        .collect_view();
    view! { <div class="days">{days}</div> }
}

/// The rates to compare a month's or year's line with. One is the period's own rate. If the
/// period is the current one, the branch's badges give two more once they are fetched: the
/// last 7 days and the last 30. Each is coloured by its rate.
fn marks(period: &str, now: bool, branch: &str, rate: Option<f64>) -> Vec<chart::Mark> {
    let mut marks = Vec::new();
    if now && !branch.is_empty() {
        for (name, said, class) in [("week", "last 7 days", "compare-week"), ("month", "last 30 days", "compare-days30")] {
            if let Some(value) = fetch::badge(branch, name).loaded().and_then(|badge| badge.rate()).filter(|v| v.is_finite()) {
                let class = format!("{class} {}", rate_class(Some(value)));
                marks.push(chart::Mark { name: format!("{said} {}", rate_text(Some(value))), value, class });
            }
        }
    }
    if let Some(value) = rate.filter(|v| v.is_finite()) {
        let said = if now { "this" } else { "the" };
        let class = format!("compare-own {}", rate_class(Some(value)));
        marks.push(chart::Mark { name: format!("{said} {period} {}", rate_text(Some(value))), value, class });
    }
    marks
}

/// How each day of a month went, as a line. The line is compared with the month's own rate
/// and, in the current month, with the last 7 and 30 days.
pub fn by_day(month: &str, branch: &str, link: Link, tally_of: &dyn Fn(&str) -> Tally, rate: Option<f64>) -> impl IntoView + use<> {
    let dates = model::days_of(month);
    let days: Vec<(String, Option<Tally>, Option<String>)> = dates
        .iter()
        .map(|date| {
            let on = Some(tally_of(date)).filter(|t| t.with_ci > 0);
            (date.clone(), on, on.map(|_| link(month, Some(date.as_str()), branch)))
        })
        .collect();
    let labels: Vec<(usize, String)> =
        dates.iter().enumerate().filter(|(i, _)| i % 5 == 0).map(|(i, date)| (i, date[8..].to_string())).collect();
    let (month, branch) = (month.to_string(), branch.to_string());
    // A memo, so the chart is drawn again only when what it is compared with changes, and not
    // each time a badge is fetched again. It reads the day because a page can be left open
    // into the next one.
    let compared = Memo::new(move |_| marks("month", day().get(..7) == Some(month.as_str()), &branch, rate));
    let drawn = move || {
        let today = day();
        let passed: Vec<Point> = days
            .iter()
            .map(|(date, on, href)| Point { value: on.and_then(|t| t.rate()), tip: Tally::describe_day(*on, date, date, &today), href: href.clone() })
            .collect();
        chart::line("Commits which fully passed, by day", &passed, &labels, &compared.get())
    };
    view! {
        <h2>"Commits which fully passed, by day"</h2>
        {move || svg("chart", drawn())}
    }
}

/// How each week of a year went, as a line, linked to the month each starts in. The line is
/// compared with the year's own rate and, in the current year, with the last 7 and 30 days.
pub fn by_week(weeks: &[model::Week], branch: &str, year: i32, rate: Option<f64>) -> impl IntoView + use<> {
    let labels = model::month_labels(weeks.iter().map(|week| week.start.as_str()));
    let count = weeks.len();
    let passed: Vec<Point> = weeks
        .iter()
        .enumerate()
        .map(|(i, week)| Point {
            value: week.tally.rate(),
            href: has_report(week.month()).then(|| month_href(week.month(), None, branch)),
            tip: match week.tally.rate() {
                Some(rate) => format!(
                    "Week of {}: {} of {} commits fully passed",
                    week.start,
                    rate_text(Some(rate)),
                    week.tally.with_ci
                ),
                // The last week of this year is not over yet.
                None => Tally::describe_so_far(None, &format!("Week of {}", week.start), year == this_year() && i + 1 == count),
            },
        })
        .collect();
    let branch = branch.to_string();
    // A memo, as in `by_day`.
    let compared = Memo::new(move |_| marks("year", day().get(..4) == Some(year.to_string().as_str()), &branch, rate));
    let drawn = move || chart::line("Commits which fully passed, by week", &passed, &labels, &compared.get());
    view! {
        <h2>"Commits which fully passed, by week"</h2>
        {move || svg("chart", drawn())}
    }
}

/// The choices of a select, as (value, label), with the one chosen.
pub fn options(choices: &[(String, String)], chosen: &str) -> impl IntoView + use<> {
    choices
        .iter()
        .map(|(value, label)| {
            let selected = value == chosen;
            view! { <option value=value.clone() selected=selected>{label.clone()}</option> }
        })
        .collect_view()
}

/// The same, where each is its own label.
pub fn named(names: &[String], chosen: &str) -> impl IntoView + use<> {
    options(&names.iter().map(|name| (name.clone(), name.clone())).collect::<Vec<_>>(), chosen)
}

/// That something is being fetched.
pub fn fetching(what: String) -> AnyView {
    view! { <p class="note">{format!("Fetching {what}…")}</p> }.into_any()
}

/// How many of a list are shown, and buttons to show more of them.
pub fn more(shown: RwSignal<usize>, count: usize) -> impl IntoView {
    let showing = shown.get().min(count);
    let left = count - showing;
    view! {
        <p class="more">
            <span class="muted">{format!("{showing} of {count}")}</span>
            {(left > 0).then(|| view! {
                <button on:click=move |_| shown.update(|n| *n = (*n + PAGE).min(count))>
                    {format!("{} more", left.min(PAGE))}
                </button>
                <button on:click=move |_| shown.set(count)>"All"</button>
            })}
        </p>
    }
}

/// What is after the `?` of the URL, which is how a page is filtered.
pub fn query() -> Vec<(String, String)> {
    route::query(&window().location().hash().unwrap_or_default())
}

/// Keeps the URL as a filter is, so that it can be linked to. It is replaced, which is not
/// navigating: there is no `hashchange`, and nothing to go back through.
pub fn keep_in_url(pairs: impl Fn() -> Vec<(&'static str, String)> + 'static) {
    Effect::new(move |_| {
        let pairs = pairs();
        let hash = window().location().hash().unwrap_or_default();
        let wanted = route::with_query(&hash, &pairs);
        if wanted != hash
            && let Ok(history) = window().history()
        {
            let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&wanted));
        }
    });
}

/// That some of what a page is of could not be fetched or read.
pub fn problems(what: &str, months: &[String]) -> Option<impl IntoView + use<>> {
    (!months.is_empty()).then(|| {
        view! {
            <p class="note problem">
                {format!("The {what} of {} could not be fetched or read, so are left out.", months.join(", "))}
            </p>
        }
    })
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
        .map(|(text, href)| match href {
            Some(href) => view! { <span class="crumb"><a href=href>{text}</a></span> }.into_any(),
            None => view! { <span class="crumb">{text}</span> }.into_any(),
        })
        .collect_view()
        .into_any()
}

/// Where commits are searched for, from any page.
pub fn search_box(route: RwSignal<Route>) -> impl IntoView {
    let input: NodeRef<leptos::html::Input> = NodeRef::new();
    view! {
        <form class="search" role="search" on:submit=move |ev| {
            ev.prevent_default();
            let query = input.get().map(|i| i.value()).unwrap_or_default();
            let href = Route::Search { query: query.trim().to_string() }.href();
            let _ = window().location().set_hash(&href);
        }>
            <span class="lens" aria-hidden="true" inner_html=LENS></span>
            <input
                type="search"
                node_ref=input
                aria-label="Find a commit"
                placeholder="Find a commit: sha, title, failing job or test"
                prop:value=move || match route.get() {
                    Route::Search { query } => query,
                    _ => String::new(),
                }
            />
        </form>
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
