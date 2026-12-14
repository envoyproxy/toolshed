//! The security releases as a calendar, one month at a time. It shows each release's target or
//! release day, its embargo, the dates listed with it, and the days CVEs were requested for its
//! advisories. A table under the calendar lists the month's events.

use crate::releases::{self, Releases};
use crusti_sdk::model::{self, day_number, day_numbered, day_step_by, days_of, month_step, period_name, short_day};
use crusti_sdk::route;
use crusti_sdk::view::{Cell, Day, Head, Link, Node, Span, Table, TableLook, View, Week, When};

/// The stylesheet's span hues: green for a release day, and one of the others for the rest of a
/// release's dates, so that embargoes that overlap can be told apart.
const GREEN: u8 = 6;
const OTHER_HUES: [u8; 7] = [8, 1, 2, 3, 4, 5, 7];

/// The hue of an event: a release day is green, and everything else is in its release's hue.
fn hue_of(event: &Event) -> u8 {
    match event.short.as_str() {
        "release" | "released" => GREEN,
        _ => OTHER_HUES[event.release % OTHER_HUES.len()],
    }
}

/// An event on the calendar: its days, its label, and its release.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event {
    pub from: String,
    pub to: String,
    pub text: String,
    /// The label shown on the calendar. The hue identifies the release.
    pub short: String,
    /// Whether its release is unreleased.
    pub coming: bool,
    /// The release's index, used to pick the hue. `href` links to the release's page.
    pub release: usize,
    pub href: String,
}

/// All calendar events, sorted by date.
pub fn events(releases: &Releases) -> Vec<Event> {
    let mut events = Vec::new();
    for (at, release) in releases.releases.iter().enumerate() {
        let href = releases::href_of(&release.slug);
        let coming = release.released.is_none();
        let mut add = |from: &str, to: Option<&str>, short: String| {
            events.push(Event { from: from.into(), to: to.unwrap_or(from).into(), text: format!("{}: {short}", release.name), short, coming, release: at, href: href.clone() })
        };
        match (&release.released, &release.target) {
            (Some(released), _) => add(released, None, "released".into()),
            (None, Some(target)) => add(target, None, "release".into()),
            (None, None) => {}
        }
        if let Some((from, last)) = release.embargo(releases) {
            add(&from, Some(&last), "embargo".into());
        }
        for dated in &release.dates {
            add(&dated.from, dated.to.as_deref(), dated.name.clone());
        }
        for entry in release.advisories.iter() {
            if let Some(day) = &entry.cve_requested {
                add(day, None, format!("CVE requested, {}", entry.ghsa));
            }
        }
    }
    events.sort_by(|a, b| (&a.from, &a.to).cmp(&(&b.from, &b.to)));
    events
}

/// The link to the calendar for a month.
pub fn href(month: Option<&str>) -> String {
    let mut query = vec![("view", "calendar".to_string())];
    query.extend(month.map(|month| ("month", month.to_string())));
    route::with_query(&crate::views::CLAIM.href("").unwrap_or_default(), &query)
}

/// The month to show when none is requested: the month of the next event of an unreleased
/// release, else of the next event, else the current month.
pub fn default_month(releases: &Releases, today: &str) -> String {
    let events = events(releases);
    let next = |coming: bool| events.iter().find(|event| event.to.as_str() >= today && (event.coming || !coming));
    next(true).or_else(|| next(false)).map_or_else(|| today.get(..7).unwrap_or_default().to_string(), |event| event.from.as_str().max(today)[..7].to_string())
}

fn is_month(month: &str) -> bool {
    month.len() == 7 && model::is_day(&format!("{month}-01"))
}

/// The calendar page for a month: links to the previous and next months, the calendar, and a
/// table of the month's events.
pub fn page(releases: &Releases, month: Option<&str>, today: &str) -> View {
    let month = month.filter(|month| is_month(month)).map_or_else(|| default_month(releases, today), String::from);
    let events = events(releases);
    let days = days_of(&month);
    let (Some(first), Some(last)) = (days.first().and_then(|day| day_number(day)), days.last().and_then(|day| day_number(day))) else {
        return vec![Node::problem(format!("Not a month: {month}"))];
    };
    // 1970-01-01 was a Thursday.
    let sunday = first - (first + 4).rem_euclid(7);
    let weeks = (sunday..=last)
        .step_by(7)
        .map(|week| {
            let start = day_numbered(week);
            let days = (0..7)
                .map(|day| day_step_by(&start, day))
                .map(|day| Day { text: day[8..].trim_start_matches('0').to_string(), title: short_day(&day), today: day == today, other: !day.starts_with(&month) })
                .collect();
            let end = day_numbered(week + 6);
            let spans = events
                .iter()
                .filter(|event| event.from <= end && event.to >= start)
                .filter_map(|event| {
                    let (from, to) = (day_number(&event.from)?, day_number(&event.to)?);
                    let (shown_from, shown_to) = (from.max(week), to.min(week + 6));
                    Some(Span {
                        from: (shown_from - week + 1) as u8,
                        days: (shown_to - shown_from + 1) as u8,
                        of: vec![Node::Link(Link { href: Some(event.href.clone()), text: event.short.clone(), ..Link::default() })],
                        title: format!("{}, {}", event.text, when(event)),
                        said: format!("{}: {}", event.text, when(event)),
                        when: if event.to.as_str() < today {
                            When::Past
                        } else if event.from.as_str() <= today {
                            When::Now
                        } else {
                            When::Coming
                        },
                        hue: Some(hue_of(event)),
                        marked: false,
                    })
                })
                .collect();
            Week { days, spans }
        })
        .collect();
    let step = |by: i32| {
        let to = month_step(&month, by);
        Some((href(Some(&to)), period_name(&to, None)))
    };
    let mut page = vec![Node::Steps { title: period_name(&month, None), before: step(-1), after: step(1) }, Node::Calendar(weeks)];
    // A table of this month's events, for readers who prefer text.
    let rows: Vec<Vec<Cell>> = events
        .iter()
        .filter(|event| event.from.starts_with(&month) || event.to.starts_with(&month) || (event.from < month && event.to > month))
        .map(|event| vec![Cell::Of(vec![Node::text(when(event))]), Cell::Head(vec![Node::Link(Link { href: Some(event.href.clone()), text: event.text.clone(), ..Link::default() })])])
        .collect();
    page.push(Node::Table(Table {
        look: TableLook::Plain,
        name: "dates".into(),
        head: vec![Head::text("When"), Head::text("What")],
        rows,
        empty: Some("Nothing on the calendar this month.".into()),
        ..Table::default()
    }));
    page
}

