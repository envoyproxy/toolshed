//! What whoever is on-call has to do, a list at a time: of what was worked out when the data was
//! last updated, if it is known, and of what was not green on the default branch lately, from the
//! reports.

use super::fetch;
use super::flash::{self, flash};
use super::ui;
use crate::model::{self, Columns, Had, Item, Known, List, Report, Source, VIEWED_KEY, Viewed, chosen, known};
use crate::route::{self, Route};
use leptos::prelude::*;
use std::collections::BTreeSet;
use wasm_bindgen::JsCast;

/// The default branch, as the site has it elsewhere.
const BRANCH: &str = "main";
/// How many hours back what was not green on it is of.
const FAILING_HOURS: u32 = 24;
/// Now, to the minute, as the times of what there is to do are, which those who read it are told
/// of each minute, so that how long each has waited, and what is old, is kept as it is.
fn now() -> String {
    format!("{}:00Z", super::minute())
}

/// What failed on the default branch, as a list, worked out once for all that shows it, the
/// header and the page: of which jobs failed twice in a row, which is worked out of the reports
/// alone, and the day, as which reports they are; and of the minute, as it lists the last hours.
#[derive(Clone, Copy)]
struct Failing {
    list: Memo<Option<Failed>>,
}

/// What is failing on the default branch, as a list, how much of what it is of is known, and what
/// is said of the reports, or test results, which could not be had.
#[derive(Clone, PartialEq)]
struct Failed {
    list: List,
    known: Known,
    said: Vec<&'static str>,
}

pub fn provide_failing() {
    let repeats = Memo::new(|_| {
        let day = super::day();
        let months = model::failing_months(&day);
        let reports = fetch::reports(&months)?;
        let found: Vec<&Report> = reports.found().into_iter().map(|(_, report)| report).collect();
        let history = model::history_of(&found, BRANCH);
        // Nothing, if nothing failed twice in a row, of the reports alone, as when runs were made
        // only tells those which did apart; and else as when they were, as their test results say.
        if model::repeated(&history, BRANCH, &[], &[]).is_empty() {
            return Some(Vec::new());
        }
        let tested = fetch::tested(&model::ran_months(&format!("{day}T23:59:59Z")))?;
        let runs: Vec<&model::TestRun> = tested.runs().collect();
        Some(model::repeated(&history, BRANCH, &model::gaps(&found), &runs))
    });
    let list = Memo::new(move |_| failed(&now(), repeats.get()?));
    provide_context(Failing { list });
}

