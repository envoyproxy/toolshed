//! A month, or a day of it: of a branch, as a summary or its commits and runs, or of all the
//! branches.

use super::failures::{Filter, failure_table, most_failed_jobs};
use crate::app::fetch::{self, Fetched};
use crate::app::files;
use crate::app::flash;
use super::runs::{Runs, runs_table};
use crate::app::plugin;
use crate::app::render;
use crate::app::ui;
use super::parts::{self, Link};
use crate::model::{self, Counts, Failure, Report, Tally, month_name, period_name, rate_text};
use crate::route::{month_href, runs_href};
use crate::view::{Cell, Grid, GridCell, GridRow, Head, Node, Rate, Shade, Table, Tone, View};
use leptos::prelude::*;
use std::sync::Arc;

/// Which page a report gives. The page is made again only when this changes. New data that
/// leaves it the same draws again only the parts of the page that the data changed, and the
/// filters and paging stay as they are.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Loading,
    /// There is no report, or it could not be had or read.
    NotHad,
    /// All the branches, and whether CI ran on any.
    All { ran: bool },
    /// A branch the report does not have.
    NoBranch,
    /// The commits of a branch and their runs.
    Runs,
    /// The summary of a branch CI did not run on.
    NoCi,
    /// The summary of a branch: whether any run failed, and whether any failed in a job that
    /// is not allowed to fail.
    Summary { failed: bool, jobs: bool },
}

impl Shape {
    fn of(report: &Report, day: Option<&str>, branch: &str, runs: bool) -> Shape {
        if branch.is_empty() {
            return Shape::All { ran: report.tally(None, day).with_ci > 0 };
        }
        let Some(data) = report.branches.get(branch) else { return Shape::NoBranch };
        if runs {
            return Shape::Runs;
        }
        if report.tally(Some(branch), day).with_ci == 0 {
            return Shape::NoCi;
        }
        let jobs = !model::failures_on(&data.failures, day).is_empty();
        Shape::Summary { failed: jobs || !model::failures_on(&data.allowed_failures, day).is_empty(), jobs }
    }
}

/// The rate of the year of `month` so far, of a branch or of all of them, if it is known without
/// fetching the reports of the year: `report` is the month's own, and each other month of the
/// year that has a report is from the year's index, which is small, or its report if that is
/// fetched already, as it is after the year's page was seen. A month page does not fetch the
/// whole year for one line.
fn year_rate(month: &str, branch: Option<&str>, report: &Report) -> Option<f64> {
    let prefix = month.get(..5)?;
    // Without the list of months there are reports of, the other months of the year are not
    // known, and the month's own rate would be taken for the year's.
    fetch::known_months()?;
    let year: i32 = prefix[..4].parse().ok()?;
    // The index is only fetched if a month's report is not had already.
    let mut index = None;
    let mut tally = report.tally(branch, None);
    for other in fetch::report_months().iter().filter(|m| m.starts_with(prefix) && m.as_str() != month) {
        tally = tally
            + match fetch::report_had(other) {
                Some(full) => full.tally(branch, None),
                None => {
                    let index = index.get_or_insert_with(|| fetch::year_index_had(year)).as_ref()?;
                    fetch::indexed(index, other).or_else(|| fetch::indexed_reloading(index, other))?.tally(branch, None)
                }
            };
    }
    tally.rate()
}

/// What a page shows: the month, the day if the page is for one day, the branch if it is for
/// one branch, and the report once it is fetched.
#[derive(Clone)]
struct Of {
    month: String,
    day: Option<String>,
    branch: String,
    runs: bool,
    /// The report, once it is fetched. Reading it is cheap, so it is not kept: each part of
    /// the page that reads it is a view, and a view is drawn again only if it changed.
    report: Reported,
}

type Reported = Arc<dyn Fn() -> Option<Arc<Report>> + Send + Sync>;

impl Of {
    /// A part of the page, as a view of the report. It is worked out again when the report
    /// changes, and drawn again only where the view changed.
    fn live(&self, part: impl Fn(&Of, &Report) -> View + Send + Sync + 'static) -> AnyView {
        let of = self.clone();
        render::live(move || (of.report)().as_deref().map(|report| part(&of, report)).unwrap_or_default())
    }

    fn day(&self) -> Option<&str> {
        self.day.as_deref()
    }

    fn link(&self) -> Link {
        parts::link_of(self.runs)
    }

