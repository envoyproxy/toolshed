//! What on-call shows, as views for the core to render. Nothing here touches the browser.

use crate::{Item, List, Look, Note, Rotation, Shift, Turn, Viewed, chosen};
use crusti_sdk::model::{self, is_month, month_step, period_name, short_day};
use crusti_sdk::route::{self, Claim};
use crusti_sdk::view::{self, Action, Cell, Day, Head, Link, LinkLook, Marked, Node, Span, State, Tab, Table, TableLook, View, Week, When};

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
        .map(|(view, name)| Tab { text: name.into(), href: view.href(this), current: std::mem::discriminant(&view) == std::mem::discriminant(showing), ..Tab::default() })
        .collect();
    Node::Tabs(tabs)
}

/// How many hues there are for those in the rotation, which `style.css` has as `hue-1` and on.
const HUES: usize = 8;

/// A month as a calendar: its weeks, each from a Sunday, with whose days they are under them,
/// between links to the months around it.
pub fn calendar(rotation: &Rotation, month: &str, today: &str) -> View {
    let weeks = rotation
        .calendar(month)
        .into_iter()
        .map(|(sunday, week)| {
            let days = (0..7)
                .map(|day| model::day_step_by(&sunday, day))
                .map(|day| Day { text: day[8..].trim_start_matches('0').to_string(), title: short_day(&day), today: day == today, other: !day.starts_with(month) })
                .collect();
            let spans = week
                .iter()
                .map(|shift| Span {
                    // Under its days, which are not all of the week's if it is not known from its first.
                    from: model::day_number(&shift.start).zip(model::day_number(&sunday)).map_or(1, |(start, sunday)| (start - sunday + 1).clamp(1, 7) as u8),
                    days: shift.days().clamp(1, 7) as u8,
                    of: vec![person(&shift.oncall)],
                    title: why(shift),
                    said: said(shift),
                    when: if shift.has(today) {
                        When::Now
                    } else if shift.last.as_str() < today {
                        When::Past
                    } else {
                        When::Coming
                    },
                    // In the hue of whoever it is, if they are in the rotation, and of no hue if not.
                    hue: rotation.hue(&shift.oncall, HUES).map(|hue| hue as u8 + 1),
                    marked: shift.covering.is_some() || shift.reason.is_some(),
                })
                .collect();
            Week { days, spans }
        })
        .collect();
    // To the months around it, but not to one before the rotation is known from.
    let known_from = rotation.known_from().unwrap_or_default();
    let step = |by: i32| {
        let to = month_step(month, by);
        (by > 0 || known_from.get(..7).is_some_and(|known| to.as_str() >= known)).then(|| (Showing::Calendar(to.clone()).href(&today[..7]), period_name(&to, None)))
    };
    vec![Node::Steps { title: period_name(month, None), before: step(-1), after: step(1) }, Node::Calendar(weeks)]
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
        ..Table::default()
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
    let state = status.map(|status| (going(status), status.oncall_said().to_string()));
    Node::Status(view::Status {
        href: href(),
        title: "Who is on-call, and what is to be done".into(),
        label: "on-call".into(),
        state,
        person: who.into(),
        flash: Some("oncall/who".into()),
    })
}

/// How a status is drawn.
fn going(status: crate::Status) -> State {
    match status {
        crate::Status::Clear => State::Good,
        crate::Status::Soon => State::Warn,
        crate::Status::Overdue => State::Bad,
    }
}

/// The message the plugin is sent when the reader opens the changes of a pull request. Its
/// `key` is what the pull request is then kept as having been looked at as.
pub const LOOK: &str = "oncall/look";

/// The task lists to show.
pub struct Lists<'a> {
    pub lists: &'a [List],
    /// The list asked for, by its key. Without one, the first list with anything in it is shown.
    pub asked: Option<&'a str>,
    /// The time ages are worked out from.
    pub now: &'a str,
    /// Which pull requests' changes have been looked at.
    pub viewed: &'a Viewed,
    /// What could not be fetched or is out of date. It is said above every list, because the
    /// counts of all of them depend on it.
    pub problems: Vec<String>,
}

