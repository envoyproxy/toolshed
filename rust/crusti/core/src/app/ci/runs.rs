//! The commits of a branch in a month or on a day, with how the runs of each workflow went, what
//! failed, what the plugins have of each, as what its tests said, and what is kept of them in
//! the bucket.

use crate::app::fetch;
use crate::app::flash;
use crate::app::plugin::{self, Commits};
use crate::app::render;
use crate::app::{pager, ui};
use crate::model::{self, Commit, Failure, Links, Report, Span, when};
use crate::route;
use crate::slot;
use crate::view::{Action, Cell, Control, Dot, Head, Link, Node, Table, View, Went};
use leptos::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

/// Which commits are listed: all of them, or those which were or were not green, of all
/// workflows or of one, or the one a search found.
#[derive(Clone, Copy)]
struct CommitFilter {
    /// The start of the sha of the one commit to show.
    sha: RwSignal<Option<String>>,
    status: RwSignal<String>,
    workflow: RwSignal<Option<String>>,
}

/// What the commits are paged under: their page is `commits.page` in the URL.
const PAGED: &str = "commits";

impl CommitFilter {
    fn from_url() -> Self {
        let filter = CommitFilter {
            sha: RwSignal::new(None),
            status: RwSignal::new(String::new()),
            workflow: RwSignal::new(None),
        };
        for (name, value) in ui::query() {
            match name.as_str() {
                "sha" => filter.sha.set(Some(value)),
                "status" => filter.status.set(value),
                "workflow" => filter.workflow.set(Some(value)),
                _ => {}
            }
        }
        ui::keep_in_url(PAGED, move || filter.pairs());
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

/// The message a control of the commits sends: `set` says what to set, to `value`.
const SET: &str = "crusti/commits";

fn set(what: &str) -> Option<Action> {
    Some(Action { name: SET.into(), args: serde_json::json!({ "set": what }) })
}

fn went(outcome: &str) -> Went {
    match outcome {
        "success" => Went::Passed,
        "failure" | "timed_out" => Went::Failed,
        "cancelled" => Went::Cancelled,
        "pending" => Went::Pending,
        _ => Went::Other,
    }
}

/// A square for each workflow, coloured by how its latest run went and linked to that run.
fn dots(links: &Links, commit: &Commit, workflows: &[String], failures: &[Failure]) -> Node {
    let checks = links.checks(&commit.sha);
    let dots = workflows.iter().map(|workflow| match commit.latest(workflow) {
        Some(latest) => {
            let again = if latest.runs > 1 { format!(", of {} runs", latest.runs) } else { String::new() };
            let href = commit.run_of(workflow, failures).and_then(|id| links.run(&id)).unwrap_or_else(|| checks.clone());
            Dot { went: went(&latest.outcome), href: Some(href), title: format!("{workflow}: {}{again}", latest.outcome) }
        }
        None => Dot { went: Went::None, href: None, title: format!("{workflow}: did not run") },
    });
    Node::Dots(dots.collect())
}

/// A line for each workflow that was not green. It links to the run that failed and names
/// the jobs that failed, or says how the workflow concluded.
pub(super) fn not_green(links: &Links, commit: &Commit, workflows: &[String], failures: &[Failure]) -> View {
    let checks = links.checks(&commit.sha);
    let line = |href: String, workflow: &str, said: String| {
        let mut line = vec![Node::Link(Link { href: Some(href), text: workflow.to_string(), ..Link::default() })];
        if !said.is_empty() {
            line.push(Node::Text(format!(" {said}")));
        }
        Node::Line(line)
    };
    workflows
        .iter()
        .filter(|w| commit.not_green(Some(w.as_str())))
        .map(|workflow| match model::failure_of(failures, &commit.sha, workflow) {
            Some(failure) => {
                let href = links.run(&failure.run_id).or_else(|| links.run(&commit.worst_run(workflow)?)).unwrap_or_else(|| checks.clone());
                line(href, workflow, model::job_labels(failure).join(", "))
            }
            None => {
                // How it was not green. A later run may have passed.
                let outcome = match commit.worst(workflow) {
                    Some((worst, true)) => format!("{worst}, then passed"),
                    Some((worst, false)) => worst.to_string(),
                    None => String::new(),
                };
                line(checks.clone(), workflow, outcome)
            }
        })
        .collect()
}

/// What the table of commits is made from: a branch of a month's report, or a branch over
/// some days. It shares the report and does not copy it. The table copies the commits it
/// lists.
pub enum Runs {
    Branch(Arc<Report>, String),
    Span(Links, Arc<Span>),
}

impl Runs {
    fn links(&self) -> Links {
        match self {
            Runs::Branch(report, _) => report.links(),
            Runs::Span(links, _) => links.clone(),
        }
    }

    /// The commits and the failed runs.
    fn of(&self) -> (&[Commit], &[Failure]) {
        match self {
            Runs::Branch(report, branch) => report.branches.get(branch).map(|data| (data.history.as_slice(), data.failures.as_slice())).unwrap_or_default(),
            Runs::Span(_, span) => (&span.history, &span.failures),
        }
    }
}

/// The commits to list, and what is worked out of them once for all the rows.
struct Listed {
    links: Option<Links>,
    /// The commits, newest first.
    commits: Vec<Commit>,
    failures: Vec<Failure>,
    workflows: Vec<String>,
    /// Where each commit is in `commits`, by its sha.
    places: HashMap<String, usize>,
    known_runs: bool,
}

/// The commits, of `months`, with what the plugins have of each. `runs` gives the data, and
/// is asked again when what it read changes. The table is kept then: the filter and the
/// paging stay as they are, and only the rows that changed are drawn again.
pub fn runs_table(runs: impl Fn() -> Option<Runs> + Send + Sync + 'static, months: &[String], day: Option<&str>, branch: &str) -> AnyView {
    let on = day.map(str::to_string);
    let listed = render::derived(move || {
        let runs = runs();
        let (history, failures) = runs.as_ref().map(Runs::of).unwrap_or_default();
        let commits = model::commits_on(history, on.as_deref());
        let workflows = model::workflows_of(&commits);
        let commits: Vec<Commit> = commits.into_iter().cloned().collect();
        Arc::new(Listed {
            links: runs.as_ref().map(Runs::links),
            failures: failures.to_vec(),
            workflows,
            places: commits.iter().enumerate().map(|(at, commit)| (commit.sha.clone(), at)).collect(),
            known_runs: commits.iter().any(|commit| !commit.runs.is_empty()),
            commits,
        })
    });
    let none = move || listed.with(|listed| listed.commits.is_empty());
    let filter = CommitFilter::from_url();
    // What the plugins have of each commit.
    let columns = plugin::columns();
    // The day is read each time, so that a page left open over midnight asks for the new day.
    let of = {
        let (months, branch) = (months.to_vec(), branch.to_string());
        Arc::new(move || Commits { months: months.clone(), branch: branch.clone(), today: crate::app::day() })
    };

    // The controls are a view. Each sends a message, which changes the filter here, and
    // whatever reads the filter is drawn again.
    plugin::handle(SET, move |args| {
        let value = args.get("value");
        let chosen = value.and_then(|value| value.as_str()).unwrap_or_default().to_string();
        match args.get("set").and_then(|set| set.as_str()) {
            Some("status") => {
                filter.status.set(chosen);
            }
            Some("workflow") => {
                filter.workflow.set(Some(chosen).filter(|workflow| !workflow.is_empty()));
            }
            Some("all") => filter.sha.set(None),
            _ => {}
        }
    });
    let controls = {
        move || {
            if none() {
                return Vec::new();
            }
            let workflows = listed.with(|listed| listed.workflows.clone());
            let statuses = [("", "All commits"), ("bad", "Not green"), ("good", "Green")].map(|(value, label)| (value.to_string(), label.to_string()));
            let named = std::iter::once((String::new(), "Any workflow".to_string())).chain(workflows.iter().map(|name| (name.clone(), name.clone())));
            let mut controls = vec![
                Control::Choice { label: "How the commits went".into(), options: statuses.into(), chosen: filter.status.get(), act: set("status"), param: None },
                Control::Choice { label: "Workflow".into(), options: named.collect(), chosen: filter.workflow.get().unwrap_or_default(), act: set("workflow"), param: None },
            ];
            if let Some(sha) = filter.sha.get() {
                let short: String = sha.chars().take(7).collect();
                controls.push(Control::Button { text: format!("Commit {short} ✕"), title: "Show all the commits".into(), act: set("all"), chosen: true, hidden: false });
            }
            vec![Node::Filters { controls, query: route::with_query("", &filter.pairs()) }]
        }
    };

    let matching = Memo::new(move |_| listed.with(|listed| listed.commits.iter().filter(|c| filter.matches(c)).count()));
    let page = pager::page_of(PAGED, move || filter.pairs());
    // The rows that changed with new data, and how many times that has been worked out. It is
    // worked out over all the commits, whichever are shown, once the plugins say what they
    // show of them.
    //
    // Only the rows drawn as the data arrives flash. A row drawn later, because it was paged
    // to or a filter let it through, did not change then. So the rows count as new only until
    // the browser has drawn what the data changed.
    let new = Arc::new(AtomicBool::new(false));
    let changed = {
        let (columns, of, new) = (columns.clone(), of.clone(), new.clone());
        Memo::new(move |was: Option<&(u32, std::collections::BTreeSet<String>)>| {
            let more = plugin::shown(&columns, &of());
            let listed = listed.get();
            let rows = model::commit_rows(&listed.commits, &listed.failures, more.as_ref()).map(|rows| flash::rows(&flash::on_page("commits"), rows)).unwrap_or_default();
            if !rows.is_empty() {
                new.store(true, Ordering::Relaxed);
                let new = new.clone();
                let after = Closure::once_into_js(move || new.store(false, Ordering::Relaxed));
                let _ = crate::app::window().set_timeout_with_callback_and_timeout_and_arguments_0(after.unchecked_ref(), 0);
            }
            (was.map_or(0, |(times, _)| times + 1), rows)
        })
    };
    let named = |text: &str, name: &str| Head { text: text.into(), name: name.into(), ..Head::default() };
    let mut head = vec![named("When (UTC)", ""), named("Commit", ""), named("", "title"), named("Workflows", "dots"), named("Not green", "not-green")];
    head.extend(columns.iter().map(|column| named(column.title, column.class)));
    head.push(named("In the bucket", "artifacts"));
    let shown = move || {
        // The commits are noted even when none is shown, so that the first shown flashes.
        // Reading the memo works it out. Only tracking it would not.
        changed.with(|_| ());
        let paging = pager::paging(PAGED, matching.get(), page.get());
        listed.with(|listed| listed.commits.iter().filter(|c| filter.matches(c)).skip(paging.start()).take(paging.shown()).map(|commit| commit.sha.clone()).collect::<Vec<_>>())
    };
    // Each row is worked out on its own, because each waits on its own listing of the bucket.
    // It is worked out again when the data changes, and drawn again only if its cells did.
    let row = move |sha: &str| {
        let listed = listed.get();
        let (commit, links, failures) = (listed.commits.get(*listed.places.get(sha)?)?, listed.links.as_ref()?, &listed.failures);
        // The workflows shown for each commit: the one chosen, or all of them.
        let shown_workflows: Vec<String> = match filter.workflow.get() {
            Some(workflow) => vec![workflow],
            None => listed.workflows.clone(),
        };
        let short = commit.short();
        let artifacts = fetch::artifacts(&short).into_iter().map(|name| {
            let href = fetch::data(&format!("{short}/{}/index.html", route::encode(&name, false)));
            Node::Link(Link { href: Some(href), text: name.replace('_', " "), ..Link::default() })
        });
        let mut row = vec![
            Cell::Muted(when(&commit.date)),
            Cell::Of(vec![Node::Commit { href: links.commit(&commit.sha), sha: short.clone() }]),
            Cell::Said { of: vec![Node::Text(commit.title.clone())], title: Some(commit.title.clone()), step: None, head: false },
            Cell::Of(vec![dots(links, commit, &shown_workflows, failures)]),
            Cell::Of(not_green(links, commit, &shown_workflows, failures)),
        ];
        row.extend(columns.iter().map(|column| Cell::Of(plugin::viewed(column.plugin, slot::CELL, &serde_json::json!({ "commits": of(), "commit": commit })))));
        row.push(Cell::Of(artifacts.collect()));
        Some(row)
    };
    let listed_rows = render::live_rows(Table { head, name: "commits".into(), ..Table::default() }, shown, row, move |sha| {
        changed.with(|(times, rows)| (new.load(Ordering::Relaxed) && rows.contains(sha)).then_some(*times))
    });
    let note = move || {
        if listed.with(|listed| listed.known_runs) {
            "Each square is a workflow, in order of name, and links to its latest run."
        } else {
            "Each square is a workflow, in order of name. This report does not have the ids of the \
             runs, so they link to the checks of the commit."
        }
    };
    // The table stays when there are no commits, hidden, so that it is as it was when some come.
    view! {
        <p class="note" hidden=move || !none()>"There were no commits."</p>
        <div hidden=none>
            <p class="note">{note}</p>
            {render::live(controls)}
            {pager::live_bar(PAGED, page, move || matching.get(), move || listed.with(|listed| listed.commits.len()), false)}
            {listed_rows}
            {pager::live_bar(PAGED, page, move || matching.get(), move || listed.with(|listed| listed.commits.len()), true)}
        </div>
    }
    .into_any()
}
