//! The commits found by what is searched for.

use super::fetch::{self, report_months};
use super::plugin;
use super::render;
use crate::model::{self, day_of, forge, when};
use crate::route::{self, runs_href};
use crate::view::{Cell, Head, Link, LinkLook, Marked, Node, State, Table, Tone, View};
use leptos::prelude::*;

/// The fewest characters a search needs. With fewer the page says what can be searched for.
pub const SHORTEST: usize = 3;

/// The most commits a search lists.
const FOUND: usize = 100;

/// The page of commits that match what is searched for. It searches every month there is a
/// report of, on every branch, and lists the newest first. Each commit links to its day's
/// commits on its branch.
pub fn search_page(query: String) -> AnyView {
    if query.trim().chars().count() < SHORTEST {
        let about = "Search the commits of every month there is a report of, on every branch, by the start of \
                     their sha, by words of their title, or by a workflow, job, test or test case which failed \
                     on them.";
        return render::view(vec![Node::Title { text: "Find a commit".into(), code: false }, Node::Note { text: about.into(), tone: Tone::Plain }]).into_any();
    }
    let keys = report_months();
    let shown = query.clone();
    view! {
        <h1>"Commits found: " <code>{shown}</code></h1>
        {render::live(move || found(&keys, &query))}
    }
    .into_any()
}

/// What the search found, as a view.
fn found(keys: &[String], query: &str) -> View {
    let Some(reports) = fetch::reports(keys) else {
        return vec![Node::Fetching(format!("the reports of {} months", keys.len()))];
    };
    // Plugins add what they find, such as the tests which failed, once they have it.
    let more = plugin::search(keys, query);
    let problem = |text: String| Node::Note { text, tone: Tone::Problem };
    let mut page = Vec::new();
    if !reports.problems.is_empty() {
        page.push(super::ui::problems_note("reports", &reports.problems));
    }
    page.extend(more.iter().filter_map(|more| more.fetching.clone()).map(Node::Fetching));
    page.extend(more.iter().filter_map(|more| more.problem.clone()).map(problem));
    let mut found = model::search(&reports.found(), more.into_iter().flat_map(|more| more.reasons), query);
    let count = found.len();
    found.truncate(FOUND);
    let said = match count {
        0 => "No commit matches.".to_string(),
        _ if count > FOUND => format!("The newest {FOUND} of {count} commits found."),
        _ => format!("{count} found."),
    };
    page.push(Node::Note { text: said, tone: Tone::Plain });
    if count == 0 {
        return page;
    }
    let rows = found
        .into_iter()
        .map(|found| {
            let commit = &found.commit;
            let href = route::with_query(&runs_href(&found.month, day_of(&commit.date), &found.branch), &[("sha", commit.sha.clone())]);
            let link = |text: String, look| Node::Link(Link { href: Some(href.clone()), text, look, ..Link::default() });
            let branch = Link {
                href: Some(found.links.commit(&commit.sha)),
                text: found.branch.clone(),
                title: Some(format!("The commit on {}, on {}", found.branch, forge().name())),
                mark: Some(Marked::Forge),
                ..Link::default()
            };
            // The workflows that failed or were cancelled are named on hover.
            let not_green: Vec<String> = commit.not_green_workflows().into_iter().map(|(workflow, worst, passed)| format!("{workflow}: {worst}{}", if passed { ", then passed" } else { "" })).collect();
            let outcome = model::outcome(commit);
            let state = match outcome.as_str() {
                "green" => State::Good,
                "CI did not run" => State::Quiet,
                _ => State::Bad,
            };
            let reasons = found
                .reasons
                .into_iter()
                .map(|reason| {
                    // A plugin gave the link, and the renderer only makes it if it is safe.
                    let what = match reason.url {
                        Some(url) => Node::Link(Link { href: Some(url), text: reason.what, ..Link::default() }),
                        None => Node::Text(reason.what),
                    };
                    Node::Line(vec![Node::Muted(format!("[{}]", reason.place)), Node::Text(" ".into()), what])
                })
                .collect();
            vec![
                Cell::Of(vec![link(when(&commit.date), LinkLook::Plain)]),
                Cell::Of(vec![Node::Link(branch)]),
                Cell::Of(vec![link(commit.short(), LinkLook::Code)]),
                Cell::Of(vec![Node::Text(commit.title.clone())]),
                Cell::Of(reasons),
                Cell::Of(vec![Node::Said { text: outcome, title: Some(not_green.join("\n")), state }]),
            ]
        })
        .collect();
    let head = ["When (UTC)", "Branch", "Commit", "Title", "Failing", "Outcome"].into_iter().map(|text| Head { text: text.into(), name: if text == "Failing" { "why".into() } else { String::new() }, ..Head::default() }).collect();
    page.push(Node::Table(Table { head, rows, name: "found".into(), ..Table::default() }));
    page
}