/// What there is to do: the lists to choose from, then the chosen one.
pub fn task_lists(of: Lists) -> Node {
    let mut page: View = of.problems.into_iter().map(Node::problem).collect();
    let Some(list) = of.lists.get(chosen(of.lists, of.asked)) else {
        return Node::Fetching("tasks".into());
    };
    page.push(Node::Tabs(of.lists.iter().map(|each| chip(each, each.key == list.key)).collect()));
    page.push(Node::Heading { text: list.name.clone(), tone: view::Tone::Plain, state: None, why: None, href: None });
    let heed = list.heed.map(|heed| [Node::text(" "), Node::Strong(heed.into())]);
    page.push(Node::About(std::iter::once(Node::text(list.about.clone())).chain(heed.into_iter().flatten()).collect()));
    page.push(table(list, of.now, of.viewed));
    Node::Section { name: "tasks".into(), of: page }
}

/// A list to choose, with how many are in it.
fn chip(list: &List, current: bool) -> Tab {
    Tab {
        text: list.short.clone(),
        href: route::with_query(&href(), &[("list", list.key.into())]),
        current,
        state: Some(going(list.status)),
        count: Some(list.count()),
        title: Some(format!("{}: {}", list.name, list.why)),
        said: Some(list.why.into()),
        flash: Some(format!("oncall/tasks {}", list.key)),
        ..Tab::default()
    }
}

fn table(list: &List, now: &str, viewed: &Viewed) -> Node {
    let columns = list.columns();
    let column = |shown: bool, name: &str, text: &str| shown.then(|| Head { text: text.into(), name: name.into(), ..Head::default() });
    let head = [
        column(true, "title", list.each),
        column(columns.author, "author", "By"),
        column(columns.assignees, "assignees", "Assigned"),
        column(columns.comments, "comments", "Comments"),
        column(columns.review, "review", "Review"),
        column(columns.ci, "ci", "CI"),
        column(columns.notes, "notes", list.notes),
        Some(Head { text: "Age".into(), name: "age".into(), title: Some(list.since.into()), ..Head::default() }),
    ];
    Node::Table(Table {
        look: TableLook::Wide,
        head: head.into_iter().flatten().collect(),
        rows: list.items.iter().map(|item| row(item, columns, now, viewed)).collect(),
        paged: Some("oncall/tasks".into()),
        name: format!("tasks {}", list.key),
        flash: Some(format!("oncall/tasks {}", list.key)),
        // An item holds only what does not change as the clock moves on. Its age is worked
        // out as the row is made, so a row does not flash each minute.
        keys: list.items.iter().map(|item| (item.key(), crusti_sdk::model::fingerprint(item))).collect(),
        empty: Some(list.empty().into()),
        ..Table::default()
    })
}

fn row(item: &Item, columns: crate::Columns, now: &str, viewed: &Viewed) -> Vec<Cell> {
    let people = |logins: &[String]| Cell::Of(logins.iter().filter(|login| !login.is_empty()).cloned().map(Node::Person).collect());
    let said = |text: &str, class: &str, title: Option<&str>| Node::Said { text: text.into(), title: title.map(String::from), state: said_state(class) };
    let (aged, waited) = item.aged(now);
    let cells = [
        Some(Cell::Said { of: title(item), title: Some(item.title.clone()), step: None, head: true }),
        columns.author.then(|| people(std::slice::from_ref(&item.author))),
        columns.assignees.then(|| people(&item.assignees)),
        columns.comments.then(|| Cell::Of(item.comments.map(|count| Node::text(count.to_string())).into_iter().collect())),
        columns.review.then(|| Cell::Of(item.review.iter().map(|review| said(&review.text, review.class, None)).collect())),
        columns.ci.then(|| Cell::Of(item.ci.iter().map(|ci| said(ci.text, ci.class, Some(ci.why))).collect())),
        columns.notes.then(|| Cell::Of(item.notes.iter().map(|each| note(item, each, viewed)).collect())),
        // The age is always said. It is shaded by how long the item has waited, if it waits.
        Some(Cell::Said {
            of: vec![Node::text(aged)],
            title: waited.as_ref().map(|waited| waited.why.clone()),
            step: waited.map(|waited| waited.step.min(3) as u8),
            head: false,
        }),
    ];
    cells.into_iter().flatten().collect()
}

