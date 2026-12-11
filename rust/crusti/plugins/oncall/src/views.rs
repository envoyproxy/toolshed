//! What on-call shows, as views for the core to render. Nothing here touches the browser.
//!
//! The task lists and the calendar are not here yet: the plugin still draws those itself,
//! as widgets.

use crate::{Rotation, Shift, Turn};
use crusti::model::{is_month, short_day};
use crusti::route::{self, Claim};
use crusti::view::{self, Cell, Head, Link, Node, State, Tab, Table, TableLook, View};

/// Where it is: `#/oncall`, with nothing after it.
pub const CLAIM: Claim = Claim { name: "oncall", rest: false };

/// The link to it.
pub fn href() -> String {
    CLAIM.href("").unwrap_or_default()
}

/// A shift in words, for those who cannot see which days it is under.
pub fn said(shift: &Shift) -> String {
    let days = if shift.start == shift.last {
        short_day(&shift.start)
    } else {
        format!("{} to {}", short_day(&shift.start), short_day(&shift.last))
    };
    let why = why(shift);
    format!("{} is on-call {days}{}{why}", shift.oncall, if why.is_empty() { "" } else { ", " })
}

/// Whose days a shift covers, if they are someone else's, and why, if that is said.
pub fn why(shift: &Shift) -> String {
    match (&shift.covering, &shift.reason) {
        (Some(covering), Some(reason)) => format!("for {covering}: {reason}"),
        (Some(covering), None) => format!("for {covering}"),
        (None, Some(reason)) => reason.clone(),
        (None, None) => String::new(),
    }
}

fn person(login: &str) -> Node {
    Node::Person(login.into())
}

/// Who is on-call now, until when, and who is after them. Before the rotation starts it says
/// who is `first`, and from when.
pub fn headline(turn: Option<Turn>, first: Option<(String, Shift)>) -> Node {
    let Some(Turn { now, then }) = turn else {
        let first = first.into_iter().flat_map(|(from, first)| [Node::text(format!(" From {} it is ", short_day(&from))), person(&first.oncall), Node::text(".")]);
        return Node::Headline(std::iter::once(Node::text("Nobody is on-call today.")).chain(first).collect());
    };
    let mut line = vec![Node::Badge(vec![person(&now.oncall)]), Node::text(" is on-call")];
    if let Some((until, _)) = &then {
        line.push(Node::text(format!(" until {}", short_day(until))));
    }
    if let Some(covering) = &now.covering {
        line.extend([Node::text(", today for "), person(covering)]);
    }
    line.push(Node::text("."));
    if let Some((_, next)) = then {
        line.extend([Node::text(" Then "), person(&next.oncall), Node::text(".")]);
    }
    Node::Headline(line)
}

/// What is shown under who is on-call: what they have to do, unless the URL asks for a
/// calendar of a month, or the list of shifts.
#[derive(Clone, Debug, PartialEq)]
pub enum Showing {
    Tasks,
    Calendar(String),
    Shifts,
}

impl Showing {
    /// What the URL asks for. `this` is this month (`YYYY-MM`).
    pub fn asked(query: &[(String, String)], this: &str) -> Showing {
        let asked = |name: &str| query.iter().find(|(asked, _)| asked == name).map(|(_, value)| value.as_str());
        let month = asked("month").filter(|month| is_month(month));
        match (asked("view"), month) {
            (Some("shifts"), _) => Showing::Shifts,
            (Some("calendar"), _) | (None, Some(_)) => Showing::Calendar(month.unwrap_or(this).to_string()),
            _ => Showing::Tasks,
        }
    }

    /// The link to it. The tasks are at the page itself.
    pub fn href(&self, this: &str) -> String {
        let (view, month) = match self {
            Showing::Tasks => ("", ""),
            Showing::Calendar(month) => ("calendar", if month == this { "" } else { month.as_str() }),
            Showing::Shifts => ("shifts", ""),
        };
        route::with_query(&href(), &[("view", view.into()), ("month", month.into())])
    }
}

/// The choice between the tasks, the calendar and the shifts.
pub fn tabs(showing: &Showing, this: &str) -> Node {
    let tabs = [(Showing::Tasks, "Tasks"), (Showing::Calendar(this.to_string()), "Calendar"), (Showing::Shifts, "Shifts")]
        .into_iter()
        .map(|(view, name)| Tab { text: name.into(), href: view.href(this), current: std::mem::discriminant(&view) == std::mem::discriminant(showing) })
        .collect();
    Node::Tabs(tabs)
}

/// The shifts from today, for as long as it takes everyone to have had one.
pub fn shifts(rotation: &Rotation, today: &str) -> View {
    let shifts = rotation.coming(today);
    if shifts.is_empty() {
        return Vec::new();
    }
    let rows = shifts
        .iter()
        .map(|shift| vec![Cell::Of(vec![Node::text(short_day(&shift.start))]), Cell::Of(vec![Node::text(short_day(&shift.last))]), Cell::Head(vec![person(&shift.oncall)]), Cell::Muted(why(shift))])
        .collect();
    vec![Node::Table(Table {
        look: TableLook::Spans,
        head: ["From", "To", "On-call", ""].map(Head::text).to_vec(),
        rows,
        current: shifts.iter().position(|shift| shift.has(today)),
        paged: Some("oncall/shifts".into()),
    })]
}

