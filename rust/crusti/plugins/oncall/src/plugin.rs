//! The on-call plugin as the core loads it: what it says of itself, its page, who is on-call
//! in the header of every page, and the messages it takes.
//!
//! It reads the rotation, the task lists and when the reports were last checked, which are its
//! own, and the reports and the time, which are the core's. It asks JUnit for the runs it
//! needs of the test results, and works without them if JUnit is not there. It keeps which
//! pull requests have been looked at in the browser.

use crate as own;
use crate::status::{self, Failed, Inputs, Waiting};
use crate::views::{self, CLAIM, Showing};
use crate::{List, Rotation, VIEWED_KEY, Viewed};
use crusti_junit::{RUNS, Runs, RunsOf};
use crusti_sdk::abi::{Plugin, answered};
use crusti_sdk::data::{self, Fetched};
use crusti_sdk::slot::{self, Crumb, Message, Page};
use crusti_sdk::view::{Node, Tone, View};
use crusti_sdk::{core, model, store};
use serde_json::Value;
use std::cell::RefCell;

/// The plugin's name.
pub const NAME: &str = "oncall";

/// The rotation as a calendar, which is kept beside it, under the data.
const CALENDAR: &str = "oncall/rotation.ics";

/// The plugin: the on-call page, who is on-call in the header, and what it reads and keeps.
pub static PLUGIN: Plugin = Plugin {
    wants: &[crusti_junit::plugin::NAME],
    answers: &[
        (slot::PAGE, |args| answered(args, page)),
        (slot::CRUMBS, |args| answered(args, crumbs)),
        (slot::HEADER, |_| serde_json::to_value(badge()).ok()),
    ],
    takes: &[(views::LOOK, |args| answered(args, look)), (slot::CHANGED, |args| answered(args, changed))],
    data: &[(own::ROTATION.0, own::ROTATION_FILES.at), (own::TASKS.0, own::TASKS_FILES.at), (own::CHECKED.0, own::CHECKED_FILES.at)],
    // The header of every page needs all of these. What failed lately can be in last
    // month's report.
    preload: &[own::ROTATION.0, own::TASKS.0, own::CHECKED.0, core::REPORTS, "crusti/reports@last"],
    reads: &[core::REPORTS, core::MONTHS, core::MINUTE],
    keeps: &[VIEWED_KEY],
    section: Some((CLAIM.name, CLAIM.rest)),
    ..Plugin::named(NAME)
};

/// Now, once the core has said. The core says the minute, and whatever reads it is asked
/// again each minute, so that ages and what is old are kept up to date. This is the end of
/// that minute: a file made earlier in the same minute must not look like one from the
/// future, which is not believed (`known::true_at`).
fn now() -> Option<String> {
    core::minute().map(|minute| format!("{minute}:59Z"))
}

/// A fetch as `Had`, which on-call uses to say how much it knows.
fn had<T>(fetched: &Fetched<T>) -> own::Had {
    match fetched {
        Fetched::Loading => own::Had::Loading,
        Fetched::Missing => own::Had::Missing,
        Fetched::Unreadable => own::Had::Unreadable,
        Fetched::Failed => own::Had::Failed,
        Fetched::Loaded(_) => own::Had::Loaded,
    }
}

/// The on-call rotation. There is only one.
fn rotation() -> Fetched<Rotation> {
    data::fetched(own::ROTATION.0, "")
}

/// The on-call task list. There is only one.
fn todo() -> Fetched<own::Tasks> {
    data::fetched(own::TASKS.0, "")
}

/// When the reports were last checked. There is only one. A site need not have it.
fn checked() -> Fetched<own::Checked> {
    data::fetched(own::CHECKED.0, "")
}

/// Reads what the status is worked out from, from what the core gives and JUnit answers.
struct Given;

/// What JUnit answers when asked for some runs. None if JUnit is not there.
fn asked(of: &RunsOf) -> Option<Runs> {
    serde_json::from_value(crusti_sdk::ask::first(RUNS, &serde_json::to_value(of).ok()?)?).ok()
}

impl Inputs for Given {
    fn reports(&self, months: &[String]) -> Option<status::Reports> {
        // All of them are asked for before any is waited for, so that they are fetched at once.
        let fetched: Vec<(String, Fetched<model::Report>)> = months.iter().map(|month| (month.clone(), if self.has_report(month) { core::report(month) } else { Fetched::Missing })).collect();
        if fetched.iter().any(|(_, fetched)| fetched.is_loading()) {
            return None;
        }
        Some(status::Reports {
            problems: fetched.iter().filter(|(_, fetched)| fetched.is_problem()).map(|(month, _)| month.clone()).collect(),
            months: fetched.into_iter().map(|(month, fetched)| (month, fetched.loaded().cloned())).collect(),
        })
    }

