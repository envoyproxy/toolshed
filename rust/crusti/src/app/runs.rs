//! The commits of a branch in a month or on a day, with how the runs of each workflow went, what
//! failed, what the tests said, and what is kept of them in the bucket.

use super::fetch;
use super::flash::{self, flash};
use super::tests::test_failures;
use super::ui::{self, PAGE};
use crate::model::{self, Commit, Failure, GitHub, TestFailure, TestRun, when};
use crate::route;
use leptos::prelude::*;
use std::sync::Arc;

/// Which commits are listed: all of them, or those which were or were not green, of all
/// workflows or of one, or the one a search found.
#[derive(Clone, Copy)]
struct CommitFilter {
    /// The start of the sha of the one commit to show.
    sha: RwSignal<Option<String>>,
    status: RwSignal<String>,
    workflow: RwSignal<Option<String>>,
    shown: RwSignal<usize>,
}

impl CommitFilter {
    fn from_url() -> Self {
        let filter = CommitFilter {
            sha: RwSignal::new(None),
            status: RwSignal::new(String::new()),
            workflow: RwSignal::new(None),
            shown: RwSignal::new(PAGE),
        };
        for (name, value) in ui::query() {
            match name.as_str() {
                "sha" => filter.sha.set(Some(value)),
                "status" => filter.status.set(value),
                "workflow" => filter.workflow.set(Some(value)),
                _ => {}
            }
        }
        ui::keep_in_url(move || filter.pairs());
        filter
    }

    fn pairs(&self) -> Vec<(&'static str, String)> {
        vec![
            ("sha", self.sha.get().unwrap_or_default()),
            ("status", self.status.get()),
            ("workflow", self.workflow.get().unwrap_or_default()),
        ]
    }

    fn matches(&self, commit: &Commit) -> bool {
        self.sha.with(|sha| sha.as_ref().is_none_or(|sha| commit.sha.starts_with(sha)))
            && model::status_matches(commit, &self.status.get(), self.workflow.get().as_deref())
    }
}

fn outcome_class(outcome: &str) -> &'static str {
    match outcome {
        "success" => "run ok",
        "failure" | "timed_out" | "startup_failure" => "run bad",
        "cancelled" => "run cancelled",
        "pending" => "run pending",
        _ => "run other",
    }
}

/// What the tests of a commit's runs said.
fn test_cell(commit: &Commit, runs: &[TestRun]) -> AnyView {
    if runs.is_empty() {
        return view! { <span></span> }.into_any();
    }
    let failed: Vec<TestFailure> = runs.iter().flat_map(|r| r.failed.clone()).collect();
    let targets: u32 = runs.iter().filter_map(|r| r.tests.as_ref()).map(|t| t.targets).sum();
    let other = model::failed_without_tests(commit, runs);
    let tag = (!other.is_empty()).then(|| {
        view! {
            <span class="tag" title=format!("{} failed, though none of its tests did", other.join(", "))>
                "no test failed"
            </span>
        }
    });
    if failed.is_empty() {
        let text = if targets > 0 { format!("{targets} passed") } else { String::new() };
        return view! { <span class="muted">{text}</span>{tag} }.into_any();
    }
    view! {
        <details>
            <summary class="tests-failed">{format!("{} failed", failed.len())}</summary>
            {test_failures("Failed", &failed)}
        </details>
        {tag}
    }
    .into_any()
}

/// A square of each workflow, coloured by how its latest run went and linked to it.
fn dots(github: &GitHub, commit: &Commit, workflows: &[String], failures: &[Failure]) -> impl IntoView + use<> {
    let checks = github.checks(&commit.sha);
    workflows
        .iter()
        .map(|workflow| match commit.latest(workflow) {
            Some(latest) => {
                let again = if latest.runs > 1 { format!(", of {} runs", latest.runs) } else { String::new() };
                let title = format!("{workflow}: {}{again}", latest.outcome);
                let href = commit.run_of(workflow, failures).and_then(|id| github.run(&id)).unwrap_or_else(|| checks.clone());
                view! { <a class=outcome_class(&latest.outcome) href=href title=title></a> }.into_any()
            }
            None => view! { <span class="run none" title=format!("{workflow}: did not run")></span> }.into_any(),
        })
        .collect_view()
}

/// Each workflow which was not green, linked to the run which failed, with the jobs which did,
/// or as it concluded.
fn not_green(github: &GitHub, commit: &Commit, workflows: &[String], failures: &[Failure]) -> impl IntoView + use<> {
    let checks = github.checks(&commit.sha);
    workflows
        .iter()
        .filter(|w| commit.not_green(Some(w.as_str())))
        .map(|workflow| match model::failure_of(failures, &commit.sha, workflow) {
            Some(failure) => {
                let jobs = model::job_labels(failure);
                view! {
                    <div>
                        <a href=github
                            .run(&failure.run_id)
                            .or_else(|| github.run(&commit.worst_run(workflow)?))
                            .unwrap_or_else(|| github.checks(&commit.sha))>
                            {workflow.clone()}
                        </a>
                        {(!jobs.is_empty()).then(|| view! { <span class="jobs">{jobs.join(", ")}</span> })}
                    </div>
                }
                .into_any()
            }
            None => {
                // How it was not green, though a later run may have passed.
                let outcome = match commit.worst(workflow) {
                    Some((worst, true)) => format!("{worst}, then passed"),
                    Some((worst, false)) => worst.to_string(),
                    None => String::new(),
                };
                view! {
                    <div>
                        <a href=checks.clone()>{workflow.clone()}</a>
                        <span class="jobs">{outcome}</span>
                    </div>
                }
                .into_any()
            }
        })
        .collect_view()
}

