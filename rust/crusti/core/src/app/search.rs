//! The commits found by what is searched for.

use super::fetch::{self, report_months};
use super::plugin::{self, Commits};
use super::runs::not_green;
use super::ui;
use crate::model::{self, day_of, forge, when};
use crate::route::{self, runs_href};
use leptos::prelude::*;

/// The most commits a search lists.
const FOUND: usize = 100;

/// The commits of every month there is a report of, on any branch, that match what is searched
/// for, newest first, each linked to it in the commits of its branch on its day.
pub fn search_page(query: String) -> AnyView {
    if query.trim().len() < 3 {
        return view! {
            <h1>"Find a commit"</h1>
            <p class="note">
                "Search the commits of every month there is a report of, on every branch, by the start of "
                "their sha, by words of their title, or by a workflow, job, test or test case which failed "
                "on them."
            </p>
        }
        .into_any();
    }
    let keys = report_months();
    let shown = query.clone();
    let body = move || {
        let Some(reports) = fetch::reports(&keys) else {
            return ui::fetching(format!("the reports of {} months", keys.len()));
        };
        // And by what the plugins find, as the tests which failed, once they have.
        let more = plugin::search(&keys, &query);
        let fetching: Vec<String> = more.iter().filter_map(|more| more.fetching.clone()).collect();
        let problems: Vec<String> = more.iter().filter_map(|more| more.problem.clone()).collect();
        let mut found = model::search(&reports.found(), more.into_iter().flat_map(|more| more.reasons), &query);
        let count = found.len();
        found.truncate(FOUND);
        let said = match count {
            0 => "No commit matches.".to_string(),
            _ if count > FOUND => format!("The newest {FOUND} of {count} commits found."),
            _ => format!("{count} found."),
        };
        // What the plugins have of each commit, as in the table of a branch's commits.
        let columns = plugin::columns();
        let today = super::today();
        let rows = found
            .into_iter()
            .map(|found| {
                let commit = &found.commit;
                let workflows = model::workflows_of(&[commit]);
                let failing = not_green(&found.links, commit, &workflows, &found.failures);
                // Every month searched, because a commit may be found by a test run in any of them.
                let of = Commits { months: keys.clone(), branch: found.branch.clone(), today: today.clone() };
                let more = columns.iter().map(|column| view! { <td class=column.class>{plugin::cell(*column, &of, commit)}</td> }).collect_view();
                let href = route::with_query(
                    &runs_href(&found.month, day_of(&commit.date), &found.branch),
                    &[("sha", commit.sha.clone())],
                );
                // How many workflows failed or were cancelled, named on hover.
                let hover: Vec<String> = commit
                    .not_green_workflows()
                    .into_iter()
                    .map(|(workflow, worst, passed)| {
                        format!("{workflow}: {worst}{}", if passed { ", then passed" } else { "" })
                    })
                    .collect();
                let outcome = model::outcome(commit);
                let class = match outcome.as_str() {
                    "green" => "green",
                    "CI did not run" => "muted",
                    _ => "not-green-list",
                };
                let reasons = found
                    .reasons
                    .into_iter()
                    .map(|reason| view! {
                        <div>
                            <span class="where">{format!("[{}]", reason.place)}</span>
                            " "
                            {match reason.url {
                                Some(url) => view! { <a href=url>{reason.what}</a> }.into_any(),
                                None => view! { <span>{reason.what}</span> }.into_any(),
                            }}
                        </div>
                    })
                    .collect_view();
                view! {
                    <tr>
                        <td><a href=href.clone()>{when(&commit.date)}</a></td>
                        <td>
                            <a class="branch" href=found.links.commit(&commit.sha)
                                title=format!("The commit on {}, on {}", found.branch, forge().name())>
                                {ui::icon(forge().mark())}
                                {found.branch.clone()}
                            </a>
                        </td>
                        <td><a class="sha" href=href>{commit.short()}</a></td>
                        <td>{commit.title.clone()}<div class="why">{reasons}</div></td>
                        <td class="not-green">{failing}</td>
                        {more}
                        <td><span class=class title=hover.join("\n")>{outcome}</span></td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            {ui::problems("reports", &reports.problems)}
            {fetching.into_iter().map(ui::fetching).collect_view()}
            {problems.into_iter().map(|problem| view! { <p class="note problem">{problem}</p> }).collect_view()}
            <p class="note">{said}</p>
            {(count > 0).then(|| view! {
                <table class="list found">
                    <thead><tr><th>"When (UTC)"</th><th>"Branch"</th><th>"Commit"</th><th>"Title"</th><th>"Not green"</th>{columns.iter().map(|column| view! { <th>{column.title}</th> }).collect_view()}<th>"Outcome"</th></tr></thead>
                    <tbody>{rows}</tbody>
                </table>
            })}
        }
        .into_any()
    };
    view! {
        <h1>"Commits found: " <code>{shown}</code></h1>
        {body}
    }
    .into_any()
}