    /// How the branch, or all of them, went on a date.
    fn tally_on(&self, report: &Report, date: &str) -> Tally {
        if self.branch.is_empty() {
            return report.tally(None, Some(date));
        }
        report.branches.get(&self.branch).and_then(|data| data.days.get(date)).map(Tally::of_day).unwrap_or_default()
    }

    fn day_strip(&self) -> AnyView {
        self.live(|of, report| vec![parts::day_strip(&of.month, of.day(), &of.branch, of.link(), &|date| of.tally_on(report, date))])
    }

    /// The headline, or nothing if CI did not run.
    fn headline(&self) -> AnyView {
        self.live(|of, report| {
            let tally = report.tally(Some(&of.branch).filter(|branch| !branch.is_empty()).map(String::as_str), of.day());
            if tally.with_ci == 0 {
                parts::no_headline();
                return Vec::new();
            }
            vec![parts::headline(tally, of.branch.is_empty())]
        })
    }
}

pub fn month_page(month: String, day: Option<String>, branch: String, runs: bool) -> AnyView {
    let fetched = {
        let month = month.clone();
        move || fetch::report(&month)
    };
    let report: Reported = {
        let fetched = fetched.clone();
        Arc::new(move || fetched().loaded().cloned())
    };
    let of = Of { month, day, branch, runs, report };
    let shape = {
        let (fetched, of) = (fetched.clone(), of.clone());
        Memo::new(move |_| match fetched() {
            Fetched::Loading => Shape::Loading,
            Fetched::Loaded(report) => Shape::of(&report, of.day(), &of.branch, of.runs),
            _ => Shape::NotHad,
        })
    };
    (move || match shape.get() {
        Shape::Loading => ui::fetching(format!("the report of {}", of.month)),
        Shape::NotHad => {
            parts::no_headline();
            let (fetched, month) = (fetched.clone(), of.month.clone());
            view! {
                {render::one(parts::month_steps(period_name(&of.month, of.day()), &of.month, of.day(), &of.branch, of.link()))}
                {move || ui::not_had(&fetched(), &month)}
            }
            .into_any()
        }
        shape => branch_page(shape, &of),
    })
    .into_any()
}

/// That CI did not run, on the day or in the month, which is all there is to show.
fn nothing(on: &str, day: Option<&str>) -> impl IntoView + use<> {
    let when = if day.is_some() { "on this day" } else { "in this month" };
    view! { <p class="note nothing">{format!("CI did not run on {on} {when}.")}</p> }
}

