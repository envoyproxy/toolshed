//! Who is on-call, and who will be: as a calendar of a month, or as a list of shifts.

use crusti::app::fetch::{self, Fetched, Of};
use crusti::app::flash::{self, flash};
use crusti::app::pages::Section;
use crusti::app::plugin::Plugin;
use crusti::app::{day, files, ui};
use crusti::model::{self, is_month, month_step, period_name, short_day};
use crate as own;
use crate::{Rotation, Shift, Turn};
use crusti::route::{self, Claim};
use crusti::view::Node;
use leptos::prelude::*;

pub mod tasks;

/// The rotation as a calendar, which is kept beside it, under the data.
const CALENDAR: &str = "oncall/rotation.ics";

/// Someone, by their login, linked to them on the forge.
fn person(login: &str) -> AnyView {
    ui::person(login)
}

/// Whose days a shift is of, if they are someone else's, and why, if that is said.
/// A shift in words, for those who are not shown which days it is under.
fn said(shift: &Shift) -> String {
    let days = if shift.start == shift.last {
        short_day(&shift.start)
    } else {
        format!("{} to {}", short_day(&shift.start), short_day(&shift.last))
    };
    let why = why(shift);
    format!("{} is on-call {days}{}{why}", shift.oncall, if why.is_empty() { "" } else { ", " })
}

fn why(shift: &Shift) -> String {
    match (&shift.covering, &shift.reason) {
        (Some(covering), Some(reason)) => format!("for {covering}: {reason}"),
        (Some(covering), None) => format!("for {covering}"),
        (None, Some(reason)) => reason.clone(),
        (None, None) => String::new(),
    }
}

/// Who is on-call now, until when, and who is after them.
fn headline(turn: Option<Turn>, first: Option<(String, Shift)>) -> impl IntoView + use<> {
    let Some(Turn { now, then }) = turn else {
        // Whoever is first, if it has not started.
        let first = first.map(|(from, first)| view! { " From " {short_day(&from)} " it is " {person(&first.oncall)} "." });
        return view! { <p class="headline">"Nobody is on-call today." {first}</p> }.into_any();
    };
    let covering = now.covering.clone().map(|covering| view! { ", today for " {person(&covering)} });
    // Until whoever is after them, if anybody ever is.
    let until = then.as_ref().map(|(until, _)| view! { " until " {short_day(until)} });
    let then = then.map(|(_, next)| view! { " Then " {person(&next.oncall)} "." });
    view! {
        <p class="headline">
            <span class="badge rate-100">{person(&now.oncall)}</span>
            " is on-call" {until} {covering} "." {then}
        </p>
    }
    .into_any()
}

/// How many hues there are for those in the rotation, which `style.css` has as `hue-1` and on.
const HUES: usize = 8;

/// What is shown under who is on-call: what they have to do, unless the URL asks for a calendar
/// of a month, or the list of shifts.
#[derive(Clone, PartialEq)]
enum Showing {
    Tasks,
    Calendar(String),
    Shifts,
}

impl Showing {
    /// As the URL asks, of this month (`YYYY-MM`): what is to be done unless it asks for the
    /// calendar, or a month of it, or the shifts.
    fn asked(query: &[(String, String)], this: &str) -> Showing {
        let asked = |name: &str| query.iter().find(|(asked, _)| asked == name).map(|(_, value)| value.as_str());
        let month = asked("month").filter(|month| is_month(month));
        match (asked("view"), month) {
            (Some("shifts"), _) => Showing::Shifts,
            (Some("calendar"), _) | (None, Some(_)) => Showing::Calendar(month.unwrap_or(this).to_string()),
            _ => Showing::Tasks,
        }
    }

    /// Where it is, which for what is to be done is the page itself.
    fn href(&self, this: &str) -> String {
        let (view, month) = match self {
            Showing::Tasks => ("", ""),
            Showing::Calendar(month) => ("calendar", if month == this { "" } else { month.as_str() }),
            Showing::Shifts => ("shifts", ""),
        };
        route::with_query(&href(), &[("view", view.into()), ("month", month.into())])
    }
}

