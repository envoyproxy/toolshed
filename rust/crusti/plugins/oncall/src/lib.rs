//! Who is on-call: the rotation of maintainers, a week each, and the overrides of it, as they
//! are kept beside the site as `oncall/rotation.json`, and what is worked out from them.
//!
//! This crate is the on-call plugin. It also holds the on-call task lists. `views` says what
//! the page and the header badge show, `app` fetches what they are of and draws the widgets,
//! and `cli` is the `oncall` command. The core does not name it: the
//! site passes it in at startup, and it tells the file source where its two kinds are kept.
//!
//! It uses JUnit's test results to name the tests that failed. If JUnit is not registered it
//! works from the reports alone.
//!
//! The rotation, its overrides, and that changing it should not change who is on-call soon are
//! as Raven Black proposed them for Envoy (envoyproxy/envoy#43771).

// Only the `oncall` command makes the image, so it is not built for the web.
#[cfg(not(target_arch = "wasm32"))]
pub mod badge;
mod edit;
mod ical;
mod known;
mod lists;
mod reviews;
pub mod status;
mod tasks;
mod viewed;
pub mod views;

pub use known::{Had, Known, Source, heard, known, of_failing, of_failing_reports, of_failing_tests, of_reports_at};
pub use lists::*;
pub use reviews::{Ci, Decision, Review};
pub use tasks::*;
pub use viewed::*;

#[cfg(target_arch = "wasm32")]
pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod cli;

use crusti::model::{Files, Kind, Named, day_number, day_numbered};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The on-call rotation, as a kind of data.
pub const ROTATION: Kind = Kind("rotation");
/// Where the rotation is kept: one file.
pub const ROTATION_FILES: Files = Files { at: "oncall/rotation", named: Named::One };
/// The on-call task list, as a kind of data.
pub const TASKS: Kind = Kind("tasks");
/// Where the task list is kept: one file.
pub const TASKS_FILES: Files = Files { at: "oncall/tasks", named: Named::One };
/// When the reports were last checked, as a kind of data.
pub const CHECKED: Kind = Kind("checked");
/// Where that is kept: one file, beside the reports.
pub const CHECKED_FILES: Files = Files { at: "stats/checked", named: Named::One };
/// Every kind the plugin keeps as files, with where. The plugin registers exactly these.
pub const KEPT: [(Kind, Files); 3] = [(ROTATION, ROTATION_FILES), (TASKS, TASKS_FILES), (CHECKED, CHECKED_FILES)];

/// When the reports were last checked, as `stats/checked.json` has it. Whatever makes the
/// reports writes it every time it makes one, whether or not the report changed.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Checked {
    pub checked: String,
}

/// The most days an override may be for, which is a year: more than that is of the rotation.
pub const LONGEST_OVERRIDE: i64 = 366;

/// Sunday, as a day of the week from it, which a rotation starts on unless it says otherwise.
pub(crate) fn sunday_of(day: i64) -> i64 {
    // 1970-01-01 was a Thursday.
    day - (day + 4).rem_euclid(7)
}

/// Some days that someone is on-call for, whoever's week they are in.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Override {
    pub start_date: String,
    pub duration_days: u32,
    pub oncall: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Override {
    /// Its first day, and the day after its last.
    pub(crate) fn days(&self) -> Option<(i64, i64)> {
        let start = day_number(&self.start_date)?;
        Some((start, start + i64::from(self.duration_days)))
    }
}

/// The rotation: who is on-call, by GitHub login, for a week each from `start_date`, in turn.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Rotation {
    pub start_date: String,
    /// When it was last changed.
    pub updated: String,
    pub rotation: Vec<String>,
    pub overrides: Vec<Override>,
    /// Where it is kept, and changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Some days in a row, of a week, that someone is on-call for.
#[derive(Clone, Debug, PartialEq)]
pub struct Shift {
    pub start: String,
    pub last: String,
    pub oncall: String,
    /// Whose days they are by the rotation, if they are someone else's.
    pub covering: Option<String>,
    /// Why they are overridden, if they are and it is said.
    pub reason: Option<String>,
}