/// The commits, of `months`, whose tests are looked for in those and the month after.
pub fn runs_table(github: &GitHub, history: &[Commit], failures: &[Failure], months: &[String], day: Option<&str>, branch: &str) -> AnyView {
    let commits = model::commits_on(history, day);
    if commits.is_empty() {
        // Noted even when there are none, so the first to come flashes.
        flash::rows(&flash::on_page("commits"), std::iter::empty::<(&str, u64)>());
        return view! { <p class="note">"There were no commits."</p> }.into_any();
    }
    let workflows = Arc::new(model::workflows_of(&commits));
    let commits: Arc<Vec<Commit>> = Arc::new(commits.into_iter().cloned().collect());
    let failures: Arc<Vec<Failure>> = Arc::new(failures.to_vec());
    let filter = CommitFilter::from_url();
    let known_runs = commits.iter().any(|c| !c.runs.is_empty());
    let test_months = model::months_and_next(months, &super::today());
    let branch = branch.to_string();

    let workflow_options = ui::named(&workflows, &filter.workflow.get_untracked().unwrap_or_default());
    let statuses = ui::options(
        &[("", "All commits"), ("bad", "Not green"), ("good", "Green")].map(|(v, l)| (v.to_string(), l.to_string())),
        &filter.status.get_untracked(),
    );
    let controls = view! {
        <div class="filters" data-filtered=move || route::with_query("", &filter.pairs())>
            <select
                aria-label="How the commits went"
                prop:value=move || filter.status.get()
                on:change:target=move |ev| {
                    filter.status.set(ev.target().value());
                    filter.shown.set(PAGE);
                }
            >
                {statuses}
            </select>
            <select
                aria-label="Workflow"
                prop:value=move || filter.workflow.get().unwrap_or_default()
                on:change:target=move |ev| {
                    let value = ev.target().value();
                    filter.workflow.set((!value.is_empty()).then_some(value));
                    filter.shown.set(PAGE);
                }
            >
                <option value="">"Any workflow"</option>
                {workflow_options}
            </select>
            {move || filter.sha.get().map(|sha| {
                let short: String = sha.chars().take(7).collect();
                view! {
                    <button class="chosen" title="Show all the commits" on:click=move |_| filter.sha.set(None)>
                        {format!("Commit {short} ✕")}
                    </button>
                }
            })}
        </div>
    };

    let github = github.clone();
    let listed = move || {
        // Whether each row changed with new data, of all the commits, whichever are shown, and
        // once the tests have loaded.
        let tested = fetch::tested(&test_months);
        let runs = tested.as_ref().map(|tested| tested.runs().collect::<Vec<_>>());
        let changed = model::commit_rows(&commits, &failures, runs.as_deref(), &branch).map(|rows| flash::rows(&flash::on_page("commits"), rows));
        let matching: Vec<&Commit> = commits.iter().filter(|c| filter.matches(c)).collect();
        let count = matching.len();
        // The workflows shown for each commit: the one chosen, or all of them.
        let shown_workflows: Vec<String> = match filter.workflow.get() {
            Some(workflow) => vec![workflow],
            None => workflows.to_vec(),
        };
        let rows = matching
            .iter()
            .take(filter.shown.get())
            .map(|commit| {
                let short = commit.short();
                let tested_commit: Commit = (*commit).clone();
                let (months, branch) = (test_months.clone(), branch.clone());
                let tested = move || {
                    fetch::tested(&months).map(|found| {
                        test_cell(&tested_commit, &model::runs_of_commit(found.runs(), &branch, &tested_commit.sha))
                    })
                };
                let kept = short.clone();
                let artifacts = move || {
                    fetch::artifacts(&kept)
                        .into_iter()
                        .map(|name| {
                            let href = fetch::data(&format!("{kept}/{}/index.html", route::encode(&name, false)));
                            view! { <a class="artifact" href=href>{name.replace('_', " ")}</a> }
                        })
                        .collect_view()
                };
                view! {
                    <tr use:flash=changed.as_ref().is_some_and(|changed| changed.contains(&commit.sha))>
                        <td class="muted">{when(&commit.date)}</td>
                        <td>{ui::sha_link(github.commit(&commit.sha), &short)}</td>
                        <td class="title" title=commit.title.clone()>{commit.title.clone()}</td>
                        <td class="dots">{dots(&github, commit, &shown_workflows, &failures)}</td>
                        <td class="not-green">{not_green(&github, commit, &shown_workflows, &failures)}</td>
                        <td class="tests">{tested}</td>
                        <td class="artifacts">{artifacts}</td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            <table class="list commits">
                <thead><tr>
                    <th>"When (UTC)"</th><th>"Commit"</th><th></th><th>"Workflows"</th>
                    <th>"Not green"</th><th>"Tests"</th><th>"In the bucket"</th>
                </tr></thead>
                <tbody>{rows}</tbody>
            </table>
            {ui::more(filter.shown, count)}
        }
    };
    let note = if known_runs {
        "Each square is a workflow, in order of name, and links to its latest run."
    } else {
        "Each square is a workflow, in order of name. This report does not have the ids of the \
         runs, so they link to the checks of the commit."
    };
    view! {
        <p class="note">{note}</p>
        {controls}
        {listed}
    }
    .into_any()
}
