//! Who is on-call, and who will be: as a calendar of a month, or as a list of shifts.

use super::fetch::{self, Fetched};
use super::{day, ui};
use crate::model::{self, Rotation, Shift, Turn, is_month, month_step, period_name, short_day};
use crate::route::{self, Route};
use leptos::prelude::*;

/// The rotation as a calendar, which is kept beside it, under the data.
const CALENDAR: &str = "oncall/rotation.ics";

/// Someone, by their login, linked to them on GitHub.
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

/// Where the calendar of a month is, which is the page itself if it is of this one, or the
/// list of shifts if it is of none.
fn href(month: Option<&str>, this: &str) -> String {
    let view = if month.is_none() { "shifts" } else { "" };
    let month = month.filter(|month| *month != this).unwrap_or_default();
    route::with_query(&Route::Oncall.href(), &[("view", view.into()), ("month", month.into())])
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
        (by > 0 || known_from.get(..7).is_some_and(|known| to.as_str() >= known)).then(|| (href(Some(&to), &today[..7]), period_name(&to, None)))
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

pub fn oncall_page() -> AnyView {
    let shown = RwSignal::new(ui::PAGE);
    let body = move || {
        let fetched = fetch::rotation();
        let Some(rotation) = fetched.loaded() else {
            let said = match fetched {
                Fetched::Loading => return ui::fetching("the rotation".into()),
                Fetched::Missing => "There is no rotation.",
                Fetched::Unreadable => "The rotation could not be read.",
                _ => "The rotation could not be fetched. Going to it again tries again.",
            };
            return view! { <p class="note nothing">{said}</p> }.into_any();
        };
        let problems = rotation
            .problems()
            .into_iter()
            .map(|problem| view! { <p class="note problem">{problem}</p> })
            .collect_view();
        let source = rotation.source.clone().filter(|source| model::is_web(source)).map(|source| view! { " It is changed " <a href=source>"where it is kept"</a> "." });
        let today = day();
        // The month of the calendar, which is this one unless it says, or none for the list of shifts.
        let query = ui::query();
        let asked = |name: &str| query.iter().find(|(asked, _)| asked == name).map(|(_, value)| value.as_str());
        let month = (asked("view") != Some("shifts"))
            .then(|| asked("month").filter(|month| is_month(month)).unwrap_or(&today[..7]).to_string());
        let (list_class, calendar_class) = if month.is_some() { ("", "current") } else { ("current", "") };
        view! {
            {problems}
            {headline(rotation.turn(&today), rotation.first(&today))}
            <nav class="views">
                <a class=calendar_class href=href(Some(&today[..7]), &today[..7])>"Calendar"</a>
                <a class=list_class href=href(None, &today[..7])>"Shifts"</a>
            </nav>
            {match &month {
                Some(month) => calendar(rotation, month, &today),
                None => shifts(rotation, shown, &today),
            }}
            <p class="note">
                "The days are in UTC. The rotation can be subscribed to as "
                <a href=fetch::data(CALENDAR)>"a calendar"</a> "." {source}
            </p>
        }
        .into_any()
    };
    view! {
        <h1>"On-call maintainer"</h1>
        {body}
    }
    .into_any()
}