/// What is failing, once what it is of is fetched, as of `now`, of which jobs failed twice in a
/// row, `repeats`: the commits of the default branch which were not green lately, and those of
/// what is failing still, whenever they were.
fn failed(now: &str, repeats: Vec<model::Repeat>) -> Option<Failed> {
    let months = model::failing_months(now);
    let reports = fetch::reports(&months)?;
    let found: Vec<&Report> = reports.found().into_iter().map(|(_, report)| report).collect();
    let fetched: Vec<(&str, Option<&Report>)> = reports.months.iter().map(|(month, report)| (month.as_str(), report.as_deref())).collect();
    let unrefreshed = |data: fn(String) -> model::Data| move |month: &str| fetch::unrefreshed(data(month.to_string()));
    let of_reports = model::of_failing_reports(&fetched, &reports.problems, now, FAILING_HOURS, unrefreshed(model::Data::Month), fetch::has_report);
    // What the tests said, of the months of the last hours, and of the runs of the last days,
    // once it is fetched, as until it is, what is failing still is not known; and nothing, if
    // nothing failed, nor is failing.
    let history = model::history_of(&found, BRANCH);
    let (lately, recent) = (model::months_back(now, FAILING_HOURS), model::ran_months(now));
    let any = !model::failing_commits(&history, now, FAILING_HOURS, &repeats).is_empty();
    let (tested, ran) = if any { (Some(fetch::tested(&lately)?), Some(fetch::tested(&recent)?)) } else { (None, None) };
    let runs: Vec<&model::TestRun> = ran.iter().flat_map(|ran| ran.runs()).collect();
    let repeated = repeats.iter().any(|repeat| repeat.latest);
    // Which is failing still, as when the latest runs were made, which they say.
    let repeats = model::as_of(repeats, now, &runs);
    let commits = model::failing_commits(&history, now, FAILING_HOURS, &repeats);
    let had = |problems: bool, missing: bool| match (problems, missing) {
        (true, _) => Had::Failed,
        (false, true) => Had::Missing,
        (false, false) => Had::Loaded,
    };
    let old = |month: &str| unrefreshed(model::Data::Tests)(month);
    let of = |tested: &fetch::Tested, months: &[String]| had(tested.problems || months.iter().any(|month| old(month)), tested.missing);
    let of_tests = match (&tested, &ran) {
        (Some(tested), Some(ran)) => model::of_failing_tests(of(tested, &lately), of(ran, &recent), repeated),
        _ => Known::Complete,
    };
    let (all, said) = model::of_failing(of_reports, of_tests, repeated || !commits.is_empty());
    // And those of the other months of the commits listed, each on its own, as which could not
    // be had is said of the commits of it; of which those of the last days are had already.
    let before: Vec<(String, Option<fetch::Tested>)> = model::test_months(&commits, now, &lately)
        .into_iter()
        .map(|month| {
            let tested = fetch::tested(std::slice::from_ref(&month));
            (month, tested)
        })
        .collect();
    let had: Vec<(String, Option<bool>)> = before.iter().map(|(month, tested)| (month.clone(), tested.as_ref().map(|tested| !tested.problems && !tested.missing && !old(month)))).collect();
    let untested = model::untested(&commits, now, &had)?;
    let earlier = before.iter().filter(|(month, _)| !recent.contains(month)).filter_map(|(_, tested)| tested.as_ref());
    let runs: Vec<&model::TestRun> = runs.into_iter().chain(earlier.flat_map(|tested| tested.runs())).collect();
    let mut list = List::failing(&commits, BRANCH, FAILING_HOURS, now, Some(&runs), all, &repeats);
    list.untested(&untested);
    Some(Failed { list, known: all, said })
}

/// What is failing, as it is worked out once, once it is.
fn failing() -> Option<Failed> {
    expect_context::<Failing>().list.get()
}

/// The lists of what is waiting, as what they are of was had, once it is: as they are worked out
/// when the data is updated, and how much of that is known, and what was had of it, if anything.
struct Waiting {
    tasks: Option<std::sync::Arc<model::Tasks>>,
    of_tasks: Known,
    lists: Vec<List>,
}

fn waiting(now: &str) -> Option<Waiting> {
    let fetched = fetch::tasks();
    // That the lists of what is waiting could not be had, or are not there, or are not what was
    // written, rather than that there is nothing in them; and, until they are had, nothing,
    // rather than only some.
    let tasks = fetched.loaded().cloned();
    let had = match tasks.as_ref().map(|tasks| tasks.had()) {
        // As they were, as they could not be had again, or read, when they changed.
        Some(model::Had::Loaded) if fetch::unrefreshed(model::Data::Tasks) => model::Had::Partial,
        Some(had) => had,
        None => fetched.had(),
    };
    let of_tasks = known(Source::Tasks, had, true);
    if of_tasks == Known::Waiting {
        return None;
    }
    // What is had of them, if anything, as is, or as it was, which none of is shown as clear.
    let tasks = tasks.filter(|_| matches!(of_tasks, Known::Complete | Known::Partial(_)));
    // Each list, even if what is in them is not known, as that is said of each.
    let lists = match (&tasks, of_tasks.said()) {
        // None empty of which is clear if they are old, as is said above them, with how old.
        (Some(tasks), _) => model::as_known(tasks.lists(now), tasks.known_at(now, of_tasks)),
        (None, said) => model::Tasks::unknown(now, said.unwrap_or_default()),
    };
    Some(Waiting { tasks, of_tasks, lists })
}

