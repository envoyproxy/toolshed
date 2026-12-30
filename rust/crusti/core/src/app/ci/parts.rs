//! What CI's pages have in common: the steps between periods, the tabs of the branches, the days
//! of a month, the headline, and the charts by day and by week.

use crate::app::fetch::{self, has_report};
use crate::app::{flash, today};
use crate::chart::Point;
use crate::model::{self, Tally, period_name, rate_class, rate_text};
use crate::route::{Route, month_href, runs_href};
use crate::view::{self, Node, Rate};

/// Where a link of a branch in a month goes, which is to the same view of another.
pub type Link = fn(&str, Option<&str>, &str) -> String;

pub fn link_of(runs: bool) -> Link {
    if runs { runs_href } else { month_href }
}

/// The day or month before and after, in the same view, leaving out those there are no reports
/// of, or which have not come yet.
pub fn month_steps(title: String, month: &str, day: Option<&str>, branch: &str, link: Link) -> Node {
    let today = today();
    let step = |to: String, day: bool| -> Option<(String, String)> {
        let month = to[..7].to_string();
        let day = day.then_some(to.as_str());
        let come = to.as_str() <= &today[..to.len()];
        (come && has_report(&month)).then(|| (link(&month, day, branch), period_name(&month, day)))
    };
    let (before, after) = match day {
        Some(day) => (step(model::day_step(day, -1), true), step(model::day_step(day, 1), true)),
        None => (step(model::month_step(month, -1), false), step(model::month_step(month, 1), false)),
    };
    Node::Steps { title, before, after }
}

/// The tabs of a year: all the branches together, then each. Every page of a year has them.
pub fn year_tabs(year: i32, rows: &[model::YearRow], current: Option<&str>) -> Node {
    let tabs = rows.iter().map(|row| branch_tab(&row.branch, Some(row.total), Route::Branch { year, branch: row.branch.clone() }.href(), current == Some(row.branch.as_str())));
    tab_bar(Route::Year(Some(year)).href(), current.is_none(), tabs)
}

/// A branch as a tab, coloured by how it went.
pub fn branch_tab(name: &str, tally: Option<Tally>, href: String, current: bool) -> view::Tab {
    let title = match tally.filter(|t| t.with_ci > 0) {
        Some(t) => format!("{}: {}", rate_text(t.rate()), t.title()),
        None => "CI did not run".to_string(),
    };
    view::Tab { text: name.to_string(), href, current, title: Some(title), rate: Some(Rate::of(tally.and_then(|t| t.rate()))), ..view::Tab::default() }
}

/// The tab for all the branches, then the tab of each.
pub fn tab_bar(all: String, all_current: bool, tabs: impl IntoIterator<Item = view::Tab>) -> Node {
    let all = view::Tab { text: "All branches".into(), href: all, current: all_current, rate: Some(Rate::All), ..view::Tab::default() };
    Node::Tabs(std::iter::once(all).chain(tabs).collect())
}

/// Notes that a page has no headline, so that the first it has flashes.
pub fn no_headline() {
    flash::value(&flash::on_page("headline"), "");
}

/// The headline of a page: the pass rate of its commits, and how many there were.
pub fn headline(tally: Tally, any_branch: bool) -> Node {
    let rest = format!(
        " of the {} commits that CI ran on{} fully passed, and {} had a failed or cancelled workflow.",
        tally.with_ci,
        if any_branch { ", on any branch," } else { "" },
        tally.not_green
    );
    Node::Headline(vec![Node::Rate { text: rate_text(tally.rate()), rate: Rate::of(tally.rate()), flash: Some("headline".into()) }, Node::Text(rest)])
}

/// The days of a month, each coloured by how it went. A day links to itself, and the chosen
/// day links back to the month.
pub fn day_strip(month: &str, day: Option<&str>, branch: &str, link: Link, tally_of: &dyn Fn(&str) -> Tally) -> Node {
    days_strip(&model::days_of(month), day, &|date, selected| link(month, (!selected).then_some(date), branch), tally_of)
}

/// Some days, each coloured by how it went. `href` says where a day links to, given the day
/// and whether it is the chosen one.
pub fn days_strip(dates: &[String], day: Option<&str>, href: &dyn Fn(&str, bool) -> String, tally_of: &dyn Fn(&str) -> Tally) -> Node {
    // Read here, so that a page left open into the next day says so.
    let today = crate::app::day();
    let days = dates.iter().map(|date| {
        let on = Some(tally_of(date)).filter(|t| t.with_ci > 0);
        let selected = day == Some(date.as_str());
        view::Tab {
            text: date[8..].to_string(),
            href: href(date, selected),
            current: selected,
            title: Some(Tally::describe_day(on, date, date, &today)),
            rate: Some(Rate::of(on.and_then(|t| t.rate()))),
            flash: Some(format!("day-strip {date}")),
            // How the day went, and not whether it is still to come, which changes each day.
            shows: Some(Tally::describe(on, date)),
            ..view::Tab::default()
        }
    });
    Node::Days(days.collect())
}