impl Shift {
    /// How many days it is.
    pub fn days(&self) -> i64 {
        match (day_number(&self.start), day_number(&self.last)) {
            (Some(start), Some(last)) => last - start + 1,
            _ => 0,
        }
    }

    /// Whether a day (`YYYY-MM-DD`) is in it.
    pub fn has(&self, day: &str) -> bool {
        self.start.as_str() <= day && day <= self.last.as_str()
    }

    /// The day after its last, which is when the next starts.
    pub fn until(&self) -> String {
        day_number(&self.last).map_or_else(|| self.last.clone(), |last| day_numbered(last + 1))
    }
}

impl Rotation {
    /// The first day of the week a day is in, and whose it is by the rotation alone.
    pub(crate) fn week(&self, day: i64) -> Option<(i64, &str)> {
        let start = day_number(&self.start_date)?;
        let seats = i64::try_from(self.rotation.len()).ok().filter(|seats| *seats > 0)?;
        let week = (day - start).div_euclid(7);
        Some((start + week * 7, self.rotation[week.rem_euclid(seats) as usize].as_str()))
    }

    /// The day it is known from: the first of the week it was last changed in, or when it
    /// starts if that is later, as it does not say who was on-call before it was as it is.
    pub(crate) fn since(&self) -> Option<i64> {
        let start = day_number(&self.start_date)?;
        let changed = day_number(&self.updated).and_then(|updated| self.week(updated)).map_or(start, |(week, _)| week);
        Some(start.max(changed))
    }

    /// The day (`YYYY-MM-DD`) it is known from, if it is from any.
    pub fn known_from(&self) -> Option<String> {
        self.since().map(day_numbered)
    }

    /// The override of a day, if it has one: the first of them, if they overlap.
    pub(crate) fn override_on(&self, day: i64) -> Option<usize> {
        self.overrides.iter().position(|o| o.days().is_some_and(|(start, end)| start <= day && day < end))
    }

    /// Who is on-call on a day (`YYYY-MM-DD`), if it is one from which that is known.
    pub fn oncall(&self, day: &str) -> Option<&str> {
        let day = day_number(day).filter(|day| self.since().is_some_and(|since| *day >= since))?;
        match self.override_on(day) {
            Some(index) => Some(self.overrides[index].oncall.as_str()),
            None => self.week(day).map(|(_, seat)| seat),
        }
    }

    /// The shifts of the days from `from` up to `until`, of those from which it is known: a
    /// week each, or the parts of one that has an override.
    pub(crate) fn shifts_between(&self, from: i64, until: i64) -> Vec<Shift> {
        let mut shifts: Vec<Shift> = Vec::new();
        let mut last_key = None;
        for day in from.max(self.since().unwrap_or(until))..until {
            let Some((week, seat)) = self.week(day) else { break };
            let overridden = self.override_on(day);
            let key = (week, overridden);
            if last_key == Some(key)
                && let Some(shift) = shifts.last_mut()
            {
                shift.last = day_numbered(day);
                continue;
            }
            last_key = Some(key);
            let over = overridden.map(|index| &self.overrides[index]);
            let oncall = over.map_or(seat, |o| o.oncall.as_str());
            shifts.push(Shift {
                start: day_numbered(day),
                last: day_numbered(day),
                oncall: oncall.to_string(),
                covering: (!same_login(oncall, seat)).then(|| seat.to_string()),
                reason: over.and_then(|o| o.reason.clone()),
            });
        }
        shifts
    }

    /// The shifts of some weeks, from the one a day (`YYYY-MM-DD`) is in.
    pub fn shifts(&self, day: &str, weeks: u32) -> Vec<Shift> {
        let Some((week, _)) = day_number(day).and_then(|day| self.week(day)) else {
            return Vec::new();
        };
        self.shifts_between(week, week + i64::from(weeks) * 7)
    }