    fn tested(&self, of: &RunsOf) -> Option<status::Tested> {
        let Some(runs) = asked(of) else {
            // JUnit went away since it was asked whether it is there. Nothing is known of the
            // test results.
            return Some(status::Tested { problems: true, ..status::Tested::default() });
        };
        if runs.fetching {
            return None;
        }
        // A month need not have test results if it has no report either, because then
        // nothing in it is listed as having failed.
        let missing = runs.missing.iter().any(|month| self.has_report(month));
        Some(status::Tested { runs: runs.runs, problems: !runs.unread.is_empty(), missing, old: !runs.old.is_empty() })
    }

    fn old_report(&self, month: &str) -> bool {
        core::old_report(month)
    }

    fn has_report(&self, month: &str) -> bool {
        // It is assumed there is one until the core says which there are.
        core::months().is_none_or(|months| months.iter().any(|has| has == month))
    }

    fn with_tests(&self) -> bool {
        // Asked for nothing, which JUnit answers at once if it is there. The core asks this
        // again when JUnit arrives or stops.
        asked(&RunsOf::default()).is_some()
    }
}

/// What failed on the default branch, as a list, once it is worked out.
fn failing(now: &str) -> Option<Failed> {
    // All of these are asked for before any is waited for, so that they are fetched at once.
    let (checked, tasks, repeats) = (checked(), todo(), status::repeats(&now[..10], &Given));
    // When the reports were last checked shows that an old report is not out of date. The
    // task lists stand in if that cannot be had. Both are waited for, so that the reports
    // are not taken as out of date in the meantime.
    if checked.is_loading() || tasks.is_loading() {
        return None;
    }
    let heard = own::heard(checked.loaded().map(|checked| checked.checked.as_str()), tasks.loaded().map(|tasks| tasks.generated.as_str()));
    status::failed(now, heard, repeats?, &Given)
}

/// The lists of what is waiting, once the task lists are fetched, or it is known they cannot
/// be.
fn waiting(now: &str) -> Option<Waiting> {
    let fetched = todo();
    status::waiting(now, fetched.loaded().cloned(), had(&fetched), data::old(own::TASKS.0, ""))
}

/// Who is on-call, in the header of every page, with how the tasks are going.
fn badge() -> View {
    let (fetched, now) = (rotation(), now());
    let Some(now) = now.filter(|_| !fetched.is_loading()) else { return Vec::new() };
    // Nobody is noted too, so that whoever is next flashes.
    let who = fetched.loaded().and_then(|rotation| rotation.oncall(&now[..10])).unwrap_or_default().to_string();
    // How the tasks are going is only worked out when there is somebody to show it for. Both
    // are asked for before either is waited for.
    let status = if who.is_empty() {
        None
    } else {
        let (waiting, failing) = (waiting(&now), failing(&now));
        waiting.map(|waiting| status::overall(waiting, failing, &now))
    };
    vec![views::badge(&who, status)]
}

/// The steps to the page.
fn crumbs(_: &Page) -> Option<Vec<Crumb>> {
    Some(vec![("on-call".into(), None)])
}

