//! What whoever is on-call has to do, a list at a time: of what was worked out when the data was
//! last updated, if it is known, and of what was not green on the default branch lately, from the
//! reports.

use crusti::app::fetch;
use crusti::app::store;
use crusti::model;
use crate as own;
use crate::status::{self, Failed, Inputs, Waiting};
use crate::views;
use crate::{List, VIEWED_KEY, Viewed};
use crusti::view::Node;
use leptos::prelude::*;
use std::cell::RefCell;

/// Now, to the minute. Whoever reads it is told each minute, so that ages and what is old are
/// kept up to date.
fn now() -> String {
    format!("{}:00Z", crusti::app::minute())
}

/// Reads what the status is worked out from, from what the site has fetched.
struct Fetching;

impl Inputs for Fetching {
    fn reports(&self, months: &[String]) -> Option<status::Reports> {
        // Whether there are test results is not known until JUnit has arrived, or the plugins
        // have all been loaded without it: a plugin's name is not known until it arrives.
        // Nothing is worked out without them in the meantime.
        // The reports are asked for first, so that they are fetched in the meantime.
        let reports = fetch::reports(months);
        if crusti::app::load::loading() && !self.with_tests() {
            return None;
        }
        reports.map(|reports| status::Reports { months: reports.months, problems: reports.problems })
    }

    fn tested(&self, months: &[String]) -> Option<status::Tested> {
        // All of them are asked for before any is waited for, so that they are fetched at once.
        let fetched: Vec<fetch::Fetched<crusti_junit::TestMonth>> = months.iter().map(|month| fetch::read(crusti_junit::TESTS, month)).collect();
        let mut found = status::Tested { months: Vec::new(), problems: false, missing: false };
        for (month, fetched) in months.iter().zip(fetched) {
            match fetched {
                fetch::Fetched::Loading => return None,
                fetch::Fetched::Loaded(tests) => found.months.push(tests),
                // A month need not have test results if it has no report either, because then
                // nothing in it is listed as having failed.
                fetch::Fetched::Missing => found.missing |= fetch::has_report(month),
                fetched => found.problems |= fetched.is_problem(),
            }
        }
        Some(found)
    }

    fn old(&self, kind: model::Kind, month: &str) -> bool {
        fetch::unrefreshed(kind, month)
    }

    fn has_report(&self, month: &str) -> bool {
        fetch::has_report(month)
    }

    fn with_tests(&self) -> bool {
        // JUnit is loaded after the site starts. Whatever asks this is asked again when it
        // arrives.
        crusti::app::plugin::has(crusti_junit::plugin::NAME)
    }
}

/// What failed on the default branch, as a list. It is worked out once for the header and the
/// page: the jobs that failed twice in a row change with the day, and the list with the minute.
#[derive(Clone, Copy)]
struct Failing {
    list: Memo<Option<Failed>>,
}

pub fn provide_failing() {
    let repeats = Memo::new(|_| status::repeats(&super::day(), &Fetching));
    let list = Memo::new(move |_| {
        // All of these are asked for before any is waited for, so that they are fetched at
        // once.
        let (checked, tasks, repeats) = (super::checked(), super::todo(), repeats.get());
        // When the reports were last checked shows that an old report is not out of date. The
        // task lists stand in if that cannot be had. Both are waited for, so that the reports
        // are not taken as out of date in the meantime.
        if checked.is_loading() || tasks.is_loading() {
            return None;
        }
        let heard = crate::heard(checked.loaded().map(|checked| checked.checked.as_str()), tasks.loaded().map(|tasks| tasks.generated.as_str()));
        status::failed(&now(), heard, repeats?, &Fetching)
    });
    provide_context(Failing { list });
}

/// What is failing, once it is worked out.
fn failing() -> Option<Failed> {
    expect_context::<Failing>().list.get()
}

/// The lists of what is waiting, once the task lists are fetched, or it is known they cannot
/// be.
fn waiting(now: &str) -> Option<Waiting> {
    let fetched = super::todo();
    status::waiting(now, fetched.loaded().cloned(), super::had(&fetched), fetch::unrefreshed(own::TASKS, ""))
}

/// How on-call is going overall, as the header says, once the lists of what is waiting are
/// known.
pub fn overall() -> Option<own::Status> {
    Some(status::overall(waiting(&now())?, failing()))
}

thread_local! {
    /// The pull requests waiting to be approved, if all of them are known, and when that was
    /// worked out. The view notes it, for when the reader looks at one.
    static WAITING: RefCell<(Option<Vec<String>>, String)> = const { RefCell::new((None, String::new())) };
    /// What another tab last kept, and what this tab kept in answer.
    static ANSWERED: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
}