    /// A month (`YYYY-MM`) as a calendar has it: the weeks it has days in, each by the Sunday
    /// it is from, and the shifts of each, which are of those of its days from which the
    /// rotation is known.
    pub fn calendar(&self, month: &str) -> Vec<(String, Vec<Shift>)> {
        let days = crusti::model::days_of(month);
        let (Some(first), Some(last)) =
            (days.first().and_then(|day| day_number(day)), days.last().and_then(|day| day_number(day)))
        else {
            return Vec::new();
        };
        (sunday_of(first)..=last).step_by(7).map(|week| (day_numbered(week), self.shifts_between(week, week + 7))).collect()
    }

    /// The shifts from the week of a day (`YYYY-MM-DD`) until everyone in the rotation has had
    /// one, which overrides may have be more weeks than there are of them, but for no more than
    /// two years of them. If it has not started, they are from when it does.
    pub fn coming(&self, day: &str) -> Vec<Shift> {
        let Some((week, _)) = day_number(day).and_then(|day| self.week(day)) else {
            return Vec::new();
        };
        let week = week.max(self.since().unwrap_or(week));
        let turns = (self.rotation.len() as i64 + 1) * 7;
        let overridden = self.overrides.iter().filter_map(Override::days).map(|(_, end)| end).max().unwrap_or(week);
        let limit = overridden.min(week + 2 * 366) + turns;
        let mut end = week + turns;
        loop {
            let shifts = self.shifts_between(week, end);
            let everyone = self.rotation.iter().all(|login| shifts.iter().any(|shift| same_login(&shift.oncall, login)));
            if everyone || end >= limit {
                return shifts;
            }
            end += 7;
        }
    }

    /// Which of the hues someone in the rotation has, of however many there are, by their place
    /// in it, so that those whose weeks are next to each other are not of the same one.
    pub fn hue(&self, login: &str, hues: usize) -> Option<usize> {
        let seats = self.rotation.len();
        let seat = self.rotation.iter().position(|l| same_login(l, login))?;
        // The last is before the first again, which it is not to be the same as either.
        let last = seats > 1 && seat == seats - 1 && seat % hues.max(1) == 0;
        Some(if last { hues / 2 } else { seat % hues.max(1) })
    }

    /// What is wrong with it, if anything is, as it is changed by hand.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if day_number(&self.start_date).is_none() {
            problems.push(format!("It starts from \"{}\", which is not a day.", self.start_date));
        }
        if self.rotation.is_empty() {
            problems.push("There is nobody in it.".to_string());
        }
        // As GitHub has logins, which are the same whatever their case.
        let mut seen = BTreeSet::new();
        for login in &self.rotation {
            if login.trim().is_empty() {
                problems.push("Someone in it has no login.".to_string());
            } else if !is_login(login) {
                problems.push(format!("{login:?} could not be a login on GitHub."));
            } else if !seen.insert(login.trim().to_ascii_lowercase()) {
                problems.push(format!("{login} is in it more than once."));
            }
        }
        let mut days: Vec<(i64, i64, &Override)> = Vec::new();
        for over in &self.overrides {
            if over.oncall.trim().is_empty() {
                problems.push(format!("The override from \"{}\" is of nobody.", over.start_date));
            } else if !is_login(&over.oncall) {
                problems.push(format!("{:?} could not be a login on GitHub.", over.oncall));
            }
            match over.days().filter(|(start, end)| end > start) {
                Some((start, end)) if end - start > LONGEST_OVERRIDE => problems.push(format!(
                    "The override of {} from {} is for more than {LONGEST_OVERRIDE} days.",
                    over.oncall, over.start_date
                )),
                Some((start, end)) => days.push((start, end, over)),
                None => problems.push(format!(
                    "The override of {} from \"{}\" for {} days has no days.",
                    over.oncall, over.start_date, over.duration_days
                )),
            }
        }
        days.sort_by_key(|(start, ..)| *start);
        for pair in days.windows(2) {
            if pair[1].0 < pair[0].1 {
                problems.push(format!(
                    "The overrides of {} from {} and of {} from {} overlap.",
                    pair[0].2.oncall, pair[0].2.start_date, pair[1].2.oncall, pair[1].2.start_date
                ));
            }
        }
        problems
    }
}