/// A month as a calendar: its weeks, each from a Sunday, with whose days they are under them.
fn calendar(rotation: &Rotation, month: &str, today: &str) -> AnyView {
    let weeks = rotation
        .calendar(month)
        .into_iter()
        .map(|(sunday, week)| {
            let days = (0..7)
                .map(|day| model::day_step_by(&sunday, day))
                .map(|day| {
                    let class = match (day == today, day.starts_with(month)) {
                        (true, _) => "date today",
                        (false, true) => "date",
                        (false, false) => "date other",
                    };
                    view! { <span class=class title=short_day(&day)>{day[8..].trim_start_matches('0').to_string()}</span> }
                })
                .collect_view();
            let shifts = week
                .iter()
                .map(|shift| {
                    let overridden = shift.covering.is_some() || shift.reason.is_some();
                    // In the hue of whoever it is, if they are in the rotation, and of no hue if not.
                    let hue = rotation.hue(&shift.oncall, HUES).map(|hue| format!(" hue-{}", hue + 1)).unwrap_or_default();
                    let when = if shift.has(today) {
                        " now"
                    } else if shift.last.as_str() < today {
                        " past"
                    } else {
                        ""
                    };
                    let class = format!("shift{when}{}{hue}", if overridden { " overridden" } else { "" });
                    // Under its days, which are not all of the week's if it is not known from its first.
                    let from = model::day_number(&shift.start).zip(model::day_number(&sunday)).map_or(1, |(start, sunday)| start - sunday + 1);
                    view! {
                        <span
                            class=class
                            style=format!("grid-column: {from} / span {}", shift.days())
                            title=why(shift)
                            role="group"
                            aria-label=said(shift)
                        >
                            {person(&shift.oncall)}
                        </span>
                    }
                })
                .collect_view();
            view! { <div class="week">{days}{shifts}</div> }
        })
        .collect_view();
    // To the months around it, but not to one before the rotation is known from.
    let known_from = rotation.known_from().unwrap_or_default();
    let step = |by: i32| {
        let to = month_step(month, by);
        (by > 0 || known_from.get(..7).is_some_and(|known| to.as_str() >= known)).then(|| (Showing::Calendar(to.clone()).href(&today[..7]), period_name(&to, None)))
    };
    let weekdays = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"].map(|name| view! { <span>{name}</span> }).collect_view();
    view! {
        {ui::title_bar(period_name(month, None), step(-1), step(1))}
        <div class="calendar">
            <div class="week weekdays">{weekdays}</div>
            {weeks}
        </div>
    }
    .into_any()
}

