//! CI, as the reports have it: its pages of a year, a month, some days and a search, and what it
//! has in the bar and in the icon. It is built in, and has the first page of the site unless
//! `config.json` names a section for that (`files::home`). The rest of the site knows it only by
//! what it registers (`pages::First`).

mod bar;
mod days;
mod failures;
mod month;
mod parts;
mod runs;
mod search;
mod year;

use super::pages::{self, Crumb, First};
use super::{fetch, files, show_icon, this_year};
use crate::model::month_name;
use crate::route::{Route, month_href};
use leptos::prelude::*;
use leptos::task::spawn_local;

/// Gives CI the first page.
pub fn register() {
    pages::register_first(First { page, crumbs, icon, badges, search: bar::search });
}

fn page(route: &Route) -> AnyView {
    match route.clone() {
        Route::Year(year) => year::year_page(year.unwrap_or_else(this_year)),
        Route::Branch { year, branch } => year::branch_year_page(year, branch),
        Route::Search { query } => search::search_page(query),
        Route::Month { month, day, branch, runs } => month::month_page(month, day, branch, runs),
        Route::Days { window, end, branch } => days::days_page(window, end, branch),
        Route::Section { .. } => ().into_any(),
    }
}

/// Where a page is, each step up a link: the year, the branch over it, the month, the day.
fn crumbs(route: &Route) -> Vec<Crumb> {
    let mut steps: Vec<Crumb> = Vec::new();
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
                    steps.push((month_name(month).to_string(), Some(parts::link_of(*runs)(month, None, branch))));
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
        Route::Section { .. } => {}
    }
    steps
}

/// The branch whose badges are shown: the one in view, or main.
fn in_view(route: RwSignal<Route>) -> Memo<String> {
    Memo::new(move |_| match route.get() {
        Route::Branch { branch, .. } | Route::Month { branch, .. } | Route::Days { branch, .. } if !branch.is_empty() => branch,
        _ => "main".to_string(),
    })
}

/// An SVG logo gets a dot showing whether the branch in view is passing. The plain logo is the
/// icon until the SVG has been fetched, and stays the icon if it is not SVG.
fn icon(route: RwSignal<Route>, logo: &str) {
    let in_view = in_view(route);
    let drawn = RwSignal::new(None::<String>);
    if !logo.is_empty() {
        let logo = logo.to_string();
        spawn_local(async move { drawn.set(files::text(&logo).await.filter(|logo| crate::favicon::is_svg(logo))) });
    }
    Effect::new(move |_| {
        let status = fetch::badge(&in_view.get(), "status");
        if let Some(logo) = drawn.get() {
            show_icon(&crate::favicon::icon(&logo, status.loaded().map(|badge| badge.message.as_str())));
        }
    });
}

fn badges(route: RwSignal<Route>) -> AnyView {
    let in_view = in_view(route);
    (move || bar::badges(in_view.get())).into_any()
}
