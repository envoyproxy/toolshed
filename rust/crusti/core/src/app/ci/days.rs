//! A branch over the 7 or 30 days to a day, which may be of more than one month: how it went, as
//! its "last week" and "last month" badges count it, on each of the days, and its commits and
//! their runs, as a month shows them.

use crate::app::fetch::{self, has_report};
use crate::app::render;
use super::runs::{Runs, runs_table};
use crate::app::today;
use crate::app::ui;
use super::parts;
use crate::model::{self, Span, period_name};
use crate::route::{Route, Window, runs_href};
use crate::view::Node;
use leptos::prelude::*;
use std::sync::Arc;

pub fn days_page(window: Window, end: String, branch: String) -> AnyView {
    let days = model::days_to(&end, window.days());
    let months = model::months_in(&days);
    // Whether the reports are fetched, and whether there are any. The page is made again
    // only when that changes. New data draws again only the parts of the page it changed,
    // and the table's filter and paging stay as they are.
    let had = {
        let months = months.clone();
        Memo::new(move |_| fetch::reports(&months).map(|reports| reports.found().last().is_some()))
    };
    // The branch over the days, with the links of the repository.
    let span = {
        let (months, days, branch) = (months.clone(), days.clone(), branch.clone());
        render::derived(move || {
            let reports = fetch::reports(&months)?;
            let links = reports.found().last().map(|(_, report)| report.links())?;
            Some((links, Arc::new(Span::of(&days, &branch, |month| reports.get(month)))))
        })
    };
    (move || {
        let Some(had) = had.get() else {
            return ui::fetching(format!("the reports of {}", months.join(", ")));
        };
        let head = {
            let (months, days, end, branch) = (months.clone(), days.clone(), end.clone(), branch.clone());
            render::live(move || {
                let title = format!("{} days to {}", window.days(), period_name(&end[..7], Some(&end)));
                let mut page = vec![steps(title, window, &end, &branch)];
                let problems = fetch::reports(&months).map(|reports| reports.problems).unwrap_or_default();
                if !problems.is_empty() {
                    page.push(ui::problems_note("reports", &problems));
                }
                let Some((_, span)) = span.get() else {
                    parts::no_headline();
                    page.push(Node::note("There are no reports of these days."));
                    return page;
                };
                if span.tally.with_ci > 0 {
                    page.push(parts::headline(span.tally, false));
                } else {
                    parts::no_headline();
                }
                // Each day links to its commits and their runs.
                page.push(parts::days_strip(&days, None, &|date, _| runs_href(&date[..7], Some(date), &branch), &|date| span.on(date)));
                page
            })
        };
        let runs = move || span.with(|span| span.as_ref().map(|(links, span)| Runs::Span(links.clone(), span.clone())));
        view! {
            {head}
            {had.then(|| runs_table(runs, &months, None, &branch))}
        }
        .into_any()
    })
    .into_any()
}

/// The days before and after, as many again. A step is left out if there are no reports of
/// any of its days. Days up to today are linked to as such, so that they stay up to today.
fn steps(title: String, window: Window, end: &str, branch: &str) -> Node {
    let today = today()[..10].to_string();
    let (before, after) = model::steps_to(end, window.days(), &today);
    let step = |to: String| {
        let reported = model::months_in(&model::days_to(&to, window.days())).iter().any(|month| has_report(month));
        let href = if to == today { window.today_href(branch) } else { Route::Days { window, end: to.clone(), branch: branch.to_string() }.href() };
        reported.then(|| (href, window.to(&to)))
    };
    Node::Steps { title, before: step(before), after: after.and_then(step) }
}