/// What is said under the calendar and the shifts. `calendar` is where the rotation can be
/// subscribed to, and `source` where it is changed, if that is on the web.
pub fn about(calendar: String, source: Option<String>) -> Node {
    let link = |href: String, text: &str| Node::Link(Link { href: Some(href), text: text.into(), ..Link::default() });
    let mut said = vec![Node::text("The days are in UTC. The rotation can be subscribed to as "), link(calendar, "a calendar"), Node::text(".")];
    if let Some(source) = source {
        said.extend([Node::text(" It is changed "), link(source, "where it is kept"), Node::text(".")]);
    }
    Node::About(said)
}

/// Who is on-call, for the header of every page, with how the tasks are going once that is
/// known. With nobody (`""`) nothing is drawn, but it is noted, so whoever is next flashes.
pub fn badge(who: &str, status: Option<crate::Status>) -> Node {
    let state = status.map(|status| {
        let state = match status {
            crate::Status::Clear => State::Good,
            crate::Status::Soon => State::Warn,
            crate::Status::Overdue => State::Bad,
        };
        (state, status.oncall_said().to_string())
    });
    Node::Status(view::Status {
        href: href(),
        title: "Who is on-call, and what is to be done".into(),
        label: "on-call".into(),
        state,
        person: who.into(),
        flash: Some("oncall/who".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shift(oncall: &str, start: &str, last: &str) -> Shift {
        Shift { start: start.into(), last: last.into(), oncall: oncall.into(), covering: None, reason: None }
    }

    fn text(view: &[Node]) -> String {
        view.iter()
            .map(|node| match node {
                Node::Text(text) => text.clone(),
                Node::Person(login) => format!("@{login}"),
                Node::Badge(of) => format!("[{}]", text(of)),
                Node::Link(link) => format!("<{}>", link.text),
                other => panic!("unexpected {other:?}"),
            })
            .collect()
    }

    #[test]
    fn the_headline_says_who_is_on_call_and_who_is_next() {
        let now = Shift { covering: Some("carol".into()), ..shift("alice", "2026-12-06", "2026-12-12") };
        let turn = Turn { now, then: Some(("2026-12-13".into(), shift("bob", "2026-12-13", "2026-12-19"))) };
        let Node::Headline(line) = headline(Some(turn), None) else { panic!("not a headline") };
        assert_eq!(text(&line), format!("[@alice] is on-call until {}, today for @carol. Then @bob.", short_day("2026-12-13")));
        let alone = Turn { now: shift("alice", "2026-12-06", "2026-12-12"), then: None };
        let Node::Headline(line) = headline(Some(alone), None) else { panic!("not a headline") };
        assert_eq!(text(&line), "[@alice] is on-call.");
        let first = Some(("2027-01-03".to_string(), shift("bob", "2027-01-03", "2027-01-09")));
        let Node::Headline(line) = headline(None, first) else { panic!("not a headline") };
        assert_eq!(text(&line), format!("Nobody is on-call today. From {} it is @bob.", short_day("2027-01-03")));
    }

    #[test]
    fn the_url_chooses_what_is_shown() {
        let query = |pairs: &[(&str, &str)]| pairs.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect::<Vec<_>>();
        assert_eq!(Showing::asked(&query(&[]), "2026-12"), Showing::Tasks);
        assert_eq!(Showing::asked(&query(&[("view", "shifts")]), "2026-12"), Showing::Shifts);
        assert_eq!(Showing::asked(&query(&[("view", "calendar")]), "2026-12"), Showing::Calendar("2026-12".into()));
        assert_eq!(Showing::asked(&query(&[("month", "2027-01")]), "2026-12"), Showing::Calendar("2027-01".into()));
        assert_eq!(Showing::asked(&query(&[("month", "soon")]), "2026-12"), Showing::Tasks);
        let Node::Tabs(tabs) = tabs(&Showing::Calendar("2027-01".into()), "2026-12") else { panic!("not tabs") };
        let got: Vec<(&str, &str, bool)> = tabs.iter().map(|tab| (tab.text.as_str(), tab.href.as_str(), tab.current)).collect();
        assert_eq!(got, vec![("Tasks", "#/oncall", false), ("Calendar", "#/oncall?view=calendar", true), ("Shifts", "#/oncall?view=shifts", false)]);
    }

    #[test]
    fn what_is_said_under_the_rotation_links_to_where_it_is_changed() {
        let Node::About(said) = about("oncall/rotation.ics".into(), None) else { panic!("not about") };
        assert_eq!(text(&said), "The days are in UTC. The rotation can be subscribed to as <a calendar>.");
        let Node::About(said) = about("oncall/rotation.ics".into(), Some("https://example.com/rotation.yaml".into())) else { panic!("not about") };
        assert!(text(&said).ends_with(" It is changed <where it is kept>."));
    }

    #[test]
    fn the_badge_says_how_the_tasks_are_going() {
        let Node::Status(status) = badge("alice", Some(crate::Status::Overdue)) else { panic!("not a status") };
        assert_eq!(status.state, Some((State::Bad, "something is overdue".into())));
        assert_eq!((status.person.as_str(), status.href.as_str(), status.flash.as_deref()), ("alice", "#/oncall", Some("oncall/who")));
        let Node::Status(status) = badge("alice", None) else { panic!("not a status") };
        assert_eq!(status.state, None);
    }
}
