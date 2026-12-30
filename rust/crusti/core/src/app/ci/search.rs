//! The commits found by what is searched for.

use crate::app::fetch::{self, report_months};
use crate::app::plugin::{self, Commits};
use super::runs::not_green;
use crate::app::render;
use crate::model::{self, day_of, forge, when};
use crate::route::{self, runs_href};
use crate::slot;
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
        return render::view(vec![Node::Title { text: "Find a commit".into(), code: false, literal: None }, Node::Note { text: about.into(), tone: Tone::Plain }]).into_any();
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
        page.push(crate::app::ui::problems_note("reports", &reports.problems));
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
    // What the plugins have of each commit, as in the table of a branch's commits.
    let columns = plugin::columns();
    let today = crate::app::day();
    let rows = found
        .into_iter()
        .map(|found| {
            let commit = &found.commit;
            let workflows = model::workflows_of(&[commit]);
            // A line for each failed run, linked to it with the jobs that failed in it, so that
            // no job is said to have failed in a run it passed in. A workflow that was not green
            // with no failed run known says how it went.
            let failing: View = workflows
                .iter()
                .flat_map(|workflow| {
                    let runs: Vec<&model::Failure> = found.failures.iter().filter(|run| run.workflow == *workflow).collect();
                    let one = std::slice::from_ref(workflow);
                    if runs.is_empty() {
                        return not_green(&found.links, commit, one, &[]);
                    }
                    runs.into_iter().flat_map(|run| not_green(&found.links, commit, one, std::slice::from_ref(run))).collect()
                })
                .collect();
            // Every month searched, because a commit may be found by a test run in any of them.
            let of = Commits { months: keys.to_vec(), branch: found.branch.clone(), today: today.clone() };
            let more = columns.iter().map(|column| Cell::Of(plugin::viewed(column.plugin, slot::CELL, &serde_json::json!({ "commits": of, "commit": commit }))));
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
            let hover: Vec<String> = commit.not_green_workflows().into_iter().map(|(workflow, worst, passed)| format!("{workflow}: {worst}{}", if passed { ", then passed" } else { "" })).collect();
            let outcome = model::outcome(commit);
            let state = match outcome.as_str() {
                "green" => State::Good,
                "CI did not run" => State::Quiet,
                _ => State::Bad,
            };
            let reasons: Vec<Node> = found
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
            // Why it was found is under its title, which leaves room for what failed on it.
            let mut row = vec![
                Cell::Of(vec![link(when(&commit.date), LinkLook::Plain)]),
                Cell::Of(vec![Node::Link(branch)]),
                Cell::Of(vec![link(commit.short(), LinkLook::Code)]),
                Cell::Of(std::iter::once(Node::Text(commit.title.clone())).chain(reasons).collect()),
                Cell::Of(failing),
            ];
            row.extend(more);
            row.push(Cell::Of(vec![Node::Said { text: outcome, title: Some(hover.join("\n")), state }]));
            row
        })
        .collect();
    let named = |text: &str, name: &str| Head { text: text.into(), name: name.into(), ..Head::default() };
    let mut head = vec![named("When (UTC)", ""), named("Branch", ""), named("Commit", ""), named("Title", "title"), named("Not green", "not-green")];
    head.extend(columns.iter().map(|column| named(column.title, column.class)));
    head.push(named("Outcome", ""));
    page.push(Node::Table(Table { head, rows, name: "found".into(), ..Table::default() }));
    page
}