/// How on-call is going, overall, as the header says, as `model::oncall_status` has it, once the
/// lists of what is waiting are had, or it is known that they cannot be; and of what is failing
/// only once it is known.
pub fn overall() -> Option<model::Status> {
    let mut lists = waiting(&now())?.lists;
    let known = match failing() {
        Some(failed) => {
            lists.push(failed.list);
            failed.known
        }
        None => Known::Waiting,
    };
    Some(model::oncall_status(&lists, known))
}

/// Which pull requests' changes have been looked at, from here, as they are kept in the browser,
/// if they can be; if they cannot, they are known only until the site is left, as it is had once,
/// for all of its pages. What other tabs of the site keep is added as they keep it.
#[derive(Clone, Copy)]
struct Viewing(RwSignal<Viewed>);

pub fn provide_viewed() {
    provide_context(Viewing(viewed()));
}

pub fn viewed_here() -> RwSignal<Viewed> {
    expect_context::<Viewing>().0
}

fn viewed() -> RwSignal<Viewed> {
    let viewed = RwSignal::new(Viewed::of(kept().as_deref()));
    let listening = window_event_listener(leptos::ev::storage, move |event| {
        if event.key().as_deref() == Some(VIEWED_KEY) {
            let theirs = event.new_value();
            let mut merged = viewed.get_untracked();
            merged.merge(&Viewed::of(theirs.as_deref()));
            // As many as are kept, though none is forgotten for not being waiting, as what is
            // waiting is not known here.
            merged.reconcile_with(None, "", None);
            // And kept, as two tabs may have each kept theirs over the other's, so neither is
            // lost; but not if it is as they kept it, so the tabs do not answer each other
            // without end.
            let said = merged.kept();
            if theirs.as_deref() != Some(said.as_str())
                && let Some(storage) = super::theme::storage()
            {
                let _ = storage.set_item(VIEWED_KEY, &said);
            }
            if viewed.with_untracked(|was| *was != merged) {
                viewed.set(merged);
            }
        }
    });
    on_cleanup(move || listening.remove());
    viewed
}

/// What is kept in the browser of what has been looked at, if anything is.
fn kept() -> Option<String> {
    super::theme::storage().and_then(|storage| storage.get_item(VIEWED_KEY).ok().flatten())
}

/// The time, to the millisecond, as what was looked at is kept as of.
fn this_instant() -> String {
    super::today()
}

/// That the code of what is in a list has been looked at, as is, of what is `waiting` to be, as
/// of when that was worked out.
#[derive(Clone)]
struct Looked {
    viewed: RwSignal<Viewed>,
    /// What is waiting, if it is all known, as it is not if GitHub did not give all of it.
    waiting: Option<Vec<String>>,
    as_of: String,
    /// Which of the tests which failed are unfolded, by what they are under, so they stay so as
    /// the page is drawn again, as it is each minute.
    opened: RwSignal<BTreeSet<String>>,
}

impl Looked {
    /// That it was looked at, just now.
    fn look(&self, key: &str) {
        self.keep(Some(key));
    }

    /// What has been looked at, as it is here and as other tabs have kept it, of only what is
    /// waiting, and only so many, `newest` among them if it was just looked at; which is kept,
    /// and shown, if it is not as it was.
    fn keep(&self, newest: Option<&str>) {
        let mut viewed = self.viewed.get_untracked();
        if let Some(key) = newest {
            viewed.view(key, &this_instant());
        }
        let kept = kept();
        viewed.merge(&Viewed::of(kept.as_deref()));
        viewed.reconcile_with(self.waiting.as_deref(), &self.as_of, newest);
        let said = viewed.kept();
        if kept.as_deref() != Some(said.as_str())
            && let Some(storage) = super::theme::storage()
        {
            let _ = storage.set_item(VIEWED_KEY, &said);
        }
        if self.viewed.with_untracked(|was| *was != viewed) {
            self.viewed.set(viewed);
        }
    }
}

