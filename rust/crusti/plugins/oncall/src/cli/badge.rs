//! `oncall badge` writes who is on-call, and how it is going, as an SVG image. It reads the
//! same data as the site, from files, and works out the colour the same way, so the two agree.

use crate::status::{self, Inputs, Reports, Tested};
use crate::{Had, Tasks};
use crusti_sdk::model::{Report, day_of, seconds_of};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use crusti_junit::TestMonth;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The options. Each one takes a value.
#[derive(Default)]
struct Options {
    rotation: Option<String>,
    tasks: Option<String>,
    checked: Option<String>,
    reports: Option<String>,
    tests: Option<String>,
    avatar: Option<String>,
    avatar_of: Option<String>,
    out: Option<String>,
    now: Option<String>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Options, String> {
        let mut options = Options::default();
        let mut args = args.iter();
        while let Some(option) = args.next() {
            // Match the option name first, so an unknown option gets the unknown-option error.
            let to = match option.as_str() {
                "--rotation" => &mut options.rotation,
                "--tasks" => &mut options.tasks,
                "--checked" => &mut options.checked,
                "--reports" => &mut options.reports,
                "--tests" => &mut options.tests,
                "--avatar" => &mut options.avatar,
                "--avatar-of" => &mut options.avatar_of,
                "--out" => &mut options.out,
                "--now" => &mut options.now,
                _ => return Err(format!("Unknown option of badge: {option}\n\n{}", super::USAGE)),
            };
            *to = Some(args.next().filter(|value| !value.starts_with('-')).ok_or_else(|| format!("{option} needs a value"))?.clone());
        }
        Ok(options)
    }
}

fn needed<'a>(option: &'a Option<String>, name: &str) -> Result<&'a str, String> {
    option.as_deref().ok_or_else(|| format!("badge needs --{name}\n\n{}", super::USAGE))
}

