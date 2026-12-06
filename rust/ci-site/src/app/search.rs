//! The commits found by what is searched for.

use super::fetch::{self, report_months};
use super::ui;
use crate::model::{self, day_of, when};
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
        let tests = fetch::tested(&keys);
        let mut found = model::search(&reports.found(), tests.iter().flat_map(|t| t.runs()), &query);
        let count = found.len();
        found.truncate(FOUND);
        let said = match count {
            0 => "No commit matches.".to_string(),
            _ if count > FOUND => format!("The newest {FOUND} of {count} commits found."),
            _ => format!("{count} found."),
        };
        let rows = found
            .into_iter()
            .map(|found| {
                let commit = &found.commit;
                let href = route::with_query(
                    &runs_href(&found.month, day_of(&commit.date), &found.branch),
                    &[("sha", commit.sha.clone())],
                );
                // How many workflows failed or were cancelled, named on hover.
                let not_green: Vec<String> = commit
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
                            <a class="branch" href=found.github.commit(&commit.sha)
                                title=format!("The commit on {}, on GitHub", found.branch)>
                                <span class="github" inner_html=ui::GITHUB_MARK></span>
                                {found.branch.clone()}
                            </a>
                        </td>
                        <td><a class="sha" href=href>{commit.short()}</a></td>
                        <td>{commit.title.clone()}</td>
                        <td class="why">{reasons}</td>
                        <td><span class=class title=not_green.join("\n")>{outcome}</span></td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            {ui::problems("reports", &reports.problems)}
            {tests.is_none().then(|| ui::fetching("the test results".into()))}
            {tests.as_ref().is_some_and(|t| t.problems).then(|| view! {
                <p class="note problem">"Some of the test results could not be fetched or read, so tests which failed in them are not searched."</p>
            })}
            <p class="note">{said}</p>
            {(count > 0).then(|| view! {
                <table class="list found">
                    <thead><tr><th>"When (UTC)"</th><th>"Branch"</th><th>"Commit"</th><th>"Title"</th><th>"Failing"</th><th>"Outcome"</th></tr></thead>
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
