//! What the pages have in common: the header, the steps between periods, tabs, the days of a
//! month, charts, links to GitHub, and how many of a list are shown.

use super::fetch::{self, Fetched, has_report, has_year};
use super::flash::{self, flash};
use super::{day, this_year, today, window};
use crate::chart::{self, Point};
use crate::model::{self, Tally, month_name, period_name, rate_class, rate_text};
use crate::route::{self, Route, Window, month_href, runs_href};
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

/// GitHub's mark, from its Octicons: Copyright (c) GitHub Inc., MIT licensed. As GitHub's logo
/// guidelines have it, it is only used to link to GitHub.
pub const GITHUB_MARK: &str = r#"<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="currentColor" d="M8 0c4.42 0 8 3.58 8 8a8.013 8.013 0 0 1-5.45 7.59c-.4.08-.55-.17-.55-.38 0-.27.01-1.13.01-2.2 0-.75-.25-1.23-.54-1.48 1.78-.2 3.65-.88 3.65-3.95 0-.88-.31-1.59-.82-2.15.08-.2.36-1.02-.08-2.12 0 0-.67-.22-2.2.82-.64-.18-1.32-.27-2-.27-.68 0-1.36.09-2 .27-1.53-1.03-2.2-.82-2.2-.82-.44 1.1-.16 1.92-.08 2.12-.51.56-.82 1.28-.82 2.15 0 3.06 1.86 3.75 3.64 3.95-.23.2-.44.55-.51 1.07-.46.21-1.61.55-2.33-.66-.15-.24-.6-.83-1.23-.82-.67.01-.27.38.01.53.34.19.73.9.82 1.13.16.45.68 1.31 2.69.94 0 .67.01 1.3.01 1.49 0 .21-.15.45-.55.38A7.995 7.995 0 0 1 0 8c0-4.42 3.58-8 8-8Z"/></svg>"#;

/// A magnifying glass, for the search box.
const LENS: &str = r#"<svg viewBox="0 0 16 16" width="14" height="14"><circle cx="6.5" cy="6.5" r="4.75" fill="none" stroke="currentColor" stroke-width="1.6"/><path d="M10 10l4.5 4.5" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>"#;

/// How many of a list are shown at first, and how many more each time more are asked for.
/// How a count or rate is shaded: as what passed, failed or was cancelled.
#[derive(Clone, Copy)]
pub enum Shade {
    Passed,
    Failed,
    Cancelled,
}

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

pub const PAGE: usize = 25;

/// A chart, put in the page as it is.
pub fn svg(class: &'static str, svg: String) -> impl IntoView {
    view! { <div class=class inner_html=svg></div> }
}

/// What a link to GitHub is to, or does, as it is marked, from GitHub's Octicons: Copyright (c)
/// GitHub Inc., MIT licensed, as `git-pull-request`, `issue-opened` and `play` (now
/// `triangle-circle`) are, of the same size as its mark.
pub const PULL_ICON: &str = r#"<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="currentColor" d="M1.5 3.25a2.25 2.25 0 1 1 3 2.122v5.256a2.251 2.251 0 1 1-1.5 0V5.372A2.25 2.25 0 0 1 1.5 3.25Zm5.677-.177L9.573.677A.25.25 0 0 1 10 .854V2.5h1A2.5 2.5 0 0 1 13.5 5v5.628a2.251 2.251 0 1 1-1.5 0V5a1 1 0 0 0-1-1h-1v1.646a.25.25 0 0 1-.427.177L7.177 3.427a.25.25 0 0 1 0-.354ZM3.75 2.5a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm0 9.5a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm8.25.75a.75.75 0 1 0 1.5 0 .75.75 0 0 0-1.5 0Z"/></svg>"#;
pub const ISSUE_ICON: &str = r#"<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="currentColor" d="M8 9.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3Z"/><path fill="currentColor" d="M8 0a8 8 0 1 1 0 16A8 8 0 0 1 8 0ZM1.5 8a6.5 6.5 0 1 0 13 0 6.5 6.5 0 0 0-13 0Z"/></svg>"#;

pub const PLAY_ICON: &str = r#"<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="currentColor" d="M8 0a8 8 0 1 1 0 16A8 8 0 0 1 8 0ZM1.5 8a6.5 6.5 0 1 0 13 0 6.5 6.5 0 0 0-13 0Zm4.879-2.773 4.264 2.559a.25.25 0 0 1 0 .428l-4.264 2.559A.25.25 0 0 1 6 10.559V5.442a.25.25 0 0 1 .379-.215Z"/></svg>"#;