/// The shifts from today, for as long as it takes everyone to have had one.
fn shifts(rotation: &Rotation, shown: RwSignal<usize>, today: &str) -> AnyView {
    let shifts = rotation.coming(today);
    let now = shifts.iter().find(|shift| shift.has(today));
    let count = shifts.len();
    let rows = shifts
        .iter()
        .take(shown.get())
        .map(|shift| {
            let class = if Some(shift) == now { "now" } else { "" };
            view! {
                <tr class=class>
                    <td>{short_day(&shift.start)}</td>
                    <td>{short_day(&shift.last)}</td>
                    <th>{person(&shift.oncall)}</th>
                    <td class="muted">{why(shift)}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        {(count > 0).then(|| view! {
            <table class="list shifts">
                <thead><tr><th>"From"</th><th>"To"</th><th>"On-call"</th><th></th></tr></thead>
                <tbody>{rows}</tbody>
            </table>
            {ui::more(shown, count)}
        })}
    }
    .into_any()
}

/// Where it is: `#/oncall`, with nothing after it.
pub const CLAIM: Claim = Claim { name: "oncall", rest: false };

/// The widget that is its page. On-call still draws its page itself.
const PAGE: &str = "oncall/page";

/// The link to it.
pub fn href() -> String {
    CLAIM.href("").unwrap_or_default()
}

/// The on-call rotation.
const ROTATION: Of<Rotation> = Of::new(own::ROTATION);
/// The on-call task list.
const TASKS: Of<own::Tasks> = Of::new(own::TASKS);

/// The on-call plugin. It registers the on-call page, the header badge, and its two data kinds.
/// At startup it sets up the "viewed" and "failing" state that its pages share. It fills none
/// of the slots on CI's pages.
pub fn plugin() -> Plugin {
    Plugin {
        name: "oncall",
        data: || {
            for (kind, at) in own::KEPT {
                files::keep(kind, at);
            }
            fetch::register(ROTATION, files::source());
            fetch::register(TASKS, files::source());
        },
        fills: || {},
        provides: || {
            tasks::provide_viewed();
            tasks::provide_failing();
        },
        widgets: &[(PAGE, |_| oncall_page())],
        section: Some(section()),
        period: None,
        year: None,
        column: None,
        search: None,
    }
}

/// Converts a fetch result into `Had`, which on-call uses to say how much it knows.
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
    fetch::fetched(ROTATION, "")
}

/// The on-call task list. There is only one.
fn todo() -> Fetched<own::Tasks> {
    fetch::fetched(TASKS, "")
}

/// Who is on-call today, linked to the rotation, if there is one; "on-call" coloured by how it is
/// going, as `oncall_status` says, once that is known: green, amber or red, which is
/// said too, not only by its colour. Only that is drawn again as it changes, so that whoever is
/// on-call flashing as they change is not undone by what is fetched for it.
fn badge() -> impl IntoView {
    let state = Memo::new(move |_| tasks::overall());
    let shown = move || {
        let fetched = rotation();
        if fetched.is_loading() {
            return None;
        }
        // Noted as nobody, if nobody is, so whoever is next flashes.
        let who = fetched.loaded().and_then(|rotation| rotation.oncall(&day()).map(String::from));
        let changed = flash::value("on-call", who.as_deref().unwrap_or_default());
        let who = who?;
        let class = move || state.get().map_or_else(|| "state".to_string(), |status| format!("state {}", status.text_class()));
        let title = move || state.get().map(|status| format!("On-call: {}", status.oncall_said()));
        let said = move || state.get().map(|status| format!(": {}", status.oncall_said()));
        Some(view! {
            <a class="badge rate-none" href=href() title="Who is on-call, and what is to be done" use:flash=changed>
                <span class=class title=title>"on-call"</span>
                <span class="visually-hidden">{said}</span>
                " " {ui::avatar(&who)} {who.clone()}
            </a>
        })
    };
    view! { <div class="badges oncall">{shown}</div> }
}

/// On-call, as a section of the site: its page, and who is on-call in the header of every page.
fn section() -> Section {
    Section {
        claim: CLAIM,
        page: |_| vec![Node::Widget { name: PAGE.into(), args: serde_json::Value::Null }],
        crumbs: |_| vec![("on-call".into(), None)],
        header: Some(|| badge().into_any()),
    }
}

pub fn oncall_page() -> AnyView {
    let shown = RwSignal::new(ui::PAGE);
    // Which pull requests' changes have been looked at, as the site has it.
    let viewed = tasks::viewed_here();
    // Who is on-call, then what they have to do, or the rotation, as a calendar or a list.
    let headline_of = move || {
        let fetched = rotation();
        let Some(rotation) = fetched.loaded() else {
            let Some(said) = own::known(own::Source::Rotation, had(&fetched), true).said() else {
                return ui::fetching("the rotation".into());
            };
            return view! { <p class="note nothing">{said}</p> }.into_any();
        };
        // That it is as it was, if it could not be had again, or read, when it changed.
        let old = fetch::unrefreshed(own::ROTATION, "").then(|| own::known(own::Source::Rotation, own::Had::Partial, true).said()).flatten();
        let problems = old
            .into_iter()
            .map(String::from)
            .chain(rotation.problems())
            .map(|problem| view! { <p class="note problem">{problem}</p> })
            .collect_view();
        let today = day();
        view! {
            {problems}
            {headline(rotation.turn(&today), rotation.first(&today))}
        }
        .into_any()
    };
    let body = move || {
        let today = day();
        let this = &today[..7];
        let query = ui::query();
        let showing = Showing::asked(&query, this);
        let views = [(Showing::Tasks, "Tasks"), (Showing::Calendar(this.to_string()), "Calendar"), (Showing::Shifts, "Shifts")]
            .into_iter()
            .map(|(view, name)| {
                let current = std::mem::discriminant(&view) == std::mem::discriminant(&showing);
                view! { <a class=if current { "current" } else { "" } href=view.href(this) aria-current=current.then_some("page")>{name}</a> }
            })
            .collect_view();
        let shown_of = |rotation: &Rotation| match &showing {
            Showing::Tasks => None,
            Showing::Calendar(month) => Some(calendar(rotation, month, &today)),
            Showing::Shifts => Some(shifts(rotation, shown, &today)),
        };
        let of_rotation = rotation().loaded().cloned().and_then(|rotation| {
            let source = rotation.source.clone().filter(|source| own::is_web(source)).map(|source| view! { " It is changed " <a href=source>"where it is kept"</a> "." });
            shown_of(&rotation).map(|shown| view! {
                {shown}
                <p class="note">
                    "The days are in UTC. The rotation can be subscribed to as "
                    <a href=fetch::data(CALENDAR)>"a calendar"</a> "." {source}
                </p>
            })
        });
        let asked = query.iter().find(|(name, _)| name == "list").map(|(_, list)| list.clone());
        view! {
            <nav class="views oncall">{views}</nav>
            {(showing == Showing::Tasks).then(|| tasks::tasks(asked, shown, viewed))}
            {of_rotation}
        }
    };
    view! {
        <h1>"On-call maintainer"</h1>
        {headline_of}
        {body}
    }
    .into_any()
}
