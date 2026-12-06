//! The runs which failed in a month or on a day, and the jobs which failed most, which choosing
//! filters them by.

use super::ui::{self, PAGE};
use crate::model::{self, Allowed, Failure, FailureRow, GitHub};
use crate::route;
use leptos::prelude::*;
use std::sync::Arc;

/// Which failed runs are listed: those of a workflow, those in which a job failed, and whether
/// those in which jobs that are allowed to fail did are.
#[derive(Clone, Copy)]
pub struct Filter {
    pub workflow: RwSignal<Option<String>>,
    pub job: RwSignal<Option<String>>,
    pub allowed: RwSignal<Allowed>,
    /// How many of them are listed.
    pub shown: RwSignal<usize>,
}

impl Filter {
    /// The filter the URL has, as it is when a page is loaded or linked to, which is kept in it.
    pub fn from_url() -> Self {
        let filter = Filter {
            workflow: RwSignal::new(None),
            job: RwSignal::new(None),
            allowed: RwSignal::new(Allowed::default()),
            shown: RwSignal::new(PAGE),
        };
        for (name, value) in ui::query() {
            match name.as_str() {
                "workflow" => filter.workflow.set(Some(value)),
                "job" => filter.job.set(Some(value)),
                "allowed" => filter.allowed.set(Allowed::from_value(&value)),
                _ => {}
            }
        }
        ui::keep_in_url(move || filter.pairs());
        filter
    }

    fn pairs(&self) -> Vec<(&'static str, String)> {
        vec![
            ("workflow", self.workflow.get().unwrap_or_default()),
            ("job", self.job.get().unwrap_or_default()),
            ("allowed", self.allowed.get().value().to_string()),
        ]
    }

    pub fn choose(&self, workflow: Option<String>, job: Option<String>) {
        self.workflow.set(workflow);
        self.job.set(job);
        self.shown.set(PAGE);
    }

    /// Chooses a workflow or job of those which failed their runs, which are not listed with only
    /// those allowed to fail.
    pub fn choose_failed(&self, workflow: Option<String>, job: Option<String>) {
        if self.allowed.get_untracked() == Allowed::Only {
            self.allowed.set(Allowed::default());
        }
        self.choose(workflow, job);
    }

    /// Whether a run is listed, whichever job is chosen.
    fn lists(&self, row: &FailureRow) -> bool {
        self.allowed.with(|a| a.lists(row)) && self.workflow.with(|w| w.as_ref().is_none_or(|w| *w == row.workflow))
    }

    fn matches(&self, row: &FailureRow) -> bool {
        let allowed = self.allowed.get();
        self.lists(row)
            && self.job.with(|j| j.as_ref().is_none_or(|j| allowed.jobs(row).iter().any(|(job, _)| job == j)))
    }
}

/// The jobs which failed most, each of which lists the runs it failed in.
pub fn most_failed_jobs(failures: &[&Failure], filter: Filter) -> impl IntoView + use<> {
    let most = model::most_failed(failures);
    let max = most.first().map_or(0.0, |(_, _, count)| f64::from(*count));
    let rows = most
        .into_iter()
        .take(15)
        .map(|(workflow, job, count)| {
            let chosen = (workflow.clone(), job.clone());
            let picked = chosen.clone();
            view! {
                <tr
                    class=move || {
                        let this = (Some(picked.0.clone()), Some(picked.1.clone()));
                        if (filter.workflow.get(), filter.job.get()) == this { "pick picked" } else { "pick" }
                    }
                    title="List the runs in which this job failed"
                    on:click=move |_| filter.choose_failed(Some(chosen.0.clone()), Some(chosen.1.clone()))
                >
                    <th>{job}</th>
                    <td class="muted">{workflow}</td>
                    {ui::shaded(ui::Shade::Failed, count.to_string(), f64::from(count), max)}
                </tr>
            }
        })
        .collect_view();
    view! {
        <section>
            <h2 class="failed">"Failed jobs"</h2>
            <table class="list"><tbody>{rows}</tbody></table>
        </section>
    }
}

