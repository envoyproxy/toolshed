//! What is known of what the on-call page is of, as each source of it was had: so that what was
//! not had, or only some of, is never shown as if it were all there was, and so as nothing to
//! do, or green.

/// What the page is of, each fetched on its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    /// What there is to do, `oncall/tasks.json`.
    Tasks,
    /// A month's report, of what was not green.
    Report,
    /// A month's test results.
    TestResults,
    /// How the reviews of pull requests are going, as they are in the tasks, if they were given.
    Reviews,
    /// Who is on-call.
    Rotation,
}

/// How a source was had.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Had {
    /// It is being fetched.
    Loading,
    /// There is none there.
    Missing,
    /// It was fetched, but could not be read.
    Unreadable,
    /// It could not be fetched.
    Failed,
    /// It was had, with nothing in it.
    Empty,
    /// It was had, but only some of it.
    Partial,
    /// It was had, all of it.
    Loaded,
}

/// What is known, as it is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Known {
    /// Nothing yet: it is said that it is being fetched, and nothing is shown as clear.
    Waiting,
    /// It is not there, as it should be, or could not be had: what it would say is not known,
    /// and is not shown as clear, and why is said.
    Unavailable(&'static str),
    /// Some of it: what is shown may be less than there is, so is not shown as clear, and that
    /// is said.
    Partial(&'static str),
    /// All of it, if any: what it says is so, and if it says nothing, there is nothing.
    Complete,
}

impl Known {
    /// Whether what it is of may be shown as clear, if it says nothing is to be done.
    pub fn may_be_clear(self) -> bool {
        self == Known::Complete
    }

    /// What is said of it, if anything is.
    pub fn said(self) -> Option<&'static str> {
        match self {
            Known::Unavailable(said) | Known::Partial(said) => Some(said),
            Known::Waiting | Known::Complete => None,
        }
    }
}

/// What is known of a source, as it was had, and whether there should be one, `expected`: as a
/// month whose report the site lists should have one, and one it does not list need not.
pub fn known(source: Source, had: Had, expected: bool) -> Known {
    use Had::*;
    use Source::*;
    match (source, had) {
        (_, Loading) => Known::Waiting,
        (_, Loaded | Empty) => Known::Complete,
        // Not there, as it need not be.
        (Report | TestResults, Missing) if !expected => Known::Complete,
        (Reviews, Missing) => Known::Complete,
        (Tasks, Missing) => Known::Unavailable("The task lists aren't there, so what's waiting isn't known."),
        (Tasks, Unreadable | Failed) => Known::Unavailable("The task lists couldn't be fetched or read. Reloading the page tries again."),
        (Tasks, Partial) => Known::Partial("The task lists couldn't be updated, so they may be out of date. Reloading the page tries again."),
        (Report, Missing | Unreadable | Failed | Partial) => {
            Known::Unavailable("Some reports couldn't be fetched, so tests may have failed that aren't shown.")
        }
        (TestResults, Missing | Unreadable | Failed | Partial) => {
            Known::Partial("Some test results couldn't be fetched, so some failed tests may not be named.")
        }
        (Reviews, Unreadable | Failed | Partial) => Known::Partial("Some reviews couldn't be read, so their comments and status may be missing."),
        (Rotation, Missing) => Known::Unavailable("There is no rotation."),
        (Rotation, Unreadable) => Known::Unavailable("The rotation could not be read."),
        (Rotation, Failed) => Known::Unavailable("The rotation could not be fetched. Going to it again tries again."),
        (Rotation, Partial) => Known::Partial("The rotation couldn't be updated, so it may be out of date. Reloading the page tries again."),
    }
}

/// What is known of what failed on the default branch, as the reports, and the test results,
/// were had, and what is said of them. The test results only name what failed, so if nothing
/// did, what is not known of them is nothing; what is not known of the reports may be anything.
pub fn of_failing(reports: Known, tests: Known, any_failed: bool) -> (Known, Vec<&'static str>) {
    let tests = if any_failed { tests } else { Known::Complete };
    // Until what is waited on is had, it is waited on, whatever else is not known.
    let all = if tests == Known::Waiting || reports.may_be_clear() { tests } else { reports };
    (all, reports.said().into_iter().chain(tests.said()).collect())
}

/// What is known of what failed lately, as the reports were had, `known`, as of `now`: if any
/// of them is not of all of its month, and was made more than `STALE_HOURS` before, as whatever
/// makes them has stopped, what failed since is not known, so it is not.
pub fn of_reports_at(reports: &[&crusti::model::Report], now: &str, known: Known) -> Known {
    let old = |report: &&&crusti::model::Report| {
        !report.complete && crusti::model::seconds_of(now).is_some_and(|now| crusti::model::seconds_of(&report.generated).is_none_or(|then| now - then > super::STALE_HOURS * 3_600))
    };
    match known {
        Known::Complete if reports.iter().any(|report| old(&report)) => Known::Unavailable("The reports are out of date, so tests may have failed that aren't shown."),
        known => known,
    }
}