/// Reads a JSON file. Returns `Ok(None)` if the file does not exist, and `Err` if it exists
/// but cannot be read, with why.
fn file<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map(Some).map_err(|e| e.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// One month's file: `Ok(None)` if it does not exist, `Err` if it cannot be read.
type Month<T> = Result<Option<Rc<T>>, String>;

/// The reports and test results. Each directory holds one `<YYYY-MM>.json` file per month,
/// like `stats/month/` and `junit/months/` in the bucket. Each file is read once.
struct Files {
    reports: PathBuf,
    tests: Option<PathBuf>,
    read_reports: RefCell<HashMap<String, Month<Report>>>,
    read_tests: RefCell<HashMap<String, Month<TestMonth>>>,
}

impl Files {
    fn new(reports: &str, tests: Option<&str>) -> Result<Files, String> {
        for directory in std::iter::once(reports).chain(tests) {
            if !Path::new(directory).is_dir() {
                return Err(format!("{directory} is not a directory"));
            }
        }
        Ok(Files { reports: reports.into(), tests: tests.map(PathBuf::from), read_reports: RefCell::default(), read_tests: RefCell::default() })
    }

    fn of(directory: &Path, month: &str) -> PathBuf {
        directory.join(format!("{month}.json"))
    }

    fn month<T: serde::de::DeserializeOwned>(read: &RefCell<HashMap<String, Month<T>>>, directory: &Path, month: &str) -> Month<T> {
        read.borrow_mut().entry(month.to_string()).or_insert_with(|| file(&Files::of(directory, month)).map(|read| read.map(Rc::new))).clone()
    }
}

impl Inputs for Files {
    fn reports(&self, months: &[String]) -> Option<Reports> {
        let read: Vec<(String, Month<Report>)> = months.iter().map(|month| (month.clone(), Files::month(&self.read_reports, &self.reports, month))).collect();
        Some(Reports {
            problems: read.iter().filter(|(_, report)| report.is_err()).map(|(month, _)| month.clone()).collect(),
            months: read.into_iter().map(|(month, report)| (month, report.ok().flatten())).collect(),
        })
    }

    fn tested(&self, of: &crusti_junit::RunsOf) -> Option<Tested> {
        let mut found = Tested::default();
        for month in &of.months {
            match self.tests.as_ref().map(|tests| Files::month(&self.read_tests, tests, month)) {
                Some(Ok(Some(tests))) => found.runs.extend(crusti_junit::runs_asked(&tests.runs, of)),
                // A missing month of test results is only a gap if that month has a report.
                Some(Ok(None)) | None => found.missing |= self.has_report(month),
                Some(Err(_)) => found.problems = true,
            }
        }
        Some(found)
    }

    // Files are read as they are now, so they are never out of date.
    fn old_report(&self, _: &str) -> bool {
        false
    }

    fn has_report(&self, month: &str) -> bool {
        Files::of(&self.reports, month).exists()
    }

    fn with_tests(&self) -> bool {
        self.tests.is_some()
    }
}

/// The largest picture the badge will hold. A README loads the whole badge on every view, and
/// the picture is drawn 17 pixels wide.
const AVATAR_BYTES: u64 = 64 * 1024;

/// Reads the picture for the badge. If the picture cannot be used, this warns and returns
/// None, and the badge is written without it. A fresh badge matters more than the picture.
fn picture(path: &str, of: Option<&str>, who: &str, warned: &mut Vec<String>) -> Option<Vec<u8>> {
    // The caller fetched the picture for the person it expected. Shifts change, so check.
    if of.is_some_and(|of| !of.eq_ignore_ascii_case(who)) {
        warned.push(format!("{path} is a picture of {}, but {who} is on-call, so the badge has no picture", of.unwrap_or_default()));
        return None;
    }
    // Read one byte past the limit at most, so a huge file or an endless pipe is never loaded.
    let mut image = Vec::new();
    let read = std::fs::File::open(path).and_then(|file| file.take(AVATAR_BYTES + 1).read_to_end(&mut image));
    let why = match read {
        Ok(_) if image.len() as u64 > AVATAR_BYTES => format!("is larger than {} KiB", AVATAR_BYTES / 1024),
        Ok(_) if !crate::badge::is_picture(&image) => "is not a PNG, JPEG or GIF".to_string(),
        Ok(_) => return Some(image),
        Err(e) => format!("could not be read ({e})"),
    };
    warned.push(format!("{path} {why}, so the badge has no picture"));
    None
}

/// Warns about task lists that change the colour or may be incomplete. `read` is the result
/// of reading the file.
fn warn_of_tasks(path: &str, read: &Result<Option<Rc<Tasks>>, String>, now: &str, warned: &mut Vec<String>) {
    match read {
        Ok(Some(tasks)) if tasks.had() != Had::Loaded => warned.push(format!("{path} does not say when it was made, so the badge shows overdue")),
        Ok(Some(tasks)) => {
            if tasks.stale(now) {
                warned.push(format!("{path} was made more than {} hours before {now}, so its empty lists count as overdue", crate::tasks::STALE_HOURS));
            }
            // Partial reviews change no list, so the site says nothing of them here either.
            let partial: Vec<&str> = tasks.partial.iter().map(String::as_str).filter(|key| *key != "reviews").collect();
            if !partial.is_empty() {
                warned.push(format!("{path} says GitHub did not return everything ({}), so tasks may be missing, and a list with none counts as overdue", partial.join(", ")));
            }
        }
        Ok(None) => warned.push(format!("{path} does not exist, so the badge shows overdue")),
        Err(why) => warned.push(format!("{path} could not be read ({why}), so the badge shows overdue")),
    }
}

/// Warns about each month's file that the status asked for and could not use, or that is out
/// of date. `heard` is when whatever makes the reports was last heard from. Returns whether a warning explains a
/// failing list that is not fully known.
fn warn_of_months(files: &Files, heard: Option<&str>, now: &str, warned: &mut Vec<String>) -> bool {
    // The failing list is only left out of the colour for the months of the last hours.
    let (lately, this) = (crusti_sdk::model::months_back(now, status::FAILING_HOURS), now.get(..7).unwrap_or_default());
    let mut explained = false;
    let mut reports: Vec<(String, Month<Report>)> = files.read_reports.borrow().iter().map(|(month, read)| (month.clone(), read.clone())).collect();
    reports.sort_by(|a, b| a.0.cmp(&b.0));
    for (month, read) in reports {
        let (at, recent) = (files.reports.display(), lately.contains(&month));
        // Only this month's report is expected. A month before it may be from before the site.
        let missing = read.as_ref().is_ok_and(Option::is_none);
        let what = match read {
            Ok(None) if month == this => format!("There is no report of {month} in {at}, so the badge leaves out what failed lately"),
            // A month before only matters if a job has kept failing since then.
            Ok(None) => format!("There is no report of {month} in {at}. If there should be one, the badge may miss a job that has failed since then"),
            Err(why) => format!("The report of {month} in {at} could not be read ({why}), so the badge may miss what failed then"),
            Ok(Some(report)) if recent && crate::of_reports_at(&[&report], heard, now, crate::Known::Complete) != crate::Known::Complete => {
                format!("The report of {month} in {at} is out of date (made {}), so the badge leaves out what failed lately", report.generated)
            }
            Ok(Some(_)) => continue,
        };
        explained |= if missing { month == this } else { recent };
        warned.push(what);
    }
    let Some(directory) = &files.tests else { return explained };
    let mut tests: Vec<(String, Month<TestMonth>)> = files.read_tests.borrow().iter().map(|(month, read)| (month.clone(), read.clone())).collect();
    tests.sort_by(|a, b| a.0.cmp(&b.0));
    for (month, read) in tests {
        let at = directory.display();
        let what = match read {
            // A missing month of test results is only a gap if that month has a report.
            Ok(None) if files.has_report(&month) => format!("There are no test results of {month} in {at}"),
            Err(why) => format!("The test results of {month} in {at} could not be read ({why})"),
            _ => continue,
        };
        explained = true;
        warned.push(format!("{what}, so the badge may miss what failed then"));
    }
    explained
}

/// Writes the badge and returns one line: who is on-call and how it is going. `now` is the
/// time to work it out for, unless `--now` gives another. Prints the warnings to stderr, even
/// when the command then fails.
pub fn run(args: &[String], now: &str) -> Result<String, String> {
    let mut warned = Vec::new();
    let said = written(args, now, &mut warned);
    for warning in &warned {
        eprintln!("Warning: {warning}");
    }
    said
}

/// Writes the badge. Adds a warning to `warned` for each input the badge could not use.
fn written(args: &[String], now: &str, warned: &mut Vec<String>) -> Result<String, String> {
    let options = Options::parse(args)?;
    let now = options.now.as_deref().unwrap_or(now);
    // Require a full time. Every age check silently passes if `now` does not parse.
    let day = day_of(now).filter(|_| seconds_of(now).is_some()).ok_or_else(|| format!("\"{now}\" is not a time (YYYY-MM-DDTHH:MM:SSZ)"))?;
    let out = Path::new(needed(&options.out, "out")?);
    if options.avatar_of.is_some() && options.avatar.is_none() {
        return Err("--avatar-of needs --avatar".into());
    }
    let path = needed(&options.rotation, "rotation")?;
    let rotation = super::read(path)?;
    // `publish` refuses a rotation with problems, so the site never shows one. Nor does this.
    super::checked(&rotation, path)?;
    let who = rotation.oncall(day);
    let path = needed(&options.tasks, "tasks")?;
    let read = file::<Tasks>(Path::new(path)).map(|tasks| tasks.map(Rc::new));
    // With nobody on-call the badge shows no status, so nothing about the status is warned of.
    if who.is_some() {
        warn_of_tasks(path, &read, now, warned);
    }
    // Task lists with no time in them count as unreadable, as on the site.
    let (tasks, had) = match read {
        Ok(Some(tasks)) => (Some(tasks.clone()), tasks.had()),
        Ok(None) => (None, Had::Missing),
        Err(_) => (None, Had::Unreadable),
    };
    let files = Files::new(needed(&options.reports, "reports")?, options.tests.as_deref())?;
    // When the reports were last checked, if that was given. The task lists stand in if it
    // was not, or it cannot be used, which is warned of: they are weaker evidence.
    let checked = options.checked.as_ref().map(|path| (path, file::<crate::Checked>(Path::new(path))));
    let at = match &checked {
        None => None,
        Some((_, Ok(Some(checked)))) if seconds_of(&checked.checked).is_some() => Some(checked.checked.as_str()),
        Some((path, read)) => {
            let why = match read {
                Ok(Some(_)) => "does not say when the reports were last checked, as YYYY-MM-DDTHH:MM:SSZ".to_string(),
                Ok(None) => "does not exist".to_string(),
                Err(why) => format!("could not be read ({why})"),
            };
            // With nobody on-call the badge shows no status, so nothing about it is warned of.
            if who.is_some() {
                warned.push(format!("{path} {why}, so when the task lists were made stands in for it"));
            }
            None
        }
    };
    let made = tasks.as_ref().map(|tasks| tasks.generated.clone());
    let heard = crate::heard(at, made.as_deref()).map(str::to_string);
    let waiting = status::waiting(now, tasks, had, false).ok_or("The task lists are not known")?;
    let failed = status::repeats(day, &files).and_then(|repeats| status::failed(now, heard.as_deref(), repeats, &files));
    let known = failed.as_ref().is_none_or(|failed| failed.known == crate::Known::Complete);
    // The site works out no status when nobody is on-call, so the badge shows none either.
    let status = who.map(|_| status::overall(waiting, failed, now));
    // Say so if the failing list was left out and no file explains why.
    if who.is_some() && !warn_of_months(&files, heard.as_deref(), now, warned) && !known {
        warned.push("What failed lately is not fully known, so the badge leaves it out".into());
    }
    // Nobody on-call means no picture, so skip the file.
    let avatar = who.zip(options.avatar.as_deref()).and_then(|(who, path)| picture(path, options.avatar_of.as_deref(), who, warned));
    let svg = crate::badge::svg(who, status, avatar.as_deref(), Some(now))?;
    if let Some(directory) = out.parent().filter(|directory| !directory.as_os_str().is_empty()) {
        std::fs::create_dir_all(directory).map_err(|e| format!("{} could not be made: {e}", directory.display()))?;
    }
    // Write beside it and rename, so whatever reads the badge never gets part of one.
    let beside = out.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&beside, svg).and_then(|()| std::fs::rename(&beside, out)).map_err(|e| {
        let _ = std::fs::remove_file(&beside);
        format!("{} could not be written: {e}", out.display())
    })?;
    Ok(match (who, status) {
        (Some(who), Some(status)) => format!("{who}: {}\n", status.oncall_said()),
        _ => "nobody\n".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = "2026-12-09T12:00:00Z";
    const YAML: &str = "start_date: 2026-11-29\nupdated: 2026-12-01\nrotation:\n- ann\n- bob\n- cat\n";

    /// A directory of input files for one test. Dropping it removes the directory.
    struct Kept(PathBuf);

    impl Kept {
        fn new(name: &str) -> Kept {
            let directory = std::env::temp_dir().join(format!("oncall-badge-{}-{name}", std::process::id()));
            std::fs::create_dir_all(directory.join("reports")).unwrap();
            std::fs::write(directory.join("rotation.yaml"), YAML).unwrap();
            Kept(directory)
        }

        fn at(&self, name: &str) -> String {
            self.0.join(name).display().to_string()
        }

        fn run(&self, more: &[&str]) -> Result<String, String> {
            let (rotation, tasks, reports, out) = (self.at("rotation.yaml"), self.at("tasks.json"), self.at("reports"), self.at("out/badge.svg"));
            let mut args: Vec<String> = ["--rotation", &rotation, "--tasks", &tasks, "--reports", &reports, "--out", &out].map(String::from).to_vec();
            args.extend(more.iter().map(|arg| arg.to_string()));
            run(&args, NOW)
        }

        fn badge(&self) -> String {
            std::fs::read_to_string(self.0.join("out/badge.svg")).unwrap()
        }
    }

    impl Drop for Kept {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn it_is_clear_when_nothing_waits_and_nothing_failed() {
        let kept = Kept::new("clear");
        let tasks = Tasks { generated: NOW.into(), repo: "o/r".into(), ..Tasks::default() };
        std::fs::write(kept.0.join("tasks.json"), serde_json::to_string(&tasks).unwrap()).unwrap();
        assert_eq!(kept.run(&[]).as_deref(), Ok("bob: nothing is overdue\n"));
        let badge = kept.badge();
        assert!(badge.contains(r#"<text class="clear""#) && badge.contains(">bob</text>"), "{badge}");
    }

    #[test]
    fn it_is_not_clear_when_the_task_lists_are_not_there_or_are_old() {
        let kept = Kept::new("unknown");
        assert_eq!(kept.run(&[]).as_deref(), Ok("bob: something is overdue\n"));
        assert!(kept.badge().contains(r#"<text class="overdue""#));
        // Task lists made days ago are overdue too.
        let tasks = Tasks { generated: "2026-12-01T12:00:00Z".into(), repo: "o/r".into(), ..Tasks::default() };
        std::fs::write(kept.0.join("tasks.json"), serde_json::to_string(&tasks).unwrap()).unwrap();
        assert_eq!(kept.run(&[]).as_deref(), Ok("bob: something is overdue\n"));
        // So are task lists that cannot be read.
        std::fs::write(kept.0.join("tasks.json"), "{").unwrap();
        assert_eq!(kept.run(&[]).as_deref(), Ok("bob: something is overdue\n"));
    }

    /// This month's report, made half an hour ago. `Build` failed in the same job on the two
    /// newest commits of main.
    const FAILING: &str = r#"{"repo": "o/r", "generated": "2026-12-09T11:30:00Z", "branches": {"main": {
        "history": [
            {"sha": "c0", "date": "2026-12-09T11:00:00Z", "title": "c0", "checks": {"Build": ["failure"]}, "runs": {"Build": ["2"]}},
            {"sha": "c1", "date": "2026-12-09T10:00:00Z", "title": "c1", "checks": {"Build": ["failure"]}, "runs": {"Build": ["1"]}}],
        "failures": [
            {"sha": "c0", "workflow": "Build", "run_id": 2, "jobs": ["linux"]},
            {"sha": "c1", "workflow": "Build", "run_id": 1, "jobs": ["linux"]}]}}}"#;

    fn clear_tasks(kept: &Kept) {
        let tasks = Tasks { generated: NOW.into(), repo: "o/r".into(), ..Tasks::default() };
        std::fs::write(kept.0.join("tasks.json"), serde_json::to_string(&tasks).unwrap()).unwrap();
    }

    #[test]
    fn it_is_overdue_when_main_failed_twice_in_a_row() {
        let kept = Kept::new("failing");
        clear_tasks(&kept);
        std::fs::write(kept.0.join("reports/2026-12.json"), FAILING).unwrap();
        assert_eq!(kept.run(&[]).as_deref(), Ok("bob: something is overdue\n"));
        assert!(kept.badge().contains(r#"<text class="overdue""#));
    }

    #[test]
    fn it_is_overdue_when_main_failed_on_more_than_3_commits() {
        // Four commits each failed once, in a different workflow, so nothing failed twice in a row.
        let commit = |n: u32| format!(r#"{{"sha": "c{n}", "date": "2026-12-09T{:02}:00:00Z", "title": "c{n}", "checks": {{"W{n}": ["failure"]}}, "runs": {{"W{n}": ["{n}"]}}}}"#, 7 + n);
        let failure = |n: u32| format!(r#"{{"sha": "c{n}", "workflow": "W{n}", "run_id": {n}, "jobs": ["linux"]}}"#);
        let report = |commits: u32| {
            let (history, failures): (Vec<String>, Vec<String>) = (1..=commits).rev().map(|n| (commit(n), failure(n))).unzip();
            format!(r#"{{"repo": "o/r", "generated": "2026-12-09T11:30:00Z", "branches": {{"main": {{"history": [{}], "failures": [{}]}}}}}}"#, history.join(","), failures.join(","))
        };
        let kept = Kept::new("often");
        clear_tasks(&kept);
        std::fs::write(kept.0.join("reports/2026-12.json"), report(4)).unwrap();
        assert_eq!(kept.run(&[]).as_deref(), Ok("bob: something is overdue\n"));
        // Three is not more than 3.
        std::fs::write(kept.0.join("reports/2026-12.json"), report(3)).unwrap();
        assert_eq!(kept.run(&[]).as_deref(), Ok("bob: nothing is overdue\n"));
    }

    #[test]
    fn a_report_which_cannot_be_read_is_warned_of_and_left_out_as_the_site_does() {
        let kept = Kept::new("report");
        clear_tasks(&kept);
        std::fs::write(kept.0.join("reports/2026-12.json"), "{").unwrap();
        let files = Files::new(&kept.at("reports"), None).unwrap();
        assert_eq!(files.reports(&["2026-11".into(), "2026-12".into()]).unwrap().problems, vec!["2026-12".to_string()]);
        assert!(files.has_report("2026-12") && !files.has_report("2026-11"));
        // The badge leaves out what failed, because that is not known, and warns about it.
        let mut warned = Vec::new();
        let args: Vec<String> = ["--rotation", &kept.at("rotation.yaml"), "--tasks", &kept.at("tasks.json"), "--reports", &kept.at("reports"), "--out", &kept.at("b.svg")].map(String::from).to_vec();
        assert_eq!(written(&args, NOW, &mut warned).as_deref(), Ok("bob: nothing is overdue\n"));
        assert_eq!(warned.len(), 2, "{warned:?}");
        // The month before counts too: the status reads it.
        assert!(warned[0].starts_with("There is no report of 2026-11 in ") && warned[1].starts_with("The report of 2026-12 in "), "{warned:?}");
        // A missing report of this month gets a warning too.
        std::fs::remove_file(kept.0.join("reports/2026-12.json")).unwrap();
        let mut warned = Vec::new();
        written(&args, NOW, &mut warned).unwrap();
        assert!(warned.iter().any(|warning| warning.starts_with("There is no report of 2026-12 in ")), "{warned:?}");
    }

    #[test]
    fn it_warns_about_task_lists_that_are_old_or_partial() {
        let kept = Kept::new("warned");
        let args: Vec<String> = ["--rotation", &kept.at("rotation.yaml"), "--tasks", &kept.at("tasks.json"), "--reports", &kept.at("reports"), "--out", &kept.at("b.svg")].map(String::from).to_vec();
        let warned = |args: &[String]| {
            let mut warned = Vec::new();
            written(args, NOW, &mut warned).unwrap();
            warned
        };
        assert!(warned(&args)[0].ends_with("tasks.json does not exist, so the badge shows overdue"));
        let tasks = Tasks { generated: "2026-12-09T05:00:00Z".into(), repo: "o/r".into(), partial: vec!["reviews".into(), "triage".into()], ..Tasks::default() };
        std::fs::write(kept.0.join("tasks.json"), serde_json::to_string(&tasks).unwrap()).unwrap();
        let said = warned(&args);
        assert!(said[0].ends_with(&format!("was made more than 6 hours before {NOW}, so its empty lists count as overdue")), "{said:?}");
        // Partial reviews change no list, so only the triage list is named.
        assert!(said[1].contains("says GitHub did not return everything (triage), so tasks may be missing"), "{said:?}");
        std::fs::write(kept.0.join("tasks.json"), serde_json::to_string(&Tasks { repo: "o/r".into(), ..Tasks::default() }).unwrap()).unwrap();
        assert!(warned(&args)[0].ends_with("tasks.json does not say when it was made, so the badge shows overdue"));
        // An unreadable file gets the reason.
        std::fs::write(kept.0.join("tasks.json"), "{").unwrap();
        let said = warned(&args);
        assert!(said[0].contains("tasks.json could not be read (EOF while parsing") && said[0].ends_with("so the badge shows overdue"), "{said:?}");
    }

    #[test]
    fn it_warns_about_a_report_that_is_out_of_date_whatever_else_it_warns_about() {
        let kept = Kept::new("stale");
        clear_tasks(&kept);
        // This month's report was made two days ago and the month is not over.
        let report = FAILING.replace(r#""generated": "2026-12-09T11:30:00Z""#, r#""generated": "2026-12-07T11:30:00Z", "until": "2027-01-01T00:00:00Z""#);
        assert!(report.contains("until"));
        std::fs::write(kept.0.join("reports/2026-12.json"), report).unwrap();
        let args: Vec<String> = ["--rotation", &kept.at("rotation.yaml"), "--tasks", &kept.at("tasks.json"), "--reports", &kept.at("reports"), "--out", &kept.at("b.svg")].map(String::from).to_vec();
        // The task lists were made just now, so whatever makes the report is still running:
        // nothing has changed since the report was made. It is not out of date.
        let mut warned = Vec::new();
        assert_eq!(written(&args, NOW, &mut warned).as_deref(), Ok("bob: something is overdue\n"));
        assert!(!warned.iter().any(|warning| warning.contains("out of date")), "{warned:?}");
        // The task lists are as old, so it has stopped, and the report is out of date.
        let tasks = Tasks { generated: "2026-12-07T11:30:00Z".into(), repo: "o/r".into(), ..Tasks::default() };
        std::fs::write(kept.0.join("tasks.json"), serde_json::to_string(&tasks).unwrap()).unwrap();
        let mut warned = Vec::new();
        written(&args, NOW, &mut warned).unwrap();
        assert!(warned.iter().any(|warning| warning.starts_with("There is no report of 2026-11 in ") && warning.contains("If there should be one")), "{warned:?}");
        assert!(warned.iter().any(|warning| warning.contains("is out of date (made 2026-12-07T11:30:00Z), so the badge leaves out what failed lately")), "{warned:?}");
        assert!(warned.iter().any(|warning| warning.contains("tasks.json was made more than 6 hours before")), "{warned:?}");
        assert_eq!(warned.len(), 3, "{warned:?}");
    }

    #[test]
    fn when_the_reports_were_last_checked_decides_before_the_task_lists_do() {
        let kept = Kept::new("checked");
        clear_tasks(&kept);
        // This month's report was made two days ago and the month is not over. The task lists
        // were made just now.
        let report = FAILING.replace(r#""generated": "2026-12-09T11:30:00Z""#, r#""generated": "2026-12-07T11:30:00Z", "until": "2027-01-01T00:00:00Z""#);
        std::fs::write(kept.0.join("reports/2026-12.json"), report).unwrap();
        let checked = kept.at("checked.json");
        let args: Vec<String> = ["--rotation", &kept.at("rotation.yaml"), "--tasks", &kept.at("tasks.json"), "--reports", &kept.at("reports"), "--out", &kept.at("b.svg"), "--checked", &checked].map(String::from).to_vec();
        let stale = |warned: &[String]| warned.iter().any(|warning| warning.contains("is out of date (made 2026-12-07T11:30:00Z)"));
        let warned_with = |file: Option<&str>| {
            match file {
                Some(file) => std::fs::write(&checked, file).unwrap(),
                None => drop(std::fs::remove_file(&checked)),
            }
            let mut warned = Vec::new();
            written(&args, NOW, &mut warned).unwrap();
            warned
        };
        let named = |warned: &[String], why: &str| warned.iter().any(|warning| warning.contains("checked.json") && warning.contains(why));
        // The reports were checked just now.
        let fresh = warned_with(Some(&format!(r#"{{"checked": "{NOW}"}}"#)));
        assert!(!stale(&fresh) && !named(&fresh, ""), "{fresh:?}");
        // They were last checked two days ago, so they have stopped, though the task lists go on.
        assert!(stale(&warned_with(Some(r#"{"checked": "2026-12-07T11:30:00Z"}"#))));
        // If it cannot be used, the task lists stand in, and they are fresh. It is warned of.
        for (file, why) in [(None, "does not exist"), (Some("{"), "could not be read"), (Some(r#"{"checked": "lately"}"#), "does not say when"), (Some("{}"), "does not say when")] {
            let warned = warned_with(file);
            assert!(!stale(&warned) && named(&warned, why), "{file:?} {warned:?}");
        }
    }

    #[test]
    fn warnings_are_kept_when_the_command_then_fails() {
        let kept = Kept::new("kept");
        let args: Vec<String> = ["--rotation", &kept.at("rotation.yaml"), "--tasks", &kept.at("tasks.json"), "--reports", &kept.at("none"), "--out", &kept.at("b.svg")].map(String::from).to_vec();
        let mut warned = Vec::new();
        assert!(written(&args, NOW, &mut warned).is_err());
        assert_eq!(warned.len(), 1, "{warned:?}");
    }

    #[test]
    fn it_shows_no_status_when_nobody_is_on_call() {
        let kept = Kept::new("nobody");
        // The rotation has not started, and the task lists are missing.
        std::fs::write(kept.0.join("rotation.yaml"), YAML.replace("start_date: 2026-11-29", "start_date: 2027-01-03")).unwrap();
        let mut warned = Vec::new();
        let args: Vec<String> = ["--rotation", &kept.at("rotation.yaml"), "--tasks", &kept.at("tasks.json"), "--reports", &kept.at("reports"), "--out", &kept.at("b.svg")].map(String::from).to_vec();
        assert_eq!(written(&args, NOW, &mut warned).as_deref(), Ok("nobody\n"));
        // Nothing is warned of a status the badge does not show.
        assert!(warned.is_empty(), "{warned:?}");
        assert_eq!(kept.run(&[]).as_deref(), Ok("nobody\n"));
        let badge = kept.badge();
        assert!(badge.contains(r#"<text class="text""#) && !badge.contains(r#"class="overdue""#), "{badge}");
        assert!(badge.contains(&format!("<title>On-call: nobody (at {NOW})</title>")), "{badge}");
    }

    #[test]
    fn it_refuses_a_rotation_with_problems() {
        let kept = Kept::new("rotation");
        clear_tasks(&kept);
        std::fs::write(kept.0.join("rotation.yaml"), "start_date: 2026-11-29\nupdated: 2026-12-01\nrotation:\n- ann\n- ann\n").unwrap();
        let error = kept.run(&[]).unwrap_err();
        assert!(error.contains("rotation.yaml is wrong:"), "{error}");
        assert!(!kept.0.join("out/badge.svg").exists());
    }

    #[test]
    fn what_it_needs_is_said() {
        let kept = Kept::new("needs");
        assert!(run(&["--out".into(), kept.at("b.svg")], NOW).unwrap_err().starts_with("badge needs --rotation"));
        assert!(kept.run(&["--colour", "red"]).unwrap_err().starts_with("Unknown option of badge: --colour"));
        assert!(kept.run(&["--help"]).unwrap_err().starts_with("Unknown option of badge: --help"));
        assert_eq!(kept.run(&["--now"]), Err("--now needs a value".into()));
        // A day alone is not a time.
        for now in ["2026-12-09", "2026-12-09T12:00", "soon"] {
            assert_eq!(kept.run(&["--now", now]), Err(format!("\"{now}\" is not a time (YYYY-MM-DDTHH:MM:SSZ)")));
        }
        assert_eq!(kept.run(&["--tests", &kept.at("no-such")]), Err(format!("{} is not a directory", kept.at("no-such"))));
        let wrong = kept.at("no-reports");
        let args: Vec<String> = ["--rotation", &kept.at("rotation.yaml"), "--tasks", &kept.at("tasks.json"), "--reports", &wrong, "--out", &kept.at("b.svg")].map(String::from).to_vec();
        assert_eq!(run(&args, NOW), Err(format!("{wrong} is not a directory")));
    }

    #[test]
    fn a_picture_which_cannot_be_used_is_warned_of_and_left_out() {
        let kept = Kept::new("picture");
        clear_tasks(&kept);
        std::fs::write(kept.0.join("avatar"), "<html>Not Found</html>").unwrap();
        let mut warned = Vec::new();
        assert!(picture(&kept.at("avatar"), None, "bob", &mut warned).is_none() && picture(&kept.at("none"), None, "bob", &mut warned).is_none());
        assert_eq!(warned.len(), 2);
        assert!(warned[0].ends_with("is not a PNG, JPEG or GIF, so the badge has no picture"), "{warned:?}");
        // A picture fetched for somebody else is left out, and so is one that is too large.
        let png = crate::badge::png();
        std::fs::write(kept.0.join("ann.png"), &png).unwrap();
        assert!(picture(&kept.at("ann.png"), Some("ann"), "bob", &mut warned).is_none());
        assert!(picture(&kept.at("ann.png"), Some("Bob"), "bob", &mut warned).is_some());
        std::fs::write(kept.0.join("big.png"), [png.as_slice(), &vec![0; AVATAR_BYTES as usize]].concat()).unwrap();
        assert!(picture(&kept.at("big.png"), None, "bob", &mut warned).is_none());
        assert!(warned[2].contains("is a picture of ann, but bob is on-call") && warned[3].contains("is larger than 64 KiB"), "{warned:?}");
        // The command still writes the badge.
        assert_eq!(kept.run(&["--avatar", &kept.at("avatar")]).as_deref(), Ok("bob: nothing is overdue\n"));
        assert!(!kept.badge().contains("<image"));
        // Nor does it hold a picture that was cut short.
        std::fs::write(kept.0.join("avatar"), &png[..10]).unwrap();
        kept.run(&["--avatar", &kept.at("avatar")]).unwrap();
        assert!(!kept.badge().contains("<image"));
        std::fs::write(kept.0.join("avatar"), &png).unwrap();
        kept.run(&["--avatar", &kept.at("avatar")]).unwrap();
        assert!(kept.badge().contains("<image"));
        // It leaves nothing else beside the badge.
        assert_eq!(std::fs::read_dir(kept.0.join("out")).unwrap().count(), 1);
        assert_eq!(kept.run(&["--avatar-of", "bob"]), Err("--avatar-of needs --avatar".into()));
    }
}