/// Keeps which pull requests have been looked at, if that is not what is kept already.
fn keep(viewed: &Viewed, soon: bool) {
    let said = viewed.kept();
    if store::kept_now(VIEWED_KEY).as_deref() == Some(said.as_str()) {
        return;
    }
    if soon { store::keep_soon(VIEWED_KEY, said) } else { store::keep(VIEWED_KEY, &said) }
}

/// Takes the plugin's messages.
pub fn receive(name: &str, args: &serde_json::Value) {
    match name {
        // The reader opened the changes of a pull request: it has been looked at, just now.
        views::LOOK => {
            let Some(key) = args["key"].as_str() else { return };
            let mut viewed = Viewed::of(store::kept_now(VIEWED_KEY).as_deref());
            viewed.view(key, &crusti::app::today());
            let (waiting, as_of) = WAITING.with_borrow(Clone::clone);
            viewed.reconcile_with(waiting.as_deref(), &as_of, Some(key));
            keep(&viewed, false);
        }
        // Another tab kept what it had looked at. Two tabs may each have kept theirs over the
        // other's, so both are merged and kept, and neither is lost. Nothing is kept if the
        // other tab's is already the merge, so the tabs do not answer each other without end.
        store::CHANGED if args["key"] == VIEWED_KEY => {
            let mut merged = Viewed::of(args["was"].as_str());
            merged.merge(&Viewed::of(args["value"].as_str()));
            // Only as many as are kept. None is forgotten for not being waiting, because what
            // is waiting is not known here.
            merged.reconcile_with(None, "", None);
            // The other tab may drop what this tab still has, because it knows the pull
            // request is no longer waiting. This tab answers once. If the other tab then
            // keeps the same again, it meant it, and this tab takes it.
            let answer = (args["value"].as_str().unwrap_or_default().to_string(), merged.kept());
            if ANSWERED.with_borrow(|last| last.as_ref() == Some(&answer)) {
                return;
            }
            keep(&merged, false);
            ANSWERED.set(Some(answer));
        }
        _ => {}
    }
}

/// Which pull requests' changes have been looked at. `deploys` is the list of those waiting
/// to be approved, if it is known, and `all` is whether GitHub gave all of them.
fn viewed(deploys: Option<&List>, all: bool, as_of: String) -> Viewed {
    let mut viewed = Viewed::of(store::kept(VIEWED_KEY).as_deref());
    let waiting = deploys.map(List::to_look_at).filter(|_| all);
    // Only what is still waiting is kept, and never as of lists that could not be fetched,
    // or everything that was looked at would be forgotten.
    if deploys.is_some() {
        viewed.reconcile_with(waiting.as_deref(), &as_of, None);
        // A view must not change what it reads while it is made, so this is kept after.
        keep(&viewed, true);
    }
    WAITING.set((waiting, as_of));
    viewed
}

/// What there is to do: the lists to choose from and the one that is chosen, which is the one
/// `asked` for, or else the first with anything in it. It is asked for again each minute.
pub fn lists(asked: Option<&str>) -> Node {
    let now = now();
    // Not until what failed is known, so that its chip is not left out as if it were clear.
    let (Some(Waiting { tasks, of_tasks, mut lists }), Some(Failed { list: failing, said: failing_said, .. })) = (waiting(&now), failing()) else {
        return Node::Fetching("tasks".into());
    };
    let mut problems: Vec<String> = of_tasks.said().into_iter().map(String::from).collect();
    if let Some(tasks) = &tasks {
        // GitHub did not give all of them when they were made.
        problems.extend(tasks.partly().into_iter().chain(tasks.reviews_said()).map(String::from));
        // They are old, because whatever updates them has stopped.
        if tasks.stale(&now) {
            let age = model::age_since(&tasks.generated, &now);
            problems.push(format!("The task lists were last updated {age} ago, so some of what they list may already be done."));
        }
    }
    // What failed may be more than is shown, if some of the reports could not be fetched.
    problems.extend(failing_said.into_iter().map(String::from));
    let as_of = tasks.as_ref().map(|tasks| tasks.generated.clone()).unwrap_or_default();
    // What is waiting to be approved is all known only if GitHub gave all of it.
    let all = tasks.as_ref().is_some_and(|tasks| !tasks.partial.iter().any(|key| key == "deploys"));
    let viewed = viewed(lists.iter().find(|list| list.key == "deploys" && !list.unknown), all, as_of);
    lists.push(failing);
    views::task_lists(views::Lists { lists: &lists, asked, now: &now, viewed: &viewed, problems })
}