/// Whose turn a day is in: their shift on it, and the day they are on-call until with the shift
/// of whoever is after them, if anybody ever is.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub now: Shift,
    pub then: Option<(String, Shift)>,
}

impl Rotation {
    /// Whoever is first, and the day they are on-call from, if that is after a day
    /// (`YYYY-MM-DD`), which is before it starts.
    pub fn first(&self, day: &str) -> Option<(String, Shift)> {
        let from = self.since().filter(|since| day_number(day).is_some_and(|day| day < *since))?;
        Some((day_numbered(from), self.shifts_between(from, from + 1).into_iter().next()?))
    }

    /// The turn a day (`YYYY-MM-DD`) is in, if anybody is on-call on it. Whoever is after them is
    /// found by the days on which who is on-call may change, which are the first of a week and
    /// of an override, and the day after its last, and not by the days between them.
    pub fn turn(&self, day: &str) -> Option<Turn> {
        let today = day_number(day)?;
        let shift = |day: i64| {
            let (week, _) = self.week(day)?;
            self.shifts_between(week, week + 7).into_iter().find(|shift| shift.has(&day_numbered(day)))
        };
        let now = shift(today)?;
        let alone = self.rotation.iter().all(|login| same_login(login, &now.oncall));
        let mut at = today;
        loop {
            at = match self.override_on(at).and_then(|index| self.overrides[index].days()) {
                Some((_, end)) => end,
                None => {
                    let over = self.overrides.iter().filter_map(Override::days).map(|(start, _)| start).filter(|start| *start > at).min();
                    match (alone, over) {
                        // The one there is, who is on-call until an override, if there is one.
                        (true, Some(over)) => over,
                        (true, None) => return Some(Turn { now, then: None }),
                        (false, over) => over.unwrap_or(i64::MAX).min(self.week(at)?.0 + 7),
                    }
                }
            };
            if let Some(next) = shift(at).filter(|next| !same_login(&next.oncall, &now.oncall)) {
                return Some(Turn { now, then: Some((day_numbered(at), next)) });
            }
        }
    }
}

/// Whether it is somewhere on the web, which is all that is linked to of what a rotation says.
pub fn is_web(url: &str) -> bool {
    url.strip_prefix("https://").is_some_and(|rest| !rest.is_empty() && !rest.contains(|c: char| c.is_whitespace() || c.is_control()))
}