/// The event's days, as text.
fn when(event: &Event) -> String {
    if event.from == event.to { releases::day(&event.from) } else { format!("{} to {}", releases::day(&event.from), releases::day(&event.to)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::releases::{Dated, Release};

    fn releases() -> Releases {
        let release = |name: &str, slug: &str, target: Option<&str>, released: Option<&str>| Release { name: name.into(), slug: slug.into(), target: target.map(String::from), released: released.map(String::from), ..Release::default() };
        let mut coming = release("2099 January", "2099-01", Some("2099-01-20"), None);
        coming.dates = vec![Dated { name: "Distributors told".into(), from: "2099-01-13".into(), to: None }, Dated { name: "Patches frozen".into(), from: "2099-01-17".into(), to: Some("2099-01-19".into()) }];
        Releases { releases: vec![coming, release("2098 October", "2098-10", Some("2098-10-14"), Some("2098-10-15"))], ..Releases::default() }
    }

    #[test]
    fn the_calendar_has_the_releases_their_dates_and_the_month_of_the_next() {
        let releases = releases();
        let events = events(&releases);
        assert_eq!(
            events.iter().map(|event| event.text.as_str()).collect::<Vec<_>>(),
            ["2098 October: released", "2099 January: Distributors told", "2099 January: Patches frozen", "2099 January: release"]
        );
        assert_eq!(default_month(&releases, "2098-12-01"), "2099-01");
        assert_eq!(default_month(&releases, "2099-02-01"), "2099-02");
        // An unreleased release wins over a released one, even if it is later.
        assert_eq!(default_month(&releases, "2098-01-01"), "2099-01");
        let page = page(&releases, None, "2098-12-01");
        let Node::Calendar(weeks) = &page[1] else { panic!("{:?}", page[1]) };
        // January 2099 starts on a Thursday: five weeks, from Sunday the 28th of December.
        assert_eq!((weeks.len(), weeks[0].days[0].text.as_str(), weeks[0].days[0].other), (5, "28", true));
        // Three frozen days, Saturday to Monday, span two weeks.
        let frozen: Vec<(u8, u8)> = weeks.iter().flat_map(|week| week.spans.iter().filter(|span| span.said.contains("frozen")).map(|span| (span.from, span.days))).collect();
        assert_eq!(frozen, [(7, 1), (1, 2)]);
        let Node::Table(listed) = &page[2] else { panic!("{:?}", page[2]) };
        assert_eq!(listed.rows.len(), 3);
        // An invalid month falls back to the default month.
        assert_eq!(super::page(&releases, Some("nope"), "2098-12-01")[0], page[0]);
    }

    #[test]
    fn a_release_day_is_green_and_other_dates_are_in_the_hue_of_their_release() {
        let hue = |short: &str, release: usize| hue_of(&Event { short: short.into(), release, ..Event::default() });
        assert_eq!((hue("release", 3), hue("released", 0)), (GREEN, GREEN));
        // Two embargoes that overlap are not in one colour, and neither is green.
        for release in 0..12 {
            assert_ne!(hue("embargo", release), hue("embargo", release + 1));
            assert_eq!(hue("embargo", release), hue("Patches frozen", release));
            assert_ne!(hue("embargo", release), GREEN);
        }
    }

    #[test]
    fn a_release_is_under_embargo_for_the_sites_days_before_its_target_unless_it_says() {
        let mut releases = releases();
        assert_eq!(releases.releases[0].embargo(&releases), None);
        releases.embargo_days = Some(21);
        assert_eq!(releases.releases[0].embargo(&releases), Some(("2098-12-30".into(), "2099-01-19".into())));
        // A released release has no embargo.
        assert_eq!(releases.releases[1].embargo(&releases), None);
        let embargo: Vec<_> = events(&releases).into_iter().filter(|event| event.short == "embargo").map(|event| (event.from, event.to)).collect();
        assert_eq!(embargo, [("2098-12-30".to_string(), "2099-01-19".to_string())]);
        releases.releases[0].embargo_days = Some(14);
        assert_eq!(releases.releases[0].embargo(&releases).unwrap().0, "2099-01-06");
        releases.releases[0].embargo_days = Some(0);
        assert_eq!(releases.releases[0].embargo(&releases), None);
    }
}