/// The failed runs, filtered, and the controls of the filter.
pub fn failure_table(github: &GitHub, failures: &[&Failure], allowed: &[&Failure], filter: Filter) -> AnyView {
    let rows = Arc::new(model::failure_rows(failures, allowed));
    if rows.is_empty() {
        return view! { <p class="note">"None."</p> }.into_any();
    }
    let mut workflows: Vec<String> = rows.iter().map(|row| row.workflow.clone()).collect();
    workflows.sort();
    workflows.dedup();

    // The jobs that can be chosen, of the runs that are listed.
    let job_choices = {
        let rows = rows.clone();
        move || model::job_choices(rows.iter().filter(|row| filter.lists(row)), filter.allowed.get())
    };
    let choices = job_choices.clone();
    let controls = view! {
        <div class="filters" data-filtered=move || route::with_query("", &filter.pairs())>
            <select
                aria-label="Workflow"
                prop:value=move || filter.workflow.get().unwrap_or_default()
                on:change:target=move |ev| {
                    let value = ev.target().value();
                    filter.choose((!value.is_empty()).then_some(value), None);
                }
            >
                <option value="">"All workflows"</option>
                {ui::named(&workflows, &filter.workflow.get_untracked().unwrap_or_default())}
            </select>
            <select
                aria-label="Job"
                prop:value=move || filter.job.get().unwrap_or_default()
                on:change:target=move |ev| {
                    let value = ev.target().value();
                    filter.choose(filter.workflow.get_untracked(), (!value.is_empty()).then_some(value));
                }
            >
                <option value="">"All jobs"</option>
                {move || ui::named(&choices(), &filter.job.get_untracked().unwrap_or_default())}
            </select>
            <select
                aria-label="Jobs which are allowed to fail"
                prop:value=move || filter.allowed.get().value()
                on:change:target=move |ev| {
                    filter.allowed.set(Allowed::from_value(&ev.target().value()));
                    filter.shown.set(PAGE);
                    // A job which is not of those listed now is no longer chosen.
                    if filter.job.get_untracked().is_some_and(|job| !job_choices().contains(&job)) {
                        filter.job.set(None);
                    }
                }
            >
                {ui::options(
                    &Allowed::ALL.map(|a| (a.value().to_string(), a.label().to_string())),
                    filter.allowed.get_untracked().value(),
                )}
            </select>
            <button
                class=move || {
                    let chosen = filter.workflow.get().is_some()
                        || filter.job.get().is_some()
                        || filter.allowed.get() != Allowed::default();
                    if chosen { "" } else { "hidden" }
                }
                on:click=move |_| {
                    filter.allowed.set(Allowed::default());
                    filter.choose(None, None);
                }
            >"Clear"</button>
        </div>
    };

    let github = github.clone();
    let listed = move || {
        let allowed = filter.allowed.get();
        let matching: Vec<&FailureRow> = rows.iter().filter(|row| filter.matches(row)).collect();
        let count = matching.len();
        let body = matching
            .iter()
            .take(filter.shown.get())
            .map(|row| {
                let jobs = allowed
                    .jobs(row)
                    .into_iter()
                    .map(|(job, is_allowed)| {
                        view! {
                            <span class="job">{job.to_string()}</span>
                            {is_allowed.then(|| view! { <span class="tag">"allowed to fail"</span> })}
                        }
                    })
                    .collect_view();
                view! {
                    <tr class=if row.is_failure { "" } else { "allowed" }>
                        <td class="muted">{row.when.clone()}</td>
                        <td>{ui::sha_link(github.commit(&row.sha), &row.sha)}</td>
                        <td>{row.workflow.clone()}</td>
                        <td class="jobs">{jobs}</td>
                        <td>{github.run(&row.run_id).map(ui::run_link)}</td>
                    </tr>
                }
            })
            .collect_view();
        view! {
            <table class="list failures">
                <thead><tr><th>"Committed (UTC)"</th><th>"Commit"</th><th>"Workflow"</th><th>"Failed jobs"</th><th></th></tr></thead>
                <tbody>{body}</tbody>
            </table>
            {ui::more(filter.shown, count)}
        }
    };
    view! { {controls} {listed} }.into_any()
}