/// How a review or CI state is coloured, from the name the lists give it.
fn said_state(class: &str) -> State {
    match class {
        "approved" | "passing" => State::Good,
        "changes" | "conflicting" | "failing" => State::Bad,
        "waiting" | "not-run" => State::Warn,
        _ => State::Quiet,
    }
}

/// What an item is: a commit as commits are shown elsewhere, then its title; or its title,
/// linked to the pull request or issue it is, then a link to its changes if it has one.
fn title(item: &Item) -> View {
    match (&item.sha, item.href.clone()) {
        (Some(sha), Some(href)) => vec![Node::Commit { href, sha: sha.clone() }, Node::text(format!(" {}", item.title))],
        (None, Some(href)) => {
            let mark = Some(if item.issue { Marked::Issue } else { Marked::Pull });
            let link = Node::Link(Link { href: Some(href), text: item.title.clone(), mark, ..Link::default() });
            match item.changes.clone() {
                // Opening the changes is looking at them, if what is to be done waits on that.
                Some(changes) => {
                    let act = match &item.look_first {
                        Some(Look::At(key)) => Some(Action { name: LOOK.into(), args: serde_json::json!({ "key": key }) }),
                        _ => None,
                    };
                    let changes = Link { href: Some(changes), text: "(changes)".into(), title: Some(format!("Changes of {}", item.title)), look: LinkLook::Beside, act, ..Link::default() };
                    vec![Node::Fit(vec![link, Node::Link(changes)])]
                }
                None => vec![link],
            }
        }
        _ => vec![Node::text(item.title.clone())],
    }
}

