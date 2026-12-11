//! Who is on-call, and who will be: as a calendar of a month, or as a list of shifts.

use crusti::app::fetch::{self, Fetched, Of};
use crusti::app::pages::Section;
use crusti::app::plugin::Plugin;
use crusti::app::{day, files, render, ui};
use crusti::model::{self, month_step, period_name, short_day};
use crate as own;
use crate::Rotation;
use crate::views::{self, CLAIM, Showing, why};
use crusti::view::{Node, Tone, View};
use leptos::prelude::*;

pub mod tasks;

/// The rotation as a calendar, which is kept beside it, under the data.
const CALENDAR: &str = "oncall/rotation.ics";

/// Someone, by their login, linked to them on the forge.
fn person(login: &str) -> AnyView {
    ui::person(login)
}

/// How many hues there are for those in the rotation, which `style.css` has as `hue-1` and on.
const HUES: usize = 8;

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
                            aria-label=views::said(shift)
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

/// The task lists widget. Its argument `list` is the list the URL asks for.
const TASKS_WIDGET: &str = "oncall/tasks";
/// The calendar widget: a month of the rotation. Its argument is the `month`.
const CALENDAR_WIDGET: &str = "oncall/calendar";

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
        widgets: &[(TASKS_WIDGET, tasks_widget), (CALENDAR_WIDGET, calendar_widget)],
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

/// Who is on-call, in the header of every page, with how the tasks are going.
fn badge() -> View {
    let fetched = rotation();
    if fetched.is_loading() {
        return Vec::new();
    }
    // Nobody is noted too, so that whoever is next flashes.
    let who = fetched.loaded().and_then(|rotation| rotation.oncall(&day())).unwrap_or_default().to_string();
    // How the tasks are going is only worked out when there is somebody to show it for.
    let status = if who.is_empty() { None } else { tasks::overall() };
    vec![views::badge(&who, status)]
}

/// On-call, as a section of the site: its page, and who is on-call in the header of every page.
fn section() -> Section {
    Section { claim: CLAIM, page: |_| page(), crumbs: |_| vec![("on-call".into(), None)], header: Some(badge) }
}

/// The task lists, which the plugin draws itself. They are drawn again each minute.
fn tasks_widget(args: &serde_json::Value) -> AnyView {
    let asked = args["list"].as_str().map(String::from);
    let (shown, viewed) = (RwSignal::from(render::shown(TASKS_WIDGET)), tasks::viewed_here());
    (move || tasks::tasks(asked.clone(), shown, viewed)).into_any()
}

/// A month of the rotation as a calendar, which the plugin draws itself.
fn calendar_widget(args: &serde_json::Value) -> AnyView {
    let month = args["month"].as_str().unwrap_or_default().to_string();
    (move || rotation().loaded().map(|rotation| calendar(rotation, &month, &day()))).into_any()
}

/// The page: who is on-call, then what they have to do, or the rotation as a calendar or a
/// list of shifts.
fn page() -> View {
    let today = day();
    let this = &today[..7];
    let fetched = rotation();
    let mut page = vec![Node::Title { text: "On-call maintainer".into(), code: false }];
    // Everything above the tabs is one place in the view, so the widgets after it keep theirs
    // when a problem comes or goes, and are not drawn again.
    let mut above = Vec::new();
    match fetched.loaded() {
        None => above.push(match own::known(own::Source::Rotation, had(&fetched), true).said() {
            None => Node::Fetching("the rotation".into()),
            Some(said) => Node::Note { text: said.into(), tone: Tone::Nothing },
        }),
        Some(rotation) => {
            // It is as it was, if it could not be fetched or read when it changed.
            let old = fetch::unrefreshed(own::ROTATION, "").then(|| own::known(own::Source::Rotation, own::Had::Partial, true).said()).flatten();
            above.extend(old.into_iter().map(String::from).chain(rotation.problems()).map(Node::problem));
            above.push(views::headline(rotation.turn(&today), rotation.first(&today)));
        }
    }
    page.push(Node::Group(above));
    let query = ui::query();
    let showing = Showing::asked(&query, this);
    page.push(views::tabs(&showing, this));
    let about = |rotation: &Rotation| views::about(fetch::data(CALENDAR), rotation.source.clone().filter(|source| own::is_web(source)));
    match (&showing, fetched.loaded()) {
        (Showing::Tasks, _) => {
            let asked = query.iter().find(|(name, _)| name == "list").map(|(_, list)| list.clone());
            page.push(Node::Widget { name: TASKS_WIDGET.into(), args: serde_json::json!({ "list": asked }) });
        }
        (Showing::Calendar(month), Some(rotation)) => {
            page.extend([Node::Widget { name: CALENDAR_WIDGET.into(), args: serde_json::json!({ "month": month }) }, about(rotation)]);
        }
        (Showing::Shifts, Some(rotation)) => {
            page.extend(views::shifts(rotation, &today));
            page.push(about(rotation));
        }
        _ => {}
    }
    page
}