/// A rate to compare a line with, named for its period: "this month 74.3%", or "the month" if
/// the period is over. `class` sets its dashes. It is coloured by its rate. There is none if
/// the rate is not known.
fn mark(period: &str, now: bool, rate: Option<f64>, class: &str) -> Option<view::Mark> {
    let value = rate.filter(|v| v.is_finite())?;
    let said = if now { "this" } else { "the" };
    Some(view::Mark { name: format!("{said} {period} {}", rate_text(Some(value))), value, class: format!("{class} {}", rate_class(Some(value))) })
}

/// The rates of a branch's badges, the last week and the last month, once they are fetched.
fn badge_marks(branch: &str) -> Vec<view::Mark> {
    if branch.is_empty() {
        return Vec::new();
    }
    let mut marks = Vec::new();
    for (name, said, class) in [("week", "last week", "compare-week"), ("month", "last month", "compare-days30")] {
        let fetched = fetch::badge(branch, name);
        let Some(badge) = fetched.loaded() else { continue };
        if let Some(value) = badge.rate().filter(|v| v.is_finite()) {
            let class = format!("{class} {}", rate_class(Some(value)));
            // As the header's badge says it, so the two show the same number.
            marks.push(view::Mark { name: format!("{said} {}", badge.message), value, class });
        }
    }
    marks
}

/// Adds the rates of a branch's badges to each line chart of a page of the current year
/// (`by_week`). It is apart from the chart so that the page, which is costly to work out, is
/// not worked out again when a badge arrives: only this is.
pub fn with_badge_marks(mut page: view::View, branch: &str) -> view::View {
    let badges = badge_marks(branch);
    if badges.is_empty() {
        return page;
    }
    for node in &mut page {
        if let Node::Trend { marks, .. } = node {
            marks.splice(0..0, badges.iter().cloned());
        }
    }
    page
}

/// How each day of a month went, as a line chart under its heading. The line is compared with
/// the month's own rate, `rate`, and with the rate of its year, `year`, when that is known.
pub fn by_day(month: &str, branch: &str, link: Link, tally_of: &dyn Fn(&str) -> Tally, rate: Option<f64>, year: Option<f64>) -> Vec<Node> {
    let dates = model::days_of(month);
    // Read here, so that a page left open into the next day says so.
    let today = crate::app::day();
    let points = dates.iter().map(|date| {
        let on = Some(tally_of(date)).filter(|t| t.with_ci > 0);
        Point { value: on.and_then(|t| t.rate()), tip: Tally::describe_day(on, date, date, &today), href: on.map(|_| link(month, Some(date.as_str()), branch)) }
    });
    let labels = dates.iter().enumerate().filter(|(i, _)| i % 5 == 0).map(|(i, date)| (i, date[8..].to_string())).collect();
    let name = "Commits which fully passed, by day";
    let marks = [mark("month", today.get(..7) == Some(month), rate, "compare-own"), mark("year", today.get(..4) == month.get(..4), year, "compare-year")];
    let marks = marks.into_iter().flatten().collect();
    vec![Node::Heading { text: name.into(), tone: view::Tone::Plain, state: None, why: None, href: None }, Node::Trend { name: name.into(), points: points.collect(), labels, marks }]
}

/// How each week of a year went, as a line chart under its heading. A week links to the month
/// it starts in. The line is compared with the year's own rate, `rate`. In the current year,
/// `with_badge_marks` adds the last week and the last month.
pub fn by_week(weeks: &[model::Week], branch: &str, year: i32, rate: Option<f64>) -> Vec<Node> {
    let labels = model::month_labels(weeks.iter().map(|week| week.start.as_str()));
    let now = crate::app::day().get(..4) == Some(year.to_string().as_str());
    let count = weeks.len();
    let points = weeks.iter().enumerate().map(|(i, week)| Point {
        value: week.tally.rate(),
        href: has_report(week.month()).then(|| month_href(week.month(), None, branch)),
        tip: match week.tally.rate() {
            Some(rate) => format!("Week of {}: {} of {} commits fully passed", week.start, rate_text(Some(rate)), week.tally.with_ci),
            // The last week of this year is not over yet.
            None => Tally::describe_so_far(None, &format!("Week of {}", week.start), now && i + 1 == count),
        },
    });
    let name = "Commits which fully passed, by week";
    let marks = mark("year", now, rate, "compare-own").into_iter().collect();
    vec![Node::Heading { text: name.into(), tone: view::Tone::Plain, state: None, why: None, href: None }, Node::Trend { name: name.into(), points: points.collect(), labels, marks }]
}