/// One thing said of an item, on a line of its own.
fn note(item: &Item, note: &Note, viewed: &Viewed) -> Node {
    let mut line = Vec::new();
    // A job that failed is marked: red if tests failed in it or it failed twice in a row,
    // and orange if not.
    if let Some((status, why)) = note.failed {
        line.push(Node::Mark { state: going(status), why: why.into() });
    }
    line.push(match (note.href.clone(), note.action) {
        // Something to do is a button. It is locked until what it waits on is done.
        (Some(href), Some(does)) => Node::Link(Link {
            href: Some(href),
            text: note.text.clone(),
            title: Some(does.into()),
            look: LinkLook::Action,
            locked: item.locked(viewed).map(String::from),
            ..Link::default()
        }),
        (Some(href), None) => Node::Link(Link { href: Some(href), text: note.text.clone(), ..Link::default() }),
        (None, _) => Node::text(note.text.clone()),
    });
    if let Some(aside) = &note.aside {
        line.push(Node::Muted(format!(" {aside}")));
    }
    let count = note.tests.len() + note.more;
    if count > 0 {
        let tests = note.tests.iter().map(|test| (test.failure.clone(), test.aside.clone())).collect();
        // The fold stays open when the page is drawn again, as it is each minute.
        let key = item.sha.as_ref().map(|sha| format!("oncall/{sha} {} {}", note.text, note.href.as_deref().unwrap_or_default()));
        line.push(crusti_junit::views::failed_tests(tests, count, note.more(), key));
    }
    Node::Line(line)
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
    fn a_month_is_a_calendar_of_weeks_with_whose_days_they_are() {
        let rotation = crate::tests::rotation("");
        let view = calendar(&rotation, "2026-12", "2026-12-12");
        let Node::Steps { title, after, .. } = &view[0] else { panic!("{view:?}") };
        assert_eq!((title.as_str(), after.as_ref().map(|(_, name)| name.as_str())), ("December 2026", Some("January 2027")));
        let Node::Calendar(weeks) = &view[1] else { panic!("{view:?}") };
        // December 2026 starts on a Tuesday, so its first week starts in November.
        assert_eq!(weeks.len(), 5);
        assert!(weeks.iter().all(|week| week.days.len() == 7));
        assert_eq!((weeks[0].days[0].text.as_str(), weeks[0].days[0].other), ("29", true));
        assert_eq!((weeks[0].days[2].text.as_str(), weeks[0].days[2].other), ("1", false));
        let today: Vec<&Day> = weeks.iter().flat_map(|week| &week.days).filter(|day| day.today).collect();
        assert_eq!(today.iter().map(|day| day.text.as_str()).collect::<Vec<_>>(), ["12"]);
        // Every span is under days of its week, and exactly one is now.
        let spans: Vec<&Span> = weeks.iter().flat_map(|week| &week.spans).collect();
        assert!(!spans.is_empty() && spans.iter().all(|span| (1..=7).contains(&span.from) && span.from + span.days <= 8), "{spans:?}");
        assert_eq!(spans.iter().filter(|span| span.when == When::Now).count(), 1);
        assert!(spans.iter().all(|span| matches!(span.of[..], [Node::Person(_)]) && !span.said.is_empty()));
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

    fn list(key: &'static str, status: crate::Status, items: Vec<Item>) -> List {
        List { key, short: key.into(), name: format!("The {key}"), about: "What they are.".into(), heed: Some("Take care."), each: "Pull request", notes: "To do", since: "Since it was opened", items, status, why: "why it is so", unknown: false, unsure: false }
    }

    fn drawn(lists: &[List], asked: Option<&str>, viewed: &Viewed) -> View {
        match task_lists(Lists { lists, asked, now: "2026-12-09T12:00:00Z", viewed, problems: vec!["The reports are old.".into()] }) {
            Node::Section { name, of } if name == "tasks" => of,
            other => panic!("{other:?}"),
        }
    }

    fn pull() -> Item {
        Item {
            href: Some("https://github.com/o/r/pull/7".into()),
            number: Some(7),
            changes: Some("https://github.com/o/r/pull/7/files/abc".into()),
            look_first: Some(Look::At("7@abc".into())),
            title: "Fix it".into(),
            author: "ann".into(),
            notes: vec![Note { text: "Approve CI".into(), href: Some("https://github.com/o/r/actions/runs/1".into()), action: Some("Approves it"), ..Note::default() }],
            since: "2026-12-09T10:00:00Z".into(),
            ..Item::default()
        }
    }

    #[test]
    fn the_task_lists_are_chips_then_the_chosen_list() {
        let lists = [list("triage", crate::Status::Clear, Vec::new()), list("deploys", crate::Status::Soon, vec![pull()])];
        let page = drawn(&lists, None, &Viewed::default());
        assert_eq!(page[0], Node::problem("The reports are old."));
        let Node::Tabs(chips) = &page[1] else { panic!("{:?}", page[1]) };
        // The first list with anything in it is chosen.
        assert_eq!(chips.iter().map(|chip| (chip.text.as_str(), chip.current, chip.state)).collect::<Vec<_>>(), vec![("triage", false, Some(State::Good)), ("deploys", true, Some(State::Warn))]);
        assert_eq!((chips[1].count.as_deref(), chips[1].flash.as_deref(), chips[1].href.as_str()), (Some("1"), Some("oncall/tasks deploys"), "#/oncall?list=deploys"));
        assert_eq!(page[2], Node::Heading { text: "The deploys".into(), tone: view::Tone::Plain, state: None, why: None, href: None });
        assert_eq!(page[3], Node::About(vec![Node::text("What they are."), Node::text(" "), Node::Strong("Take care.".into())]));
        let Node::Table(table) = &page[4] else { panic!("{:?}", page[4]) };
        // Only the columns with anything in them are there.
        assert_eq!(table.head.iter().map(|head| head.name.as_str()).collect::<Vec<_>>(), vec!["title", "author", "notes", "age"]);
        assert_eq!((table.name.as_str(), table.paged.as_deref(), table.keys[0].0.as_str()), ("tasks deploys", Some("oncall/tasks"), "#7"));
        assert_eq!(table.rows[0].len(), table.head.len());
        // A list that is asked for is shown, and says so when it is empty.
        let page = drawn(&lists, Some("triage"), &Viewed::default());
        let Node::Table(table) = &page[4] else { panic!("{:?}", page[4]) };
        assert_eq!((table.rows.len(), table.empty.as_deref()), (0, Some("Nothing to do.")));
    }

    #[test]
    fn what_is_to_be_done_is_locked_until_the_changes_are_looked_at() {
        let lists = [list("deploys", crate::Status::Soon, vec![pull()])];
        let cells = |viewed: &Viewed| match &drawn(&lists, None, viewed)[4] {
            Node::Table(table) => table.rows[0].clone(),
            other => panic!("{other:?}"),
        };
        let row = cells(&Viewed::default());
        // Opening the changes tells the plugin that the pull request was looked at.
        let Cell::Said { of, head: true, .. } = &row[0] else { panic!("{:?}", row[0]) };
        let Node::Fit(title) = &of[0] else { panic!("{of:?}") };
        let Node::Link(changes) = &title[1] else { panic!("{title:?}") };
        assert_eq!(changes.act, Some(Action { name: LOOK.into(), args: serde_json::json!({ "key": "7@abc" }) }));
        assert_eq!((changes.look, changes.title.as_deref()), (LinkLook::Beside, Some("Changes of Fix it")));
        let action = |row: &[Cell]| match &row[2] {
            Cell::Of(notes) => match &notes[0] {
                Node::Line(line) => match &line[0] {
                    Node::Link(link) => link.clone(),
                    other => panic!("{other:?}"),
                },
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        };
        let locked = action(&row);
        assert_eq!((locked.look, locked.locked.as_deref()), (LinkLook::Action, Some("Look at the code first: open its (changes)")));
        let mut viewed = Viewed::default();
        viewed.view("7@abc", "2026-12-09T11:00:00.000Z");
        assert_eq!(action(&cells(&viewed)).locked, None);
        // The age is shaded by how long the item has waited, and says so on hover.
        assert_eq!(row[3], Cell::Said { of: vec![Node::text("2h 0m")], title: Some("Waiting less than a day".into()), step: Some(0), head: false });
    }

    #[test]
    fn a_job_that_failed_is_marked_and_a_state_is_coloured() {
        let failed = Item {
            href: Some("https://github.com/o/r/commit/abc".into()),
            sha: Some("abc".into()),
            title: "A commit".into(),
            failed: Some((crate::Status::Overdue, "failed twice")),
            notes: vec![Note { text: "linux".into(), aside: Some("again".into()), failed: Some((crate::Status::Overdue, "failed twice")), ..Note::default() }],
            ..Item::default()
        };
        let lists = [list("failing", crate::Status::Overdue, vec![failed])];
        let Node::Table(table) = &drawn(&lists, None, &Viewed::default())[4] else { panic!() };
        let Cell::Said { of, .. } = &table.rows[0][0] else { panic!() };
        assert_eq!(of[0], Node::Commit { href: "https://github.com/o/r/commit/abc".into(), sha: "abc".into() });
        let Cell::Of(notes) = &table.rows[0][1] else { panic!() };
        assert_eq!(notes[0], Node::Line(vec![Node::Mark { state: State::Bad, why: "failed twice".into() }, Node::text("linux"), Node::Muted(" again".into())]));
        assert_eq!((said_state("approved"), said_state("failing"), said_state("not-run"), said_state("needed")), (State::Good, State::Bad, State::Warn, State::Quiet));
    }
}
