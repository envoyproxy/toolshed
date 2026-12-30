//! The runs which failed in a month or on a day, and the jobs which failed most, which choosing
//! filters them by.

use crate::app::render;
use crate::app::{pager, ui};
use crate::model::{self, Allowed, Failure, FailureRow, Links};
use crate::route;
use crate::view::{Action, Cell, Control, Head, Node, Shade, Table, Tone};
use leptos::prelude::*;
use std::sync::Arc;

/// Which failed runs are listed: those of a workflow, those in which a job failed, and whether
/// those in which jobs that are allowed to fail did are.
#[derive(Clone, Copy)]
pub struct Filter {
    pub workflow: RwSignal<Option<String>>,
    pub job: RwSignal<Option<String>>,
    pub allowed: RwSignal<Allowed>,
}

/// What the failed runs are paged under: their page is `failures.page` in the URL.
const PAGED: &str = "failures";

impl Filter {
    /// The filter the URL has, as it is when a page is loaded or linked to, which is kept in it.
    pub fn from_url() -> Self {
        let filter = Filter {
            workflow: RwSignal::new(None),
            job: RwSignal::new(None),
            allowed: RwSignal::new(Allowed::default()),
        };
        for (name, value) in ui::query() {
            match name.as_str() {
                "workflow" => filter.workflow.set(Some(value)),
                "job" => filter.job.set(Some(value)),
                "allowed" => filter.allowed.set(Allowed::from_value(&value)),
                _ => {}
            }
        }
        ui::keep_in_url(PAGED, move || filter.pairs());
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

/// The message a view sends to choose a workflow, or a job of it, whose failed runs to list.
const CHOOSE: &str = "crusti/failed";
/// The message a control of the failed runs sends: `set` says what to set, to `value`.
const SET: &str = "crusti/failures";

fn set(what: &str) -> Option<Action> {
    Some(Action { name: SET.into(), args: serde_json::json!({ "set": what }) })
}

impl Filter {
    /// Takes the message that chooses a workflow or job. A table row carries it (`pick`), so
    /// that picking the row changes the filter, and whatever reads the filter is drawn again.
    pub fn takes_picks(self) {
        crate::app::plugin::handle(CHOOSE, move |args| {
            let said = |name: &str| args.get(name).and_then(|value| value.as_str()).map(str::to_string);
            self.choose_failed(said("workflow"), said("job"));
        });
    }

    /// The action of a row that chooses a workflow, or a job of it.
    pub fn pick(workflow: &str, job: Option<&str>) -> Action {
        Action { name: CHOOSE.into(), args: serde_json::json!({ "workflow": workflow, "job": job }) }
    }
}

/// The jobs that failed most. Picking one lists the runs it failed in. `failures` gives the
/// failed runs, and is asked again when what it read changes.
pub fn most_failed_jobs(failures: impl Fn() -> Vec<Failure> + Send + Sync + 'static, filter: Filter) -> impl IntoView {
    render::live(move || {
        let failures = failures();
        let most: Vec<(String, String, u32)> = model::most_failed(&failures.iter().collect::<Vec<_>>()).into_iter().take(15).collect();
        let max = most.first().map_or(0.0, |(_, _, count)| f64::from(*count));
        let chosen = (filter.workflow.get(), filter.job.get());
        let rows = most
            .iter()
            .map(|(workflow, job, count)| vec![Cell::Name(job.clone()), Cell::Muted(workflow.clone()), Cell::Count { text: count.to_string(), shade: Some(Shade::Failed), value: f64::from(*count), most: max }])
            .collect();
        let table = Table {
            rows,
            picks: most.iter().map(|(workflow, job, _)| Some(Filter::pick(workflow, Some(job)))).collect(),
            picked: most.iter().position(|(workflow, job, _)| chosen == (Some(workflow.clone()), Some(job.clone()))),
            pick_title: Some("List the runs in which this job failed".into()),
            ..Table::default()
        };
        vec![Node::Section { name: String::new(), of: vec![Node::Heading { text: "Failed jobs".into(), tone: Tone::Failed, state: None, why: None, href: None }, Node::Table(table)] }]
    })
}

/// The failed runs, filtered, and the controls of the filter. `failed` gives the links of the
/// repository, the runs that failed and those that failed only in jobs allowed to fail. It
/// is asked again when what it read changes. The filter and the paging stay as they are then.
pub fn failure_table(failed: impl Fn() -> Option<(Links, Vec<Failure>, Vec<Failure>)> + Send + Sync + 'static, filter: Filter) -> AnyView {
    let failed = render::derived(move || {
        let (links, failures, allowed) = failed()?;
        let rows = model::failure_rows(&failures.iter().collect::<Vec<_>>(), &allowed.iter().collect::<Vec<_>>());
        Some((links, Arc::new(rows)))
    });
    let rows = move || failed.with(|failed| failed.as_ref().map(|(_, rows)| rows.clone()).unwrap_or_default());

    // The jobs that can be chosen, of the runs that are listed.
    let job_choices = move || model::job_choices(rows().iter().filter(|row| filter.lists(row)), filter.allowed.get());
    // The controls are a view. Each sends a message, which changes the filter here, and
    // whatever reads the filter is drawn again.
    crate::app::plugin::handle(SET, move |args| {
        let value = args.get("value");
        let chosen = value.and_then(|value| value.as_str()).filter(|value| !value.is_empty()).map(str::to_string);
        match args.get("set").and_then(|set| set.as_str()) {
            Some("workflow") => filter.choose(chosen, None),
            Some("job") => filter.choose(filter.workflow.get_untracked(), chosen),
            Some("allowed") => {
                filter.allowed.set(Allowed::from_value(chosen.as_deref().unwrap_or_default()));
                // A job which is not of those listed now is no longer chosen.
                if filter.job.get_untracked().is_some_and(|job| !job_choices().contains(&job)) {
                    filter.job.set(None);
                }
            }
            Some("clear") => {
                filter.allowed.set(Allowed::default());
                filter.choose(None, None);
            }
            _ => {}
        }
    });
    let controls = move || {
        let mut workflows: Vec<String> = rows().iter().map(|row| row.workflow.clone()).collect();
        workflows.sort();
        workflows.dedup();
        let listing = |all: &str, names: &[String]| std::iter::once((String::new(), all.to_string())).chain(names.iter().map(|name| (name.clone(), name.clone()))).collect();
        let allowed = filter.allowed.get();
        let chosen = filter.workflow.get().is_some() || filter.job.get().is_some() || allowed != Allowed::default();
        let controls = vec![
            Control::Choice { label: "Workflow".into(), options: listing("All workflows", &workflows), chosen: filter.workflow.get().unwrap_or_default(), act: set("workflow"), param: None },
            Control::Choice { label: "Job".into(), options: listing("All jobs", &job_choices()), chosen: filter.job.get().unwrap_or_default(), act: set("job"), param: None },
            Control::Choice {
                label: "Jobs which are allowed to fail".into(),
                options: Allowed::ALL.map(|allowed| (allowed.value().to_string(), allowed.label().to_string())).into(),
                chosen: allowed.value().to_string(),
                act: set("allowed"),
                param: None,
            },
            Control::Button { text: "Clear".into(), title: String::new(), act: set("clear"), chosen: false, hidden: !chosen },
        ];
        vec![Node::Filters { controls, query: route::with_query("", &filter.pairs()) }]
    };

    let matching = Memo::new(move |_| rows().iter().filter(|row| filter.matches(row)).count());
    let page = pager::page_of(PAGED, move || filter.pairs());
    let listed = move || {
        let Some(links) = failed.with(|failed| failed.as_ref().map(|(links, _)| links.clone())) else { return Vec::new() };
        let rows = rows();
        let allowed = filter.allowed.get();
        let paging = pager::paging(PAGED, matching.get(), page.get());
        let shown: Vec<&FailureRow> = rows.iter().filter(|row| filter.matches(row)).skip(paging.start()).take(paging.shown()).collect();
        let body = shown
            .iter()
            .map(|row| {
                let mut jobs = Vec::new();
                for (at, (job, is_allowed)) in allowed.jobs(row).into_iter().enumerate() {
                    jobs.push(Node::Text(format!("{}{job}", if at > 0 { ", " } else { "" })));
                    if is_allowed {
                        jobs.push(Node::Tag { text: "allowed to fail".into(), title: String::new(), color: None });
                    }
                }
                vec![
                    Cell::Muted(row.when.clone()),
                    Cell::Of(vec![Node::Commit { href: links.commit(&row.sha), sha: row.sha.clone() }]),
                    Cell::Of(vec![Node::Text(row.workflow.clone())]),
                    Cell::Of(jobs),
                    Cell::Of(links.run(&row.run_id).map(|href| Node::Run { href }).into_iter().collect()),
                ]
            })
            .collect();
        let faded = shown.iter().enumerate().filter(|(_, row)| !row.is_failure).map(|(at, _)| at).collect();
        let head = ["Committed (UTC)", "Commit", "Workflow", "Failed jobs", ""].into_iter().map(|text| Head { text: text.into(), name: if text == "Failed jobs" { "jobs".into() } else { String::new() }, ..Head::default() }).collect();
        vec![Node::Table(Table { head, rows: body, name: "failures".into(), faded, ..Table::default() })]
    };
    // The bars, above and below the runs, as they can be filtered.
    let total = move || rows().len();
    let bar = move |bottom: bool| pager::live_bar(PAGED, page, move || matching.get(), total, bottom);
    // Each part is its own view, so that a change draws again only the part that reads it.
    view! { {render::live(controls)} {bar(false)} {render::live(listed)} {bar(true)} }.into_any()
}