/// A list to choose, with how many are in it.
fn chip(list: &List, current: bool) -> impl IntoView + use<> {
    let href = route::with_query(&Route::Oncall.href(), &[("list", list.key.into())]);
    let class = format!("tab {}{}", list.status.class(), if current { " current" } else { "" });
    // Only the count flashes, as the chip's colour says how the list is going.
    let count = list.count();
    let changed = flash::value(&flash::on_page(&format!("tasks {}", list.key)), &count);
    // How it is going is said, not only by its colour, to those who do not see it.
    view! {
        <a class=class href=href title=format!("{}: {}", list.name, list.why) aria-current=current.then_some("page")>
            {list.short.clone()} " (" <span use:flash=changed>{count}</span> ")"
            <span class="visually-hidden">{format!(": {}", list.why)}</span>
        </a>
    }
}

fn row(item: &Item, columns: Columns, now: &str, looked: &Looked, changed: bool) -> impl IntoView + use<> {
    // A commit as it is elsewhere, linked to it with GitHub's mark, then its title, or else the
    // title, linked to what it is, marked as what it is: a pull request, or an issue; then its
    // changes, if they are linked to apart from it. Following that, in this tab or another, is
    // looking at them, if what is to be done of it waits on that.
    let named = format!("Changes of {}", item.title);
    let changes = item.changes.clone().map(|href| {
        let look = match item.look_first.clone() {
            Some(model::Look::At(key)) => Some(key),
            _ => None,
        };
        let look = look.map(|key| {
            let looked = looked.clone();
            move || looked.look(&key)
        });
        let (on_click, on_middle) = (look.clone(), look);
        view! {
            <a
                class="changes"
                href=href
                title=named.clone()
                aria-label=named
                on:click=move |_| on_click.as_ref().map_or((), |look| look())
                on:auxclick=move |event: web_sys::MouseEvent| {
                    // Opened in another tab, by the middle button, not a menu, by the right.
                    if event.button() == 1 {
                        on_middle.as_ref().map_or((), |look| look())
                    }
                }
            >
                "(changes)"
            </a>
        }
    });
    let title = match (&item.sha, item.href.clone()) {
        (Some(sha), Some(href)) => view! { {ui::sha_link(href, sha)} " " {item.title.clone()} }.into_any(),
        (None, Some(href)) => {
            let icon = ui::icon(if item.issue { ui::ISSUE_ICON } else { ui::PULL_ICON });
            let title = view! { <a href=href>{icon}{item.title.clone()}</a> };
            // Its changes kept in view as a long title is cut short.
            match changes {
                Some(changes) => view! { <span class="with-changes">{title}{changes}</span> }.into_any(),
                None => title.into_any(),
            }
        }
        _ => item.title.clone().into_any(),
    };
    let author = columns.author.then(|| view! { <td class="author">{(!item.author.is_empty()).then(|| ui::person(&item.author))}</td> });
    let assignees = columns.assignees.then(|| view! { <td class="assignees">{item.assignees.iter().map(|login| ui::person(login)).collect_view()}</td> });
    let notes = columns.notes.then(|| {
        let notes = item
            .notes
            .iter()
            .map(|note| {
                let text = match (note.href.clone(), note.action) {
                    // Something to do, as a button, which, until what it waits on is done, does
                    // nothing, and says what is to be done first.
                    (Some(href), Some(does)) => {
                        let (item, text, viewed) = (item.clone(), note.text.clone(), looked.viewed);
                        let button = move || {
                            let (icon, text) = (ui::icon(ui::PLAY_ICON), text.clone());
                            if let Some(why) = viewed.with(|viewed| item.locked(viewed)) {
                                view! {
                                    <span class="action locked" role="link" aria-disabled="true" title=why>
                                        {icon}
                                        {text}
                                    </span>
                                }
                                .into_any()
                            } else {
                                view! { <a class="action" href=href.clone() title=does>{icon}{text}</a> }.into_any()
                            }
                        };
                        button.into_any()
                    }
                    (Some(href), None) => view! { <a href=href>{note.text.clone()}</a> }.into_any(),
                    (None, _) => note.text.clone().into_any(),
                };
                let aside = note.aside.clone().map(|aside| view! { <span class="muted">" " {aside}</span> });
                // Marked, each job which failed, as `List::failing` says: red if tests failed
                // in it, or it failed twice in a row, and orange if not, which is said, not only
                // by its colour.
                let mark = note.failed.map(|(status, why)| {
                    let class = format!("mark {}", status.text_class());
                    view! { <span class=class title=why></span><span class="visually-hidden">{format!("{why}: ")}</span> }
                });
                let opened = item.sha.as_ref().map(|sha| (looked.opened, format!("{sha} {} {}", note.text, note.href.as_deref().unwrap_or_default())));
                view! { <div>{mark}{text}{aside}{failed_tests(note, opened)}</div> }
            })
            .collect_view();
        view! { <td class="notes">{notes}</td> }
    });
    let comments = columns.comments.then(|| view! { <td class="comments">{item.comments.map(|n| n.to_string())}</td> });
    let review = columns.review.then(|| {
        let review = item.review.clone().map(|review| view! { <span class=format!("review {}", review.class)>{review.text}</span> });
        view! { <td class="review">{review}</td> }
    });
    let ci = columns.ci.then(|| {
        let ci = item.ci.clone().map(|ci| view! { <span class=format!("ci {}", ci.class) title=ci.why>{ci.text}</span> });
        view! { <td class="ci">{ci}</td> }
    });
    // How long ago it was, always, shaded by how long it has waited, if it is waiting.
    let (aged, waited) = item.aged(now);
    let class = waited.as_ref().map_or_else(|| "age".to_string(), |waited| format!("age {}", waited.class()));
    let age = view! { <td class=class title=waited.map(|waited| waited.why)>{aged}</td> };
    // Cut short, if it is long, so it is all here.
    let full = item.title.clone();
    view! {
        <tr use:flash=changed>
            <th scope="row" class="title" title=full>{title}</th>
            {author}
            {assignees}
            {comments}
            {review}
            {ci}
            {notes}
            {age}
        </tr>
    }
}