/// What is known of the test results what failed is worked out from: those of the months of the
/// last hours, as they were `lately` had, say what failed; and those of the months of the last
/// days, as they were had, `ran`, say when the latest runs were made, so whether what failed twice
/// in a row is failing still, if anything did, `repeated`, as without them it is not taken to be.
pub fn of_failing_tests(lately: Had, ran: Had, repeated: bool) -> Known {
    let bad = |had: Had| match had {
        Had::Failed | Had::Unreadable => 3,
        Had::Missing => 2,
        Had::Loading | Had::Partial => 1,
        Had::Empty | Had::Loaded => 0,
    };
    let had = if repeated && bad(ran) > bad(lately) { ran } else { lately };
    known(Source::TestResults, had, true)
}

/// What is known of the reports what failed is worked out from, as of `now`: `fetched`, each of
/// a month, if it was had, of which those of `problems` could not be, and those `unrefreshed` are
/// as they were, as they could not be had again; and whether the site lists a month as having one,
/// `listed`. Only those of the `hours` before `now` say what failed lately: if any of them is not
/// had, or is old, it is not known. Those of before are only more of what ran before, so that
/// whether what failed lately failed before is known, so them not being had, or being old, as the
/// last report of a month may be, says nothing of what failed lately.
pub fn of_failing_reports(
    fetched: &[(&str, Option<&crusti::model::Report>)],
    problems: &[String],
    now: &str,
    hours: u32,
    unrefreshed: impl Fn(&str) -> bool,
    listed: impl Fn(&str) -> bool,
) -> Known {
    let lately = crusti::model::months_back(now, hours);
    let problem = lately.iter().any(|month| problems.contains(month) || unrefreshed(month));
    let had = |month: &str| fetched.iter().any(|(of, report)| *of == month && report.is_some()) || problems.iter().any(|of| of == month);
    let missing = !crusti::model::months_missing(&lately, now, had, listed).is_empty();
    let had = match (problem, missing) {
        (true, _) => Had::Failed,
        (false, true) => Had::Missing,
        (false, false) => Had::Loaded,
    };
    let reports: Vec<&crusti::model::Report> = fetched.iter().filter(|(month, _)| lately.iter().any(|of| of == month)).filter_map(|(_, report)| *report).collect();
    of_reports_at(&reports, now, known(Source::Report, had, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_test_results_of_the_last_days_count_only_if_anything_failed_twice_in_a_row() {
        assert_eq!(of_failing_tests(Had::Loaded, Had::Loaded, true), Known::Complete);
        assert_eq!(of_failing_tests(Had::Loaded, Had::Failed, false), Known::Complete);
        assert_eq!(of_failing_tests(Had::Loaded, Had::Failed, true), known(Source::TestResults, Had::Failed, true));
        assert_eq!(of_failing_tests(Had::Loaded, Had::Missing, true), known(Source::TestResults, Had::Missing, true));
        assert!(!of_failing_tests(Had::Loaded, Had::Missing, true).may_be_clear());
        assert_eq!(of_failing_tests(Had::Failed, Had::Missing, true), known(Source::TestResults, Had::Failed, true));
        assert_eq!(of_failing_tests(Had::Missing, Had::Loaded, true), known(Source::TestResults, Had::Missing, true));
    }

    #[test]
    fn only_the_reports_of_the_last_hours_say_what_failed_lately() {
        let report = |complete: bool, generated: &str| crusti::model::Report { complete, generated: generated.into(), ..Default::default() };
        let now = "2026-12-08T12:00:00Z";
        let (current, last) = (report(false, "2026-12-08T11:00:00Z"), report(false, "2026-12-01T00:10:00Z"));
        let none = |_: &str| false;
        let all = |_: &str| true;
        let of = |fetched: &[(&str, Option<&crusti::model::Report>)], problems: &[&str], listed: &dyn Fn(&str) -> bool| {
            let problems: Vec<String> = problems.iter().map(|p| p.to_string()).collect();
            of_failing_reports(fetched, &problems, now, 24, none, listed)
        };
        // Last month's, though its last report is not of all of it, and is old.
        assert_eq!(of(&[("2026-11", Some(&last)), ("2026-12", Some(&current))], &[], &all), Known::Complete);
        // Nor if it could not be had, or is not there, though the site lists it, or which there
        // are is not known, as then every month is taken to have one.
        assert_eq!(of(&[("2026-11", None), ("2026-12", Some(&current))], &["2026-11"], &all), Known::Complete);
        assert_eq!(of(&[("2026-11", None), ("2026-12", Some(&current))], &[], &all), Known::Complete);
        // But this month's is.
        let stale = report(false, "2026-12-08T05:59:59Z");
        assert!(matches!(of(&[("2026-11", Some(&last)), ("2026-12", Some(&stale))], &[], &all), Known::Unavailable(_)));
        assert!(matches!(of(&[("2026-11", Some(&last)), ("2026-12", None)], &["2026-12"], &all), Known::Unavailable(_)));
        assert!(matches!(of(&[("2026-11", Some(&last)), ("2026-12", None)], &[], &none), Known::Unavailable(_)));
        assert!(matches!(of_failing_reports(&[("2026-12", Some(&current))], &[], now, 24, |month| month == "2026-12", all), Known::Unavailable(_)));
        // And last month's, in the first hours of this one, as what failed lately is in it.
        let early = "2026-12-01T06:00:00Z";
        let at = |fetched: &[(&str, Option<&crusti::model::Report>)]| of_failing_reports(fetched, &[], early, 24, none, all);
        assert_eq!(at(&[("2026-11", Some(&report(true, "2026-12-01T00:10:00Z"))), ("2026-12", Some(&report(false, "2026-12-01T05:00:00Z")))]), Known::Complete);
        assert!(matches!(at(&[("2026-11", Some(&report(false, "2026-11-30T20:00:00Z"))), ("2026-12", Some(&report(false, "2026-12-01T05:00:00Z")))]), Known::Unavailable(_)));
        assert!(matches!(at(&[("2026-11", None), ("2026-12", Some(&report(false, "2026-12-01T05:00:00Z")))]), Known::Unavailable(_)));
    }

    #[test]
    fn nothing_not_had_is_shown_as_clear() {
        use Had::*;
        use Source::*;
        // Of each source, as each was had, and as it should be there or not: whether it may be
        // shown as clear, and whether anything is said of it, and whether it is waited on.
        let sources = [Tasks, Report, TestResults, Reviews, Rotation];
        let hads = [Loading, Missing, Unreadable, Failed, Empty, Partial, Loaded];
        for source in sources {
            for had in hads {
                for expected in [true, false] {
                    let known = known(source, had, expected);
                    let at = format!("{source:?} {had:?} expected={expected}: {known:?}");
                    match had {
                        Loading => assert_eq!(known, Known::Waiting, "{at}"),
                        Loaded | Empty => assert_eq!(known, Known::Complete, "{at}"),
                        // What could not be had, or only some of, is never clear, and is said.
                        Unreadable | Failed | Partial => assert!(!known.may_be_clear() && known.said().is_some(), "{at}"),
                        // What is not there is clear only if it need not be.
                        Missing => {
                            let optional = matches!(source, Reviews) || (matches!(source, Report | TestResults) && !expected);
                            assert_eq!(known.may_be_clear(), optional, "{at}");
                            assert_eq!(known.said().is_some(), !optional, "{at}");
                        }
                    }
                }
            }
        }
        // As each is said.
        assert_eq!(known(Tasks, Missing, true), Known::Unavailable("The task lists aren't there, so what's waiting isn't known."));
        assert!(matches!(known(Report, Missing, true), Known::Unavailable(_)));
        assert!(matches!(known(TestResults, Failed, true), Known::Partial(_)));
        assert_eq!(known(Rotation, Missing, true).said(), Some("There is no rotation."));
    }

    #[test]
    fn reports_which_are_old_are_not_known() {
        let report = |complete: bool, generated: &str| crusti::model::Report { complete, generated: generated.into(), ..Default::default() };
        let now = "2026-12-07T12:00:00Z";
        let (fresh, edge, old) = (report(false, "2026-12-07T11:00:00Z"), report(false, "2026-12-07T06:00:00Z"), report(false, "2026-12-07T05:59:59Z"));
        let (done, unsaid) = (report(true, "2026-12-01T00:10:00Z"), report(false, ""));
        assert_eq!(of_reports_at(&[&done, &fresh, &edge], now, Known::Complete), Known::Complete);
        let stale = Known::Unavailable("The reports are out of date, so tests may have failed that aren't shown.");
        assert_eq!(of_reports_at(&[&done, &old], now, Known::Complete), stale);
        assert_eq!(of_reports_at(&[&unsaid], now, Known::Complete), stale);
        // And what is less known than that is as it is.
        let missing = known(Source::Report, Had::Missing, true);
        assert_eq!(of_reports_at(&[&old], now, missing), missing);
    }

    #[test]
    fn what_failed_is_known_as_the_reports_and_tests_are() {
        let reports = known(Source::Report, Had::Missing, true);
        let tests = known(Source::TestResults, Had::Failed, true);
        let (complete, waiting) = (Known::Complete, Known::Waiting);
        let said = |known: Known| known.said().unwrap();
        // Test results not had matter only if something failed, which they would name.
        assert_eq!(of_failing(complete, tests, false), (complete, vec![]));
        assert_eq!(of_failing(complete, waiting, false), (complete, vec![]));
        assert_eq!(of_failing(complete, tests, true), (tests, vec![said(tests)]));
        assert_eq!(of_failing(complete, waiting, true), (waiting, vec![]));
        // Reports not had always matter, as what failed is not known, and are said first.
        assert_eq!(of_failing(reports, complete, false), (reports, vec![said(reports)]));
        assert_eq!(of_failing(reports, tests, true), (reports, vec![said(reports), said(tests)]));
        // But not before what is waited on is had, if it matters.
        assert_eq!(of_failing(reports, waiting, true), (waiting, vec![said(reports)]));
        assert_eq!(of_failing(reports, waiting, false), (reports, vec![said(reports)]));
        assert_eq!(of_failing(complete, complete, true), (complete, vec![]));
    }
}
