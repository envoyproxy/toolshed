//! A year: all the branches by month, and each branch by week.

use crate::app::fetch::{self, has_report, has_year};
use crate::app::flash;
use crate::app::plugin;
use crate::app::render;
use crate::app::ui;
use super::parts;
use crate::app::this_year;
use crate::chart::{self, Point};
use crate::model::{self, Tally, Trends, month_name, percent, rate_text};
use crate::route::{self, Route, month_href, runs_href};
use crate::view::{Cell, Grid, GridCell, GridRow, Head, Node, Rate, Shade, Tab, Table, TableLook, Tone, View};
use leptos::prelude::*;

/// The reports of the months of a year, and the branches over them, once they are had: from
/// the year's index if there is one, else fetched one by one.
fn year_of(year: i32, keys: &[String]) -> Option<(fetch::Reports, Vec<model::YearRow>)> {
    let reports = fetch::year_reports(year, keys)?;
    let rows = model::year_rows(&reports.months.iter().map(|(_, r)| r.as_deref()).collect::<Vec<_>>(), &crate::app::files::branches());
    Some((reports, rows))
}

fn fetching(year: i32) -> View {
    vec![Node::Fetching(format!("the reports of {year}"))]
}

/// The steps to the year before and the year after, around the year.
fn steps(year: i32, href: impl Fn(i32) -> String) -> Node {
    let before = has_year(year - 1).then(|| (href(year - 1), (year - 1).to_string()));
    let after = (year < this_year() && has_year(year + 1)).then(|| (href(year + 1), (year + 1).to_string()));
    Node::Steps { title: year.to_string(), before, after }
}

fn cell(tally: Option<Tally>, href: String) -> GridCell {
    match tally {
        Some(tally) => GridCell { text: rate_text(tally.rate()), title: tally.title(), href: Some(href), rate: Rate::of(tally.rate()), shows: None },
        None => GridCell { text: "–".into(), ..GridCell::default() },
    }
}

/// All the branches over a year: how each went by month, and all of them by week.
pub fn year_page(year: i32) -> AnyView {
    render::live(move || {
        // Of the day, so that a page left open into a new month fetches it.
        let today = crate::app::day();
        let keys = model::months_of(year, &today);
        let mut page = vec![steps(year, |year| Route::Year(Some(year)).href())];
        let Some((reports, rows)) = year_of(year, &keys) else {
            page.extend(fetching(year));
            return page;
        };
        let problems = (!reports.problems.is_empty()).then(|| ui::problems_note("reports", &reports.problems));
        if rows.is_empty() {
            // The branches are noted even when there are none, so the first to come flashes.
            page.extend(problems);
            flash::rows(&flash::on_page("branches"), std::iter::empty::<(&str, u64)>());
            page.push(Node::note(format!("There are no reports of {year}.")));
            return page;
        }
        let weeks = model::weeks(year, &today, |month| reports.get(month), None);
        let grid = Grid {
            head: keys.iter().map(|key| (month_name(key).to_string(), has_report(key).then(|| month_href(key, None, "")))).collect(),
            total: year.to_string(),
            rows: rows
                .iter()
                .map(|row| GridRow {
                    name: row.branch.clone(),
                    href: Some(Route::Branch { year, branch: row.branch.clone() }.href()),
                    cells: row.months.iter().zip(&keys).map(|(tally, key)| cell(*tally, month_href(key, None, &row.branch))).collect(),
                    total: GridCell { text: rate_text(row.total.rate()), title: row.total.title(), href: None, rate: Rate::of(row.total.rate()), shows: None },
                })
                .collect(),
            flash: Some("branches".into()),
            ..Grid::default()
        };
        page.push(parts::year_tabs(year, &rows, None));
        page.extend(problems);
        page.extend(parts::by_week(&weeks, "", year, rows.iter().fold(model::Tally::default(), |all, row| all + row.total).rate()));
        page.push(Node::Heading { text: "By branch and month".into(), tone: Tone::Plain, state: None, why: None, href: None });
        page.push(Node::note("How many of the commits that CI ran on fully passed, by branch and month. A branch links to how it went over the year, and a month to the branch in it."));
        page.push(Node::Grid(grid));
        page
    })
    .into_any()
}