/// What a link to a log on EngFlow is marked with: its mark, as it has it for pinned tabs.
pub const ENGFLOW_MARK: &str = r#"<svg viewBox="0 120 700 460" width="16" height="11" aria-hidden="true"><path fill="currentColor" d="M104 156c-.4.3-2.8 8.4-5.4 18-2.5 9.6-6.1 23-7.9 29.7-2.2 7.8-3 12.3-2.3 12.4 3.1.4 246.4.4 247.9.1.9-.2 1.7-1 1.7-1.7 0-.8 1.6-7.3 3.6-14.7 1.9-7.3 3.7-14 3.9-14.8.2-.8 1.3-5.1 2.4-9.5 1.2-4.4 2.3-8.7 2.6-9.6.2-.9.8-3.4 1.4-5.5.6-2.1.8-4 .6-4.3-.7-.6-247.5-.7-248.5-.1zM451 158c-.6.4-8.8 29.1-10.5 37-.5 2.1-17.2 64.3-18.9 70.5-.8 2.7-8.5 31.3-17.1 63.5-8.6 32.2-17.4 65.2-19.7 73.5-2.2 8.2-4.1 15.7-4.3 16.5-.2.8-1 4-1.9 7.1-.9 3.1-1.8 6.5-2.1 7.5-.6 2.7-10.3 39.2-11.5 43.4-3.8 12.8-17.8 66.6-17.4 66.9.5.5 245.1.8 247.6.3.9-.2 2-1.8 2.4-3.6.3-1.7 2.8-11.3 5.5-21.3 2.8-10 5.2-19 5.4-20 .2-1 1.1-4.4 2-7.7.9-3.2 1.4-6.3 1.2-7-.3-.8-24.4-1.1-91.7-1.1-50.1 0-91.4-.3-91.6-.6-.2-.3 2.2-9.8 5.2-21 7.8-28.8 17.5-65.1 17.9-66.9.2-.8 1.5-5.8 3-11.1l2.7-9.6h75.9c41.8 0 76.2-.2 76.4-.5.4-.4 16.5-59.3 16.5-60.2 0-.1-33.6 0-74.7 0-41.2.1-75.5 0-76.4-.2-1.5-.4-1.6-.9-.2-5.2.7-2.6 4.5-16.6 8.4-31.2 5.9-22.2 13.6-50.7 15.5-57.1.4-1.5 8.7-1.6 91.2-1.7 49.9 0 91.5-.1 92.4-.1 1.1-.1 2-1.2 2.4-2.9.3-1.5 2.1-8.3 4-15.2 1.9-6.9 4.3-15.9 5.4-20 1.2-4.1 2.3-8.4 2.5-9.5.2-1.1 1.1-4.4 1.9-7.3.8-2.8 1.3-5.3 1.3-5.3-.6-.4-248-.3-248.7.1zM157.5 314c-1.1 1.9-15.7 59.2-15.2 59.7.4.3 34.5.6 75.9.6h75.3l1.7-5.1c1-2.8 2-6.1 2.2-7.4.3-1.3 3.2-12.4 6.6-24.8 3.3-12.3 6-22.7 6-23 0-.6-152.1-.7-152.5 0zM16 484.6c0 .6-1.7 7.4-3.8 15C5 525.3.7 541.5.6 542.9c-.1 1.2 17.9 1.4 123.2 1.5 67.9.1 123.7-.1 124.2-.4.4-.3 4.4-13.4 8.9-29.3 4.5-15.8 8.4-29.3 8.6-30 .4-.9-25.4-1.2-124.5-1.2-91.1 0-125 .3-125 1.1z"/></svg>"#;

/// An icon, of those above, before what it marks, as GitHub's mark is.
pub fn icon(svg: &'static str) -> impl IntoView + use<> {
    view! { <span class="github" inner_html=svg></span> }
}

/// A link to GitHub, with its mark.
pub fn github_link(class: &'static str, href: String, title: &'static str, text: String) -> impl IntoView + use<> {
    view! { <a class=class href=href title=title>{icon(GITHUB_MARK)}{text}</a> }
}

/// Someone's picture, as GitHub has it for their login, which it is asked for by nothing else.
pub fn avatar(login: &str) -> Option<impl IntoView + use<>> {
    let login = login.trim();
    let named = !login.is_empty() && login.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    named.then(|| view! { <img class="avatar" src=format!("https://github.com/{login}.png?size=48") alt="" width="20" height="20" loading="lazy" referrerpolicy="no-referrer" /> })
}

/// Someone, linked to where they are on GitHub, with their picture, or its mark if they have
/// a login which could not be one.
pub fn person(login: &str) -> AnyView {
    let login = login.trim();
    let href = format!("https://github.com/{login}");
    match avatar(login) {
        Some(avatar) => view! { <a class="person" href=href title="On GitHub">{avatar}{login.to_string()}</a> }.into_any(),
        None => github_link("person", href, "On GitHub", login.to_string()).into_any(),
    }
}