fn branch_page(shape: Shape, of: &Of) -> AnyView {
    let (month, day, branch, runs) = (of.month.as_str(), of.day(), of.branch.as_str(), of.runs);
    // The title says whether the month is over, which the report knows.
    let steps = of.live(|of, report| {
        let title = match of.day() {
            Some(_) => period_name(&of.month, of.day()),
            None => format!("{}{}", period_name(&of.month, None), if report.complete { "" } else { ", so far" }),
        };
        // A branch has two views: the summary, and the commits and runs.
        let title = match (of.branch.is_empty(), of.runs) {
            (true, _) => title,
            (false, false) => format!("{title} (Summary)"),
            (false, true) => format!("{title} (Commits and runs)"),
        };
        vec![parts::month_steps(title, &of.month, of.day(), &of.branch, of.link())]
    });
    let tabs = of.live(|of, report| {
        let link = of.link();
        let tabs = report.branch_names(&files::branches()).into_iter().map(|name| parts::branch_tab(&name, Some(report.tally(Some(&name), of.day())), link(&of.month, of.day(), &name), name == of.branch));
        vec![parts::tab_bar(link(&of.month, of.day(), ""), of.branch.is_empty(), tabs)]
    });
    let (summary_class, runs_class) = if runs { ("", "current") } else { ("current", "") };
    let header = view! {
        {steps}
        {tabs}
        {(!branch.is_empty()).then(|| view! {
            <nav class="views">
                <a class=summary_class href=month_href(month, day, branch)>"Summary"</a>
                <a class=runs_class href=runs_href(month, day, branch)>"Commits and runs"</a>
            </nav>
        })}
    };
    // The failed runs of the branch, on the day if the page is for one day.
    let failures_on = |allowed: bool| {
        let of = of.clone();
        move |report: &Report| -> Vec<Failure> {
            let Some(data) = report.branches.get(&of.branch) else { return Vec::new() };
            model::failures_on(if allowed { &data.allowed_failures } else { &data.failures }, of.day()).into_iter().cloned().collect()
        }
    };
    match shape {
        Shape::Loading | Shape::NotHad => ().into_any(),
        Shape::All { ran } => view! { {header} {all_branches(of, ran)} }.into_any(),
        Shape::NoBranch => {
            parts::no_headline();
            view! { {header} {nothing(branch, None)} }.into_any()
        }
        // The commits are listed whether CI ran on them or not.
        Shape::Runs => {
            let source = {
                let of = of.clone();
                move || {
                    Some(Runs::Branch((of.report)()?, of.branch.clone()))
                }
            };
            view! {
                {header}
                {of.headline()}
                {of.day_strip()}
                {runs_table(source, &[month.to_string()], day, branch)}
            }
            .into_any()
        }
        // A day or month CI did not run on has nothing else to summarise, but the tests of
        // reruns of earlier commits which failed on it.
        Shape::NoCi => {
            parts::no_headline();
            view! { {header} {of.day_strip()} {nothing(branch, day)} {plugin::period(month, day, branch)} }.into_any()
        }
        Shape::Summary { failed, jobs } => {
            // Which of the failed runs are listed, which choosing a workflow or a job sets.
            let filter = Filter::from_url();
            filter.takes_picks();
            let by_day = day.is_none().then(|| {
                of.live(|of, report| {
                    let rate = report.tally(Some(&of.branch), None).rate();
                    let year = year_rate(&of.month, Some(&of.branch), report);
                    parts::by_day(&of.month, &of.branch, of.link(), &|date| of.tally_on(report, date), rate, year)
                })
            });
            let workflows = {
                let of = of.clone();
                move || (of.report)().as_ref().and_then(|report| report.branches.get(&of.branch)).map(|data| model::workflow_rows(&data.workflows_on(of.day()))).unwrap_or_default()
            };
            let most = {
                let (of, failures) = (of.clone(), failures_on(false));
                move || (of.report)().as_deref().map(&failures).unwrap_or_default()
            };
            let failed_runs = {
                let (of, failures, allowed) = (of.clone(), failures_on(false), failures_on(true));
                move || (of.report)().as_deref().map(|report| (report.links(), failures(report), allowed(report)))
            };
            view! {
                {header}
                {of.headline()}
                {of.day_strip()}
                {by_day}
                <div class="columns">
                    {workflows_table(workflows, filter)}
                    {if jobs { most_failed_jobs(most, filter).into_any() } else { no_failures().into_any() }}
                </div>
                // The tests which failed, which is by when their runs were, and may be when no
                // commit failed, as a rerun of an earlier one may be.
                {plugin::period(month, day, branch)}
                // The runs which failed, when any did.
                {failed.then(|| view! {
                    <section id="failed-runs">
                        <h2 class="failed">"Failed runs"</h2>
                        {failure_table(failed_runs, filter)}
                    </section>
                })}
            }
            .into_any()
        }
    }
}

/// In the place of the jobs which failed, when none did.
fn no_failures() -> impl IntoView + use<> {
    view! {
        <section class="no-failures">
            <span class="tick" aria-hidden="true">"✓"</span>
            <p>"No failures"</p>
        </section>
    }
}