/// A branch over a year: how it went by week, and its workflows and the jobs which failed most.
pub fn branch_year_page(year: i32, branch: String) -> AnyView {
    let (of, badges) = (branch.clone(), branch.clone());
    let body = move || {
        // Of the day, so that a page left open into a new month fetches it.
        let today = crate::app::day();
        let keys = model::months_of(year, &today);
        let mut page = vec![steps(year, |year| Route::Branch { year, branch: branch.clone() }.href())];
        let Some((reports, rows)) = year_of(year, &keys) else {
            page.extend(fetching(year));
            return page;
        };
        page.push(parts::year_tabs(year, &rows, Some(&branch)));
        if !reports.problems.is_empty() {
            page.push(ui::problems_note("reports", &reports.problems));
        }
        let Some(row) = rows.iter().find(|row| row.branch == branch) else {
            parts::no_headline();
            page.push(Node::note(format!("CI did not run on {branch} in {year}.")));
            return page;
        };
        let weeks = model::weeks(year, &today, |month| reports.get(month), Some(&branch));
        let trends = Trends::of(&weeks, 20);

        // Each week of a workflow, and of a job, links to the month it starts in, filtered.
        let week_link = |week: &model::Week, href: fn(&str, Option<&str>, &str) -> String, pairs: &[(&str, String)]| {
            has_report(week.month()).then(|| route::with_query(&href(week.month(), None, &branch), pairs))
        };
        let workflow_series: Vec<Vec<Point>> = trends
            .workflows
            .iter()
            .map(|(name, _)| {
                weeks
                    .iter()
                    .map(|week| {
                        let runs = week.runs(name);
                        Point {
                            value: runs.rate(),
                            tip: format!("Week of {}: {} of {} runs failed or were cancelled", week.start, runs.bad, runs.runs),
                            href: week_link(week, runs_href, &[("status", "bad".into()), ("workflow", name.clone())]),
                        }
                    })
                    .collect()
            })
            .collect();
        let job_series: Vec<Vec<Point>> = trends
            .jobs
            .iter()
            .map(|(workflow, job, _)| {
                weeks
                    .iter()
                    .map(|week| Point {
                        value: week.job_rate(workflow, job),
                        tip: format!("Week of {}: failed in {} of {} runs", week.start, week.failed(workflow, job), week.runs(workflow).runs),
                        href: week_link(week, month_href, &[("workflow", workflow.clone()), ("job", job.clone())]),
                    })
                    .collect()
            })
            .collect();
        let workflow_max = chart::scale(workflow_series.iter().flatten());
        let job_max = chart::scale(job_series.iter().flatten());
        let failed = |rate: Option<f64>, most: f64| Cell::Count { text: percent(rate), shade: Some(Shade::Failed), value: rate.unwrap_or_default(), most };
        let bars = |name: String, points: Vec<Point>, most: f64| Cell::Of(vec![Node::Bars { name, points, most }]);
        let head = |text: &str, name: &str| Head { text: text.into(), number: !name.is_empty(), name: name.into(), ..Head::default() };

        let workflow_most = trends.workflows.iter().filter_map(|(_, runs)| runs.rate()).fold(0.0, f64::max);
        let workflows = Table {
            look: TableLook::Trends,
            head: vec![head("", ""), head("Failed", "count"), head("Runs", "count"), head("By week", "")],
            rows: trends
                .workflows
                .iter()
                .zip(workflow_series)
                .map(|((name, runs), series)| vec![Cell::Name(name.clone()), failed(runs.rate(), workflow_most), Cell::Muted(format!("{}/{}", runs.bad, runs.runs)), bars(format!("{name}, by week"), series, workflow_max)])
                .collect(),
            // Those which never failed are there, but quieter.
            faded: trends.workflows.iter().enumerate().filter(|(_, (_, runs))| runs.bad == 0).map(|(at, _)| at).collect(),
            ..Table::default()
        };
        let job_rates: Vec<Option<f64>> = trends.jobs.iter().map(|(workflow, _, count)| model::job_rate(*count, trends.runs(workflow).runs)).collect();
        let job_most = job_rates.iter().flatten().copied().fold(0.0, f64::max);
        let jobs = Table {
            look: TableLook::Trends,
            head: vec![head("", ""), head("", ""), head("Failed", "count"), head("Times", "count"), head("By week", "")],
            rows: trends
                .jobs
                .iter()
                .zip(job_series)
                .zip(job_rates)
                .map(|(((workflow, job, count), series), rate)| vec![Cell::Name(job.clone()), Cell::Muted(workflow.clone()), failed(rate, job_most), Cell::Muted(count.to_string()), bars(format!("{workflow} {job}, by week"), series, job_max)])
                .collect(),
            ..Table::default()
        };
        let scale = |most: f64| format!("The bars share a scale, up to {}, and darker ones are higher.", percent(Some(most)));
        page.push(parts::headline(row.total, false));
        page.push(month_strip(&keys, row));
        page.extend(parts::by_week(&weeks, &branch, year, row.total.rate()));
        page.push(Node::Heading { text: "Workflows".into(), tone: Tone::Plain, state: None, why: None, href: None });
        page.push(Node::note(format!("How many runs of each workflow failed or were cancelled, over the year and by week. {}", scale(workflow_max))));
        page.push(Node::Table(workflows));
        page.push(Node::Heading { text: "Failed jobs".into(), tone: Tone::Failed, state: None, why: None, href: None });
        page.push(Node::note(format!("How many runs of its workflow each job failed in, as the reports have the runs of workflows and not of jobs. {}", scale(job_max))));
        page.push(Node::Table(jobs));
        page
    };
    // The page is worked out once for its data. The badges of the branch are added after, so
    // that a badge arriving works out only that.
    let body = render::derived(body);
    let page = move || {
        let page = body.with(Clone::clone);
        if crate::app::day().get(..4) == Some(year.to_string().as_str()) { parts::with_badge_marks(page, &badges) } else { page }
    };
    // A memo, so that the plugins' views are made again only when a month starts, not each day.
    let months = Memo::new(move |_| model::months_of(year, &crate::app::day()));
    view! {
        {render::live(page)}
        // What the plugins have of the branch over the year, if CI ran on it then.
        {move || {
            let months = months.get();
            year_of(year, &months).is_some_and(|(_, rows)| rows.iter().any(|row| row.branch == of)).then(|| plugin::year(&months, year, &of))
        }}
    }
    .into_any()
}

/// The months of a branch, to go to, coloured as the days are.
fn month_strip(keys: &[String], row: &model::YearRow) -> Node {
    // Read here, so that a page left open into the next month says so.
    let today = crate::app::day();
    let months = keys.iter().zip(&row.months).map(|(key, tally)| Tab {
        text: month_name(key).to_string(),
        href: tally.map(|_| month_href(key, None, &row.branch)).unwrap_or_default(),
        // This month is not over yet.
        title: Some(Tally::describe_so_far(*tally, key, today.get(..7) == Some(key.as_str()))),
        // How the month went, and not whether it is over, which changes when another starts.
        shows: Some(Tally::describe(*tally, key)),
        rate: Some(Rate::of(tally.and_then(|t| t.rate()))),
        flash: Some(format!("strip {key}")),
        ..Tab::default()
    });
    Node::Months(months.collect())
}