/// The tests which failed of a job, if any did, folded, as they may be many, under how many:
/// each linked to its log, or else its page, as is said over it, with the whole of its name,
/// as it may be cut short, and whether it failed of other commits.
fn failed_tests(job: &model::Note, opened: Option<(RwSignal<BTreeSet<String>>, String)>) -> Option<impl IntoView + use<>> {
    let failed = job.failed()?;
    let open = opened.as_ref().is_some_and(|(opened, key)| opened.with_untracked(|opened| opened.contains(key)));
    let toggled = move |event: web_sys::Event| {
        let now = event.target().and_then(|target| target.dyn_into::<web_sys::Element>().ok()).is_some_and(|details| details.has_attribute("open"));
        if let Some((opened, key)) = &opened {
            opened.update(|opened| if now { opened.insert(key.clone()); } else { opened.remove(key); });
        }
    };
    let tests = job.tests.iter().map(|test| {
        let aside = test.aside.clone().map(|aside| view! { <span class="muted">" · " {aside}</span> });
        view! { <li><a href=test.href.clone() title=test.title.clone()>{test.text.clone()}</a>{aside}</li> }
    });
    let more = job.more().map(|more| view! { <li class="muted">{more}</li> });
    Some(view! {
        <details class="failed-tests" open=open on:toggle=toggled>
            <summary>{failed}</summary>
            <ul>{tests.collect_view()}{more}</ul>
        </details>
    })
}