/// The page: who is on-call, then what they have to do, or the rotation as a calendar or a
/// list of shifts.
fn page(of: &Page) -> Option<View> {
    let mut page = vec![Node::Title { text: "On-call maintainer".into(), code: false, literal: None }];
    let (fetched, now) = (rotation(), now());
    let Some(now) = now else {
        page.push(Node::Fetching("the rotation".into()));
        return Some(page);
    };
    let today = &now[..10];
    let this = &today[..7];
    // Everything above the tabs is one place in the view, so what is after it keeps its place
    // when a problem comes or goes, and is not drawn again.
    let mut above = Vec::new();
    match fetched.loaded() {
        None => above.push(match own::known(own::Source::Rotation, had(&fetched), true).said() {
            None => Node::Fetching("the rotation".into()),
            Some(said) => Node::Note { text: said.into(), tone: Tone::Nothing },
        }),
        Some(rotation) => {
            // It is as it was, if it could not be fetched or read when it changed.
            let old = data::old(own::ROTATION.0, "").then(|| own::known(own::Source::Rotation, own::Had::Partial, true).said()).flatten();
            above.extend(old.into_iter().map(String::from).chain(rotation.problems()).map(Node::problem));
            above.push(views::headline(rotation.turn(today), rotation.first(today)));
        }
    }
    page.push(Node::Group(above));
    let showing = Showing::asked(&of.query, this);
    page.push(views::tabs(&showing, this));
    let about = |rotation: &Rotation| views::about(format!("{}{CALENDAR}", of.data), rotation.source.clone().filter(|source| own::is_web(source)));
    match (&showing, fetched.loaded()) {
        (Showing::Tasks, _) => {
            let asked = of.query.iter().find(|(name, _)| name == "list").map(|(_, list)| list.as_str());
            page.push(lists(asked, &now));
        }
        (Showing::Calendar(month), Some(rotation)) => {
            page.extend(views::calendar(rotation, month, today));
            page.push(about(rotation));
        }
        (Showing::Shifts, Some(rotation)) => {
            page.extend(views::shifts(rotation, today));
            page.push(about(rotation));
        }
        _ => {}
    }
    Some(page)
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
    if store::kept(VIEWED_KEY).as_deref() != Some(said.as_str()) {
        store::keep(VIEWED_KEY, &said, soon);
    }
}

/// The reader opened the changes of a pull request: it has been looked at, just now.
fn look(message: &Message) -> Option<Value> {
    let key = message.args["key"].as_str()?;
    let mut viewed = Viewed::of(store::kept(VIEWED_KEY).as_deref());
    viewed.view(key, &message.now);
    let (waiting, as_of) = WAITING.with_borrow(Clone::clone);
    viewed.reconcile_with(waiting.as_deref(), &as_of, Some(key));
    keep(&viewed, false);
    None
}

/// Another tab kept what it had looked at. Two tabs may each have kept theirs over the
/// other's, so both are merged and kept, and neither is lost. Nothing is kept if the other
/// tab's is already the merge, so the tabs do not answer each other without end.
fn changed(message: &Message) -> Option<Value> {
    let args = &message.args;
    if args["key"] != VIEWED_KEY {
        return None;
    }
    let mut merged = Viewed::of(args["was"].as_str());
    merged.merge(&Viewed::of(args["value"].as_str()));
    // Only as many as are kept. None is forgotten for not being waiting, because what is
    // waiting is not known here.
    merged.reconcile_with(None, "", None);
    // The other tab may drop what this tab still has, because it knows the pull request is
    // no longer waiting. This tab answers once. If the other tab then keeps the same again,
    // it meant it, and this tab takes it.
    let answer = (args["value"].as_str().unwrap_or_default().to_string(), merged.kept());
    if ANSWERED.with_borrow(|last| last.as_ref() == Some(&answer)) {
        return None;
    }
    // The core says what the other tab kept after this, so this is kept over it here first.
    store::keep(VIEWED_KEY, &merged.kept(), false);
    ANSWERED.set(Some(answer));
    None
}

/// Which pull requests' changes have been looked at. `deploys` is the list of those waiting
/// to be approved, if it is known, and `all` is whether GitHub gave all of them.
fn viewed(deploys: Option<&List>, all: bool, as_of: String) -> Viewed {
    let mut viewed = Viewed::of(store::kept(VIEWED_KEY).as_deref());
    let waiting = deploys.map(List::to_look_at).filter(|_| all);
    // Only what is still waiting is kept, and never as of lists that could not be fetched,
    // or everything that was looked at would be forgotten. Nor before the core has said what
    // is kept, or it would be kept over.
    if deploys.is_some() && store::known(VIEWED_KEY) {
        viewed.reconcile_with(waiting.as_deref(), &as_of, None);
        // A view must not change what it reads while it is made, so this is kept after.
        keep(&viewed, true);
    }
    WAITING.set((waiting, as_of));
    viewed
}

