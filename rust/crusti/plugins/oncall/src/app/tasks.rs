//! What whoever is on-call has to do, a list at a time: of what was worked out when the data was
//! last updated, if it is known, and of what was not green on the default branch lately, from the
//! reports.

use crusti::app::fetch;
use crusti::app::flash::{self, flash};
use crusti::app::render;
use crusti::app::ui;
use crusti::model;
use crusti_junit::app as junit;
use crate as own;
use crate::status::{self, Failed, Inputs, Waiting};
use crate::{Columns, Item, List, VIEWED_KEY, Viewed, chosen};
use crusti::route;
use leptos::prelude::*;

/// Now, to the minute. Whoever reads it is told each minute, so that ages and what is old are
/// kept up to date.
fn now() -> String {
    format!("{}:00Z", crusti::app::minute())
}

/// Reads what the status is worked out from, from what the site has fetched.
struct Fetching;

impl Inputs for Fetching {
    fn reports(&self, months: &[String]) -> Option<status::Reports> {
        fetch::reports(months).map(|reports| status::Reports { months: reports.months, problems: reports.problems })
    }

    fn tested(&self, months: &[String]) -> Option<status::Tested> {
        junit::tested(months).map(|tested| status::Tested { months: tested.months, problems: tested.problems, missing: tested.missing })
    }

    fn old(&self, kind: model::Kind, month: &str) -> bool {
        fetch::unrefreshed(kind, month)
    }

    fn has_report(&self, month: &str) -> bool {
        fetch::has_report(month)
    }

    fn with_tests(&self) -> bool {
        junit::there()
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
    let list = Memo::new(move |_| status::failed(&now(), repeats.get()?, &Fetching));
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
                && let Some(storage) = crusti::app::theme::storage()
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
    crusti::app::theme::storage().and_then(|storage| storage.get_item(VIEWED_KEY).ok().flatten())
}

/// The time, to the millisecond, as what was looked at is kept as of.
fn this_instant() -> String {
    crusti::app::today()
}

/// That the code of what is in a list has been looked at, as is, of what is `waiting` to be, as
/// of when that was worked out.
#[derive(Clone)]
struct Looked {
    viewed: RwSignal<Viewed>,
    /// What is waiting, if it is all known, as it is not if GitHub did not give all of it.
    waiting: Option<Vec<String>>,
    as_of: String,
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
            && let Some(storage) = crusti::app::theme::storage()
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
    let href = route::with_query(&crate::views::href(), &[("list", list.key.into())]);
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
    // A commit as it is elsewhere, linked to it with the forge's mark, then its title, or else the
    // title, linked to what it is, marked as what it is: a pull request, or an issue; then its
    // changes, if they are linked to apart from it. Following that, in this tab or another, is
    // looking at them, if what is to be done of it waits on that.
    let named = format!("Changes of {}", item.title);
    let changes = item.changes.clone().map(|href| {
        let look = match item.look_first.clone() {
            Some(own::Look::At(key)) => Some(key),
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
                // The fold stays open when the page is drawn again, as it is each minute.
                let key = item.sha.as_ref().map(|sha| format!("oncall/{sha} {} {}", note.text, note.href.as_deref().unwrap_or_default()));
                view! { <div>{mark}{text}{aside}{job_tests(note, key)}</div> }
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

/// The tests which failed of a job, if any did, as they are shown wherever they are, with
/// whether they failed of other commits, and whether it is open kept as it is looked at.
fn job_tests(job: &own::Note, key: Option<String>) -> Option<impl IntoView + use<>> {
    let count = job.tests.len() + job.more;
    (count > 0).then(|| {
        let tests = job.tests.iter().map(|test| (test.failure.clone(), test.aside.clone())).collect();
        render::view(vec![crusti_junit::views::failed_tests(tests, count, job.more(), key)])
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
pub fn tasks(asked: Option<String>, shown: RwSignal<usize>, viewed: RwSignal<Viewed>) -> AnyView {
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
    let old = |tasks: &&std::sync::Arc<own::Tasks>| tasks.stale(&now);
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
    let looked = Looked { viewed, waiting, as_of };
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