fn table(list: &List, shown: RwSignal<usize>, now: &str, looked: &Looked) -> AnyView {
    // Noted even when empty, so the first to come flashes. An item holds only what does not
    // change as the clock moves on, as its age is worked out as it is drawn.
    let keys: Vec<String> = list.items.iter().map(Item::key).collect();
    let rows = keys.iter().zip(&list.items).map(|(key, item)| (key.as_str(), model::fingerprint(item)));
    let changed = flash::rows(&flash::on_page(&format!("tasks {}", list.key)), rows);
    let count = list.items.len();
    if count == 0 {
        return view! { <p class="note">{list.empty()}</p> }.into_any();
    }
    let columns = list.columns();
    let head = |shown: bool, class: &'static str, name: &'static str| shown.then(|| view! { <th scope="col" class=class>{name}</th> });
    let rows = list.items.iter().zip(&keys).take(shown.get()).map(|(item, key)| row(item, columns, now, looked, changed.contains(key))).collect_view();
    view! {
        <div class="tasks-scroll">
        <table class=format!("list tasks {}", list.key)>
            <thead>
                <tr>
                    <th scope="col" class="title">{list.each}</th>
                    {head(columns.author, "author", "By")}
                    {head(columns.assignees, "assignees", "Assigned")}
                    {head(columns.comments, "comments", "Comments")}
                    {head(columns.review, "review", "Review")}
                    {head(columns.ci, "ci", "CI")}
                    {head(columns.notes, "notes", list.notes)}
                    <th scope="col" class="age" title=list.since>"Age"</th>
                </tr>
            </thead>
            <tbody>{rows}</tbody>
        </table>
        </div>
        {(count > shown.get()).then(|| ui::more(shown, count))}
    }
    .into_any()
}

/// What there is to do, as lists to choose from, and the one which is chosen: the one `asked`
/// for, or else the first which has anything in it.
pub fn tasks(asked: Option<String>, shown: RwSignal<usize>, viewed: RwSignal<Viewed>, opened: RwSignal<BTreeSet<String>>) -> AnyView {
    let now = now();
    // Nor until what failed is known, so that its chip is not left out, as if it were clear.
    let (Some(Waiting { tasks, of_tasks, mut lists }), Some(Failed { list: failing, said: failing_said, .. })) = (waiting(&now), failing()) else {
        return ui::fetching("tasks".into());
    };
    let unknown = of_tasks.said().map(|said| view! { <p class="note problem">{said}</p> });
    // And that GitHub did not give all of them, when they were made.
    let partly = tasks.as_ref().map(|tasks| tasks.partly().into_iter().chain(tasks.reviews_said()).collect::<Vec<_>>()).unwrap_or_default();
    let partly = partly.into_iter().map(|said| view! { <p class="note problem">{said}</p> }).collect_view();
    // That they are old, as whatever updates them has stopped, so what is in them may be done.
    let old = |tasks: &&std::sync::Arc<model::Tasks>| tasks.stale(&now);
    let stale = tasks.as_ref().filter(old).map(|tasks| {
        let age = model::age_since(&tasks.generated, &now);
        view! { <p class="note problem">{format!("The task lists were last updated {age} ago, so some of what they list may already be done.")}</p> }
    });
    let as_of = tasks.as_ref().map(|tasks| tasks.generated.clone()).unwrap_or_default();
    // What is waiting to be approved is all known only if GitHub gave all of it.
    let all_waiting = tasks.as_ref().is_some_and(|tasks| !tasks.partial.iter().any(|key| key == "deploys"));
    // What has been looked at is kept of only what is waiting, as it is now, whenever it is had,
    // and never as of lists which could not be, lest all that was looked at be forgotten.
    let deploys = lists.iter().find(|list| list.key == "deploys" && !list.unknown);
    let waiting = deploys.map(List::to_look_at).filter(|_| all_waiting);
    let looked = Looked { viewed, waiting, as_of, opened };
    if deploys.is_some() {
        looked.keep(None);
    }
    let problems = failing_said.into_iter().map(|said| view! { <p class="note problem">{said}</p> }).collect_view();
    lists.push(failing);
    let Some(list) = lists.get(chosen(&lists, asked.as_deref())) else {
        return ui::fetching("tasks".into());
    };
    let chips = lists.iter().map(|each| chip(each, each.key == list.key)).collect_view();
    view! {
        <section class="tasks">
            // Whichever list is shown, as the counts of all of them are: that the lists could not
            // be had, or are old, and that what failed may be more than is shown, if some of the
            // reports could not be had.
            {unknown}
            {partly}
            {stale}
            {problems}
            <nav class="tabs">{chips}</nav>
            <h2>{list.name.clone()}</h2>
            <p class="list-title">
                {list.about.clone()}
                {list.heed.map(|heed| view! { " " <strong>{heed}</strong> })}
            </p>
            {table(list, shown, &now, &looked)}
        </section>
    }
    .into_any()
}