/// Whether it could be a login on GitHub, which are of letters, digits and hyphens, and
/// nothing around them.
pub fn is_login(login: &str) -> bool {
    !login.is_empty() && login.len() <= 39 && login.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Whether two logins are the same, as GitHub has them, which is whatever their case.
pub fn same_login(one: &str, other: &str) -> bool {
    one.trim().eq_ignore_ascii_case(other.trim())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn rotation(overrides: &str) -> Rotation {
        serde_json::from_str(&format!(
            r#"{{"start_date": "2026-11-29", "updated": "2026-12-01", "rotation": ["ann", "bob", "cat"],
                 "unknown": 1, "overrides": [{overrides}]}}"#
        ))
        .unwrap()
    }

    fn told(shifts: &[Shift]) -> Vec<String> {
        shifts
            .iter()
            .map(|s| match &s.covering {
                Some(covering) => format!("{}..{} {} for {covering}", s.start, &s.last[8..], s.oncall),
                None => format!("{}..{} {}", s.start, &s.last[8..], s.oncall),
            })
            .collect()
    }

    #[test]
    fn a_week_each_in_turn() {
        let rotation = rotation("");
        assert_eq!(rotation.oncall("2026-11-29"), Some("ann"));
        assert_eq!(rotation.oncall("2026-12-05"), Some("ann"));
        assert_eq!(rotation.oncall("2026-12-06"), Some("bob"));
        assert_eq!(rotation.oncall("2026-12-20"), Some("ann"));
        // It does not say who was on-call before it starts.
        assert_eq!(rotation.oncall("2026-11-28"), None);
        assert_eq!(rotation.known_from().as_deref(), Some("2026-11-29"));
        assert!(rotation.shifts("2026-11-25", 1).is_empty());
        // Nor before the week it was last changed in, as who was then is not kept.
        let changed = Rotation { updated: "2026-12-16".into(), ..rotation.clone() };
        assert_eq!(changed.known_from().as_deref(), Some("2026-12-13"));
        assert_eq!((changed.oncall("2026-12-12"), changed.oncall("2026-12-13")), (None, Some("cat")));
        assert_eq!(rotation.oncall("someday"), None);
        assert_eq!(
            told(&rotation.shifts("2026-12-09", 4)),
            vec!["2026-12-06..12 bob", "2026-12-13..19 cat", "2026-12-20..26 ann", "2026-12-27..02 bob"]
        );
        assert_eq!(rotation.shifts("2026-12-09", 1)[0].until(), "2026-12-13");
        assert!(rotation.problems().is_empty());
    }

    #[test]
    fn overrides_are_parts_of_weeks() {
        let rotation = rotation(
            r#"{"start_date": "2026-12-08", "duration_days": 3, "oncall": "dan", "reason": "bob is away"},
               {"start_date": "2026-12-18", "duration_days": 4, "oncall": "ann"},
               {"start_date": "2026-12-27", "duration_days": 7, "oncall": "bob", "reason": "kept as it was"}"#,
        );
        assert_eq!(rotation.oncall("2026-12-07"), Some("bob"));
        assert_eq!(rotation.oncall("2026-12-08"), Some("dan"));
        assert_eq!(rotation.oncall("2026-12-10"), Some("dan"));
        assert_eq!(rotation.oncall("2026-12-11"), Some("bob"));
        let shifts = rotation.shifts("2026-12-06", 4);
        assert_eq!(
            told(&shifts),
            vec![
                "2026-12-06..07 bob",
                "2026-12-08..10 dan for bob",
                "2026-12-11..12 bob",
                "2026-12-13..17 cat",
                // An override is of the weeks it is in, a part each.
                "2026-12-18..19 ann for cat",
                "2026-12-20..21 ann",
                "2026-12-22..26 ann",
                "2026-12-27..02 bob",
            ]
        );
        assert_eq!(shifts[1].reason.as_deref(), Some("bob is away"));
        assert_eq!(shifts[0].reason, None);
        // Those of who is on-call anyway are overrides still, with their reason.
        assert_eq!(shifts[7].reason.as_deref(), Some("kept as it was"));
        assert!(rotation.problems().is_empty());
    }

    #[test]
    fn a_month_as_a_calendar() {
        // Whose weeks are from a Wednesday, and December 2026 is from a Tuesday to a Thursday.
        let mut rotation = rotation(r#"{"start_date": "2026-12-08", "duration_days": 3, "oncall": "dan"}"#);
        rotation.start_date = "2026-12-02".into();
        let weeks = rotation.calendar("2026-12");
        assert_eq!(weeks.len(), 5);
        let weeks: Vec<Vec<Shift>> = weeks
            .into_iter()
            .enumerate()
            .map(|(i, (week, shifts))| {
                assert_eq!(week, day_numbered(day_number("2026-11-29").unwrap() + i as i64 * 7));
                shifts
            })
            .collect();
        // It starts on the Wednesday of the first week, and the rest are all of their seven days.
        assert_eq!(told(&weeks[0]), vec!["2026-12-02..05 ann"]);
        assert!(weeks[1..].iter().all(|week| week.iter().map(Shift::days).sum::<i64>() == 7));
        assert_eq!(told(&weeks[1]), vec!["2026-12-06..07 ann", "2026-12-08..08 dan for ann", "2026-12-09..10 dan for bob", "2026-12-11..12 bob"]);
        assert_eq!(told(&weeks[4]), vec!["2026-12-27..29 ann", "2026-12-30..02 bob"]);
        assert!(weeks[1][2].has("2026-12-10") && !weeks[1][2].has("2026-12-11"));
        // A month before it starts, which starts on a Sunday, and one which there is not.
        let before = rotation.calendar("2026-11");
        assert_eq!((before.len(), before[0].0.as_str()), (5, "2026-11-01"));
        // But for the days of its last week which are in the next.
        assert!(before[..4].iter().all(|(_, shifts)| shifts.is_empty()));
        assert_eq!(told(&before[4].1), vec!["2026-12-02..05 ann"]);
        assert!(rotation.calendar("2026-13").is_empty());
        assert!(Rotation::default().calendar("2026-12").iter().all(|(_, shifts)| shifts.is_empty()));
    }

    #[test]
    fn hues_of_those_in_it() {
        let mut rotation = rotation("");
        assert_eq!(["ann", "Bob", "cat", "dan"].map(|login| rotation.hue(login, 8)), [Some(0), Some(1), Some(2), None]);
        // More of them than there are hues, the last of whom would be as the first is.
        rotation.rotation = "abcdefghi".chars().map(String::from).collect();
        assert_eq!(["a", "h", "i"].map(|login| rotation.hue(login, 8)), [Some(0), Some(7), Some(4)]);
        rotation.rotation.push("j".into());
        assert_eq!(["i", "j"].map(|login| rotation.hue(login, 8)), [Some(0), Some(1)]);
    }

    #[test]
    fn the_shifts_until_everyone_has_had_one() {
        let plain = rotation("");
        assert_eq!(plain.coming("2026-12-09"), plain.shifts("2026-12-09", 4));
        // An override which is longer than a turn each: until ann and cat have had theirs.
        let long = rotation(r#"{"start_date": "2026-12-08", "duration_days": 56, "oncall": "dan"}"#);
        let coming = long.coming("2026-12-09");
        assert_eq!(told(&coming[coming.len() - 3..]), vec!["2027-02-02..06 ann", "2027-02-07..13 bob", "2027-02-14..20 cat"]);
        // And one which is of years, which it is not until the end of.
        let years = rotation(r#"{"start_date": "2026-12-08", "duration_days": 36500, "oncall": "dan"}"#);
        assert!(years.coming("2026-12-09").last().unwrap().last.as_str() < "2029-02", "{:?}", years.coming("2026-12-09").last());
        assert!(is_login("a-b9") && !is_login(" ann ") && !is_login(""));
        // One which has not started: from when it does, until everyone has.
        let mut later = rotation("");
        later.start_date = "2026-12-27".into();
        assert_eq!(told(&later.coming("2026-12-09")), vec!["2026-12-27..02 ann", "2027-01-03..09 bob", "2027-01-10..16 cat", "2027-01-17..23 ann"]);
        assert_eq!(later.turn("2026-12-09"), None);
        assert_eq!(later.first("2026-12-09").map(|(from, shift)| (from, shift.oncall)), Some(("2026-12-27".to_string(), "ann".to_string())));
        assert_eq!(later.first("2026-12-27"), None);
    }

    #[test]
    fn who_is_on_now_and_next() {
        let told = |rotation: &Rotation, day: &str| {
            let on = rotation.turn(day).unwrap();
            let then = on.then.map(|(until, next)| format!(" until {until} then {}", next.oncall)).unwrap_or_default();
            format!("{} from {}{then}", on.now.oncall, on.now.start)
        };
        let dan = rotation(r#"{"start_date": "2026-12-08", "duration_days": 3, "oncall": "dan"}"#);
        assert_eq!(told(&dan, "2026-12-09"), "dan from 2026-12-08 until 2026-12-11 then bob");
        assert_eq!(told(&dan, "2026-12-19"), "cat from 2026-12-13 until 2026-12-20 then ann");
        assert_eq!(dan.turn("2026-11-01"), None);
        // Shifts in a row of the same person are one turn: ann has the end of cat's week, then
        // her own, the first days of which are an override too, whatever the case of her login.
        let ann = rotation(r#"{"start_date": "2026-12-18", "duration_days": 4, "oncall": "ANN"}"#);
        assert_eq!(told(&ann, "2026-12-18"), "ANN from 2026-12-18 until 2026-12-27 then bob");
        assert_eq!(told(&ann, "2026-12-23"), "ann from 2026-12-22 until 2026-12-27 then bob");
        assert_eq!(ann.shifts("2026-12-20", 1)[0].covering, None);
        // An override which is longer than a turn each, and then nobody but the one there is.
        let mut long = rotation(r#"{"start_date": "2026-12-08", "duration_days": 56, "oncall": "dan"}"#);
        assert_eq!(told(&long, "2026-12-09"), "dan from 2026-12-08 until 2027-02-02 then ann");
        // One which is far off is not looked as far as, with others who are before it.
        long.overrides[0].start_date = "9999-12-01".into();
        assert_eq!(told(&long, "2026-12-09"), "bob from 2026-12-06 until 2026-12-13 then cat");
        // But is whoever is after the one there is, if there is only one.
        long.rotation.truncate(1);
        assert_eq!(told(&long, "2026-12-09"), "ann from 2026-12-06 until 9999-12-01 then dan");
        long.overrides.clear();
        assert_eq!(told(&long, "2026-12-09"), "ann from 2026-12-06");
        // Or the one there is, after an override which is over just as far as is looked.
        long.overrides.push(Override { start_date: "2026-12-06".into(), duration_days: 21, oncall: "dan".into(), reason: None });
        assert_eq!(told(&long, "2026-12-09"), "dan from 2026-12-06 until 2026-12-27 then ann");
        // And one which is of thousands of years, the days of which are not all looked at.
        let mut ages = rotation(r#"{"start_date": "2026-12-08", "duration_days": 2900000, "oncall": "dan"}"#);
        assert!(told(&ages, "2026-12-09").starts_with("dan from 2026-12-08 until 9966-"), "{}", told(&ages, "2026-12-09"));
        assert_eq!(ages.problems(), vec!["The override of dan from 2026-12-08 is for more than 366 days."]);
        ages.rotation.truncate(1);
        assert!(told(&ages, "2026-12-09").ends_with(" then ann"), "{}", told(&ages, "2026-12-09"));
        assert!(same_login("Ann", " ann") && !same_login("ann", "anne"));
    }

    #[test]
    fn what_is_wrong_with_it() {
        let empty = Rotation::default();
        assert_eq!(empty.oncall("2026-12-07"), None);
        assert!(empty.shifts("2026-12-07", 4).is_empty());
        assert_eq!(empty.problems(), vec!["It starts from \"\", which is not a day.", "There is nobody in it."]);
        assert!(empty.ical().starts_with("BEGIN:VCALENDAR\r\n"));
        let mut wrong = rotation(
            r#"{"start_date": "2026-12-08", "duration_days": 3, "oncall": "dan"},
               {"start_date": "2026-12-10", "duration_days": 2, "oncall": "eve"},
               {"start_date": "2026-12-32", "duration_days": 2, "oncall": "fay"},
               {"start_date": "2026-12-20", "oncall": "gus"},
               {"start_date": "2026-12-26", "duration_days": 1, "oncall": " "}"#,
        );
        wrong.rotation.extend(["ann", " ", "Ann"].map(String::from));
        assert_eq!(
            wrong.problems(),
            vec![
                "ann is in it more than once.",
                "Someone in it has no login.",
                "Ann is in it more than once.",
                "The override of fay from \"2026-12-32\" for 2 days has no days.",
                "The override of gus from \"2026-12-20\" for 0 days has no days.",
                "The override from \"2026-12-26\" is of nobody.",
                "The overrides of dan from 2026-12-08 and of eve from 2026-12-10 overlap.",
            ]
        );
        // The first of those which overlap is the one there is.
        assert_eq!(wrong.oncall("2026-12-10"), Some("dan"));
        assert_eq!(wrong.oncall("2026-12-11"), Some("eve"));
    }
}