/// The workflows, with those that failed most first. Picking one that failed lists its
/// failed runs.
fn workflows_table(rows: impl Fn() -> Vec<(String, Counts)> + Send + Sync + 'static, filter: Filter) -> impl IntoView {
    render::live(move || {
        let rows = rows();
        // Each column is shaded by the most in it.
        let most = |count: fn(&Counts) -> u32| f64::from(rows.iter().map(|(_, c)| count(c)).max().unwrap_or_default());
        let count = |count: u32, shade, most| Cell::Count { text: count.to_string(), shade: Some(shade), value: f64::from(count), most };
        let (passed, failed, cancelled) = (most(|c| c.success), most(|c| c.failure), most(|c| c.cancelled));
        let chosen = filter.workflow.get();
        let head = |text: &str, name: &str, title: Option<&str>| Head { text: text.into(), number: !text.is_empty(), name: name.into(), title: title.map(str::to_string), ..Head::default() };
        let table = Table {
            head: vec![
                head("", "", None),
                head("Passed", "", None),
                head("✓", "passed", Some("Runs of the workflow which passed")),
                head("✗", "failed", Some("Runs of the workflow which failed")),
                head("⊘", "cancelled", Some("Runs of the workflow which were cancelled")),
            ],
            rows: rows
                .iter()
                .map(|(name, counts)| {
                    vec![
                        Cell::Name(name.clone()),
                        Cell::Rate { text: rate_text(counts.pass_rate), rate: Rate::of(counts.pass_rate), title: None },
                        count(counts.success, Shade::Passed, passed),
                        count(counts.failure, Shade::Failed, failed),
                        count(counts.cancelled, Shade::Cancelled, cancelled),
                    ]
                })
                .collect(),
            name: "workflows".into(),
            // Only failed runs are listed, and not those which were cancelled.
            picks: rows.iter().map(|(name, counts)| (counts.failure > 0).then(|| Filter::pick(name, None))).collect(),
            picked: rows.iter().position(|(name, counts)| counts.failure > 0 && chosen.as_ref() == Some(name)),
            pick_title: Some("List the runs of this workflow which failed".into()),
            faded: rows.iter().enumerate().filter(|(_, (_, counts))| counts.failure + counts.cancelled == 0).map(|(at, _)| at).collect(),
            ..Table::default()
        };
        vec![Node::Section { name: String::new(), of: vec![Node::Heading { text: "Workflows".into(), tone: Tone::Plain, state: None, why: None, href: None }, Node::Table(table)] }]
    })
}

/// All the branches in a month, or on a day of it: how each went on each day, and the tests
/// which failed most on any of them.
fn all_branches(of: &Of, ran: bool) -> AnyView {
    let (month, day) = (of.month.as_str(), of.day());
    if !ran {
        parts::no_headline();
        let days = of.live(|of, report| {
            // The branches are noted even when CI did not run, so a new one flashes when it does.
            flash::rows(&flash::on_page("branches"), report.branch_names(&files::branches()).iter().map(|name| (name.as_str(), 0)));
            vec![parts::day_strip(&of.month, of.day(), "", of.link(), &|date| of.tally_on(report, date))]
        });
        return view! { {days} {nothing("any branch", day)} {plugin::period(month, day, "")} }.into_any();
    }
    let page = of.live(|of, report| {
        let (month, day, link) = (of.month.as_str(), of.day(), of.link());
        let tally_of = |date: &str| report.tally(None, Some(date));
        let names = report.branch_names(&files::branches());
        let dates = model::days_of(month);
        // Read here, so that a page left open into the next day says so.
        let today = crate::app::day();
        let cell = |name: &str, date: &str| {
            let on = Some(report.tally(Some(name), Some(date))).filter(|t| t.with_ci > 0);
            // A dot has no text, so its title says how many commits there were.
            let title = Tally::describe_day(on, &format!("{name}, {date}"), date, &today);
            // It flashes when how the day went changes, and not when another day starts.
            let shows = Some(Tally::describe(on, &format!("{name}, {date}")));
            GridCell { text: String::new(), title, href: on.map(|_| link(month, Some(date), name)), rate: Rate::of(on.and_then(|t| t.rate())), shows }
        };
        let grid = Grid {
            head: dates.iter().map(|date| (date[8..].to_string(), None)).collect(),
            total: day.map_or_else(|| month_name(month).to_string(), |d| d[8..].to_string()),
            rows: names
                .iter()
                .map(|name| {
                    let total = report.tally(Some(name), day);
                    GridRow {
                        name: name.clone(),
                        href: Some(link(month, day, name)),
                        cells: dates.iter().map(|date| cell(name, date)).collect(),
                        total: GridCell { text: rate_text(total.rate()), title: total.title(), href: None, rate: Rate::of(total.rate()), shows: None },
                    }
                })
                .collect(),
            current: day.and_then(|day| dates.iter().position(|date| date == day)),
            dots: true,
            flash: Some("branches".into()),
        };
        let mut page = vec![parts::headline(report.tally(None, day), true), parts::day_strip(month, day, "", link, &tally_of)];
        if day.is_none() {
            page.extend(parts::by_day(month, "", link, &tally_of, report.tally(None, None).rate(), year_rate(month, None, report)));
        }
        page.push(Node::note("How each branch went on each day. A branch links to it in the month, and a day to the branch on it."));
        page.push(Node::Grid(grid));
        page
    });
    view! { {page} {plugin::period(month, day, "")} }.into_any()
}