/// A link to a commit on GitHub, by the start of its sha.
pub fn sha_link(href: String, sha: &str) -> impl IntoView + use<> {
    github_link("sha", href, "The commit, on GitHub", sha.chars().take(10).collect())
}

/// A link to a run on GitHub.
pub fn run_link(href: String) -> impl IntoView + use<> {
    github_link("to-run", href, "The run, on GitHub", "run".into())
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
    let days = dates
        .iter()
        .map(|date| {
            let on = Some(tally_of(date)).filter(|t| t.with_ci > 0);
            let selected = day == Some(date.as_str());
            let class = format!("day {}{}", rate_class(on.and_then(|t| t.rate())), if selected { " selected" } else { "" });
            let href = href(date, selected);
            let title = Tally::describe(on, date);
            // As its title says, as it shows the day, and how it went only by its colour.
            let changed = flash::value(&flash::on_page(&format!("day-strip {date}")), &title);
            view! { <a class=class href=href title=title use:flash=changed>{date[8..].to_string()}</a> }
        })
        .collect_view();
    view! { <div class="days">{days}</div> }
}

/// How each day of a month went, as a line.
pub fn by_day(month: &str, branch: &str, link: Link, tally_of: &dyn Fn(&str) -> Tally) -> impl IntoView + use<> {
    let dates = model::days_of(month);
    let passed: Vec<Point> = dates
        .iter()
        .map(|date| {
            let on = Some(tally_of(date)).filter(|t| t.with_ci > 0);
            Point {
                value: on.and_then(|t| t.rate()),
                tip: Tally::describe(on, date),
                href: on.map(|_| link(month, Some(date.as_str()), branch)),
            }
        })
        .collect();
    let labels: Vec<(usize, String)> =
        dates.iter().enumerate().filter(|(i, _)| i % 5 == 0).map(|(i, date)| (i, date[8..].to_string())).collect();
    view! {
        <h2>"Commits which fully passed, by day"</h2>
        {svg("chart", chart::line("Commits which fully passed, by day", &passed, &labels))}
    }
}

/// How each week went, as a line, linked to the month each starts in.
pub fn by_week(weeks: &[model::Week], branch: &str) -> impl IntoView + use<> {
    let labels = model::month_labels(weeks.iter().map(|week| week.start.as_str()));
    let passed: Vec<Point> = weeks
        .iter()
        .map(|week| Point {
            value: week.tally.rate(),
            href: has_report(week.month()).then(|| month_href(week.month(), None, branch)),
            tip: match week.tally.rate() {
                Some(rate) => format!(
                    "Week of {}: {} of {} commits fully passed",
                    week.start,
                    rate_text(Some(rate)),
                    week.tally.with_ci
                ),
                None => format!("Week of {}: CI did not run", week.start),
            },
        })
        .collect();
    view! {
        <h2>"Commits which fully passed, by week"</h2>
        {svg("chart", chart::line("Commits which fully passed, by week", &passed, &labels))}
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
        Route::Oncall => steps.push(("on-call".into(), None)),
        Route::Test { target } => {
            let year = this_year();
            steps.push((year.to_string(), Some(Route::Year(Some(year)).href())));
            steps.push(("tests".into(), None));
            steps.push((target.clone(), None));
        }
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

/// Who is on-call today, linked to the rotation, if there is one; "on-call" coloured by how it is
/// going, as `model::oncall_status` says, once that is known: green, amber or red, which is
/// said too, not only by its colour. Only that is drawn again as it changes, so that whoever is
/// on-call flashing as they change is not undone by what is fetched for it.
pub fn oncall() -> impl IntoView {
    let state = Memo::new(move |_| super::tasks::overall());
    let shown = move || {
        let fetched = fetch::rotation();
        if fetched.is_loading() {
            return None;
        }
        // Noted as nobody, if nobody is, so whoever is next flashes.
        let who = fetched.loaded().and_then(|rotation| rotation.oncall(&day()).map(String::from));
        let changed = flash::value("on-call", who.as_deref().unwrap_or_default());
        let who = who?;
        let class = move || state.get().map_or_else(|| "state".to_string(), |status| format!("state {}", status.text_class()));
        let title = move || state.get().map(|status| format!("On-call: {}", status.oncall_said()));
        let said = move || state.get().map(|status| format!(": {}", status.oncall_said()));
        Some(view! {
            <a class="badge rate-none" href=Route::Oncall.href() title="Who is on-call, and what is to be done" use:flash=changed>
                <span class=class title=title>"on-call"</span>
                <span class="visually-hidden">{said}</span>
                " " {avatar(&who)} {who.clone()}
            </a>
        })
    };
    view! { <div class="badges oncall">{shown}</div> }
}

/// Links which leave the site, to GitHub and to what is kept in the bucket, open in a tab of their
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