/// What there is to do: the lists to choose from and the one that is chosen, which is the one
/// `asked` for, or else the first with anything in it. It is asked for again each minute.
fn lists(asked: Option<&str>, now: &str) -> Node {
    // Both are asked for before either is waited for. Nothing is shown until what failed is
    // known, so that its chip is not left out as if it were clear.
    let (waiting, failing) = (waiting(now), failing(now));
    let (Some(Waiting { tasks, of_tasks, mut lists }), Some(Failed { list: failing, said: failing_said, .. })) = (waiting, failing) else {
        return Node::Fetching("tasks".into());
    };
    let mut problems: Vec<String> = of_tasks.said().into_iter().map(String::from).collect();
    if let Some(tasks) = &tasks {
        // GitHub did not give all of them when they were made.
        problems.extend(tasks.partly().into_iter().chain(tasks.reviews_said()).map(String::from));
        // They are old, because whatever updates them has stopped.
        if tasks.stale(now) {
            let age = model::age_since(&tasks.generated, now);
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
    views::task_lists(views::Lists { lists: &lists, asked, now, viewed: &viewed, problems })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crusti_sdk::data::Given;
    use serde_json::json;

    /// A rotation of three, from the end of November 2026.
    const ROTATION: &str = r#"{"start_date": "2026-11-29", "updated": "2026-12-01", "rotation": ["ann", "bob", "cat"]}"#;

    fn give(kind: &str, key: &str, file: &str) {
        data::give(kind, key, Given::Loaded(file.into()));
    }

    fn asked_page(query: &[(&str, &str)]) -> View {
        let query: Vec<(&str, &str)> = query.to_vec();
        let page = json!({ "rest": "", "query": query, "data": "https://data.example/", "months": ["2026-12"], "year": 2026, "today": "2026-12-12" });
        serde_json::from_value(PLUGIN.ask(slot::PAGE, &page).unwrap()).unwrap()
    }

    fn has(view: &View, of: impl Fn(&Node) -> bool) -> bool {
        view.iter().any(of)
    }

    #[test]
    fn it_says_what_it_fills_reads_and_keeps() {
        let manifest = PLUGIN.manifest();
        assert_eq!((manifest.name.as_str(), manifest.wants), ("oncall", vec!["junit".to_string()]));
        assert_eq!(manifest.answers, [slot::PAGE, slot::CRUMBS, slot::HEADER]);
        assert_eq!(manifest.takes, ["oncall/look", slot::CHANGED]);
        let data: Vec<(&str, &str)> = manifest.data.iter().map(|data| (data.kind.as_str(), data.at.as_str())).collect();
        assert_eq!(data, [("oncall/rotation", "oncall/rotation"), ("oncall/tasks", "oncall/tasks"), ("oncall/checked", "stats/checked")]);
        assert_eq!(manifest.reads, [core::REPORTS, core::MONTHS, core::MINUTE]);
        assert_eq!(manifest.preload, ["oncall/rotation", "oncall/tasks", "oncall/checked", "crusti/reports", "crusti/reports@last"]);
        assert_eq!(manifest.keeps, [VIEWED_KEY]);
        assert_eq!(manifest.section.map(|section| (section.name, section.rest)), Some(("oncall".to_string(), false)));
    }

    #[test]
    fn the_header_and_the_page_wait_for_the_time_and_the_rotation() {
        let header = || serde_json::from_value::<View>(PLUGIN.ask(slot::HEADER, &json!({})).unwrap()).unwrap();
        data::read();
        assert!(header().is_empty());
        // What it read is what the core then gives.
        let read = data::read();
        assert!(read.contains(&(core::MINUTE.to_string(), String::new())) && read.contains(&("oncall/rotation".to_string(), String::new())), "{read:?}");
        assert!(has(&asked_page(&[]), |node| matches!(node, Node::Fetching(_))));
        give(core::MINUTE, "", "\"2026-12-12T15:04\"");
        assert!(header().is_empty());
        give("oncall/rotation", "", ROTATION);
        // Who is on-call is said at once. How the tasks are going waits for the task lists.
        let said = header();
        assert!(matches!(&said[..], [Node::Status(status)] if status.person == "bob" && status.state.is_none()), "{said:?}");
        // The calendar and the shifts need only the rotation.
        let calendar = asked_page(&[("view", "calendar")]);
        assert!(has(&calendar, |node| matches!(node, Node::Calendar(weeks) if weeks.len() == 5)), "{calendar:?}");
        assert!(has(&calendar, |node| matches!(node, Node::About(said) if said.iter().any(|node| matches!(node, Node::Link(link) if link.href.as_deref() == Some("https://data.example/oncall/rotation.ics"))))));
        assert!(has(&asked_page(&[("view", "shifts")]), |node| matches!(node, Node::Table(_))));
        // The tasks wait for the task lists and the reports.
        assert!(has(&asked_page(&[]), |node| matches!(node, Node::Fetching(what) if what == "tasks")));
        let crumbs: Vec<Crumb> = serde_json::from_value(PLUGIN.ask(slot::CRUMBS, &json!({})).unwrap()).unwrap();
        assert_eq!(crumbs, [("on-call".to_string(), None)]);
    }

    #[test]
    fn the_tasks_are_shown_without_junit_once_everything_is_given() {
        give(core::MINUTE, "", "\"2026-12-12T15:04\"");
        give(core::MONTHS, "", "[\"2026-12\"]");
        give("oncall/rotation", "", ROTATION);
        give("oncall/tasks", "", r#"{"generated": "2026-12-12T15:00:00Z", "repo": "o/r", "unassigned": [], "stalled": [], "triage": [], "deploys": []}"#);
        data::give("oncall/checked", "", Given::Missing);
        give(core::REPORTS, "2026-12", r#"{"repo": "o/r", "period": "2026-12", "generated": "2026-12-12T15:00:00Z", "since": "2026-12-01T00:00:00Z", "until": "2027-01-01T00:00:00Z", "branches": {}}"#);
        data::give(core::REPORTS, "2026-11", Given::Missing);
        // Nothing answers `junit/runs` here, so the list is from the reports alone.
        let page = asked_page(&[]);
        assert!(!has(&page, |node| matches!(node, Node::Fetching(_))), "{page:?}");
        assert!(has(&page, |node| matches!(node, Node::Group(above) if above.iter().any(|node| matches!(node, Node::Tabs(_))))) || has(&page, |node| matches!(node, Node::Tabs(_))));
        let said: View = serde_json::from_value(PLUGIN.ask(slot::HEADER, &json!({})).unwrap()).unwrap();
        assert!(matches!(&said[..], [Node::Status(status)] if status.state.is_some()), "{said:?}");
    }

    // The core says the minute, and the task lists may be made later in it.
    #[test]
    fn task_lists_made_this_minute_show_that_an_old_report_is_not_out_of_date() {
        let said = |tasks: &str| {
            give(core::MINUTE, "", "\"2026-12-12T15:04\"");
            give(core::MONTHS, "", "[\"2026-12\"]");
            give("oncall/rotation", "", ROTATION);
            give("oncall/tasks", "", &format!(r#"{{"generated": "{tasks}", "repo": "o/r", "unassigned": [], "stalled": [], "triage": [], "deploys": []}}"#));
            data::give("oncall/checked", "", Given::Missing);
            give(core::REPORTS, "2026-12", r#"{"repo": "o/r", "period": "2026-12", "generated": "2026-12-11T15:00:00Z", "since": "2026-12-01T00:00:00Z", "until": "2027-01-01T00:00:00Z", "branches": {}}"#);
            data::give(core::REPORTS, "2026-11", Given::Missing);
            serde_json::to_string(&asked_page(&[])).unwrap()
        };
        assert!(!said("2026-12-12T15:04:30Z").contains("out of date"));
        // Task lists as old as the report show nothing.
        assert!(said("2026-12-11T15:00:00Z").contains("The reports are out of date"));
    }

    #[test]
    fn a_pull_request_that_was_looked_at_is_kept() {
        data::give(core::KEPT, VIEWED_KEY, Given::Missing);
        assert_eq!(PLUGIN.ask(views::LOOK, &json!({ "args": { "key": "7@abc" }, "now": "2026-12-12T15:04:05.678Z" })), None);
        let kept = Viewed::of(store::kept(VIEWED_KEY).as_deref());
        assert!(kept.has("7@abc"), "{:?}", store::kept(VIEWED_KEY));
        // What another tab kept is merged with what this one had.
        let theirs = r#"{"8@def":"2026-12-12T15:05:00.000Z"}"#;
        PLUGIN.ask(slot::CHANGED, &json!({ "args": { "key": VIEWED_KEY, "was": store::kept(VIEWED_KEY), "value": theirs }, "now": "2026-12-12T15:05:01.000Z" }));
        let merged = Viewed::of(store::kept(VIEWED_KEY).as_deref());
        assert!(merged.has("7@abc") && merged.has("8@def"), "{:?}", store::kept(VIEWED_KEY));
        // A message about another key, or with no key, changes nothing.
        let before = store::kept(VIEWED_KEY);
        PLUGIN.ask(slot::CHANGED, &json!({ "args": { "key": "other", "value": "{}" }, "now": "" }));
        PLUGIN.ask(views::LOOK, &json!({ "args": {}, "now": "" }));
        assert_eq!(store::kept(VIEWED_KEY), before);
    }
}
