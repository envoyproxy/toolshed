//! Changing who is in the rotation, so that who is on-call soon is who it was going to be.
//!
//! Someone who is added is last: their first week is after everyone else's next. Someone who is
//! removed leaves a week which those after them would each move up into, which is not done to
//! weeks that are soon unless it is asked for: someone takes the week instead, and until it the
//! weeks are kept as they were with overrides.
//!
//! A rotation which has not started yet still starts when it was going to, with whoever was
//! first: someone added is after everyone, and someone removed is just removed.

use super::{Override, Rotation, same_login, sunday_of};
use crusti_sdk::model::{day_number, day_numbered};

/// Weeks from now within which nobody's week is moved, unless it is asked for.
pub const SETTLED_WEEKS: i64 = 8;

impl Rotation {
    /// The first day of this week, and whose it is by the rotation alone, if anybody's.
    fn this_week(&self, today: i64) -> (i64, Option<String>) {
        match self.week(today) {
            Some((week, seat)) => (week, Some(seat.to_string())),
            None => (sunday_of(today), None),
        }
    }

    /// Starts the rotation from `week`, which is this one, so that the week of `day` is the turn
    /// of `login`, who is in it: the turns are the same, but it reads from whoever's this week
    /// is, from this week, rather than from when it first started.
    fn start_so_that(&mut self, day: i64, login: &str, week: i64) {
        let seats = self.rotation.len() as i64;
        if seats > 0 {
            let seat = self.rotation.iter().position(|l| l == login).unwrap_or_default() as i64;
            let turn = ((day - week) / 7).rem_euclid(seats);
            self.rotation.rotate_left((seat - turn).rem_euclid(seats) as usize);
        }
        self.start_date = day_numbered(week);
    }

    /// Whether it has not started yet, on a day.
    fn not_started(&self, today: i64) -> bool {
        day_number(&self.start_date).is_some_and(|start| today < start)
    }

    /// What every change does: it was changed today, and overrides which are over are dropped.
    fn changed(&mut self, today: i64) {
        self.updated = day_numbered(today);
        self.overrides.retain(|o| o.days().is_none_or(|(_, end)| end > today));
    }

    /// The days of the week from `week` which have no override, as their first and how many.
    fn free_days(&self, week: i64) -> Vec<(i64, u32)> {
        let mut runs: Vec<(i64, u32)> = Vec::new();
        for day in (week..week + 7).filter(|day| self.override_on(*day).is_none()) {
            match runs.last_mut() {
                Some((start, days)) if *start + i64::from(*days) == day => *days += 1,
                _ => runs.push((day, 1)),
            }
        }
        runs
    }

    /// The day a change is from, `on` (`YYYY-MM-DD`): today, or after it, if it is the first day of
    /// a week of the rotation, as the weeks until then are kept as they are.
    fn change_from(&self, today: i64, on: &str) -> Result<i64, String> {
        let on = day_number(on).ok_or_else(|| format!("\"{on}\" is not a day"))?;
        if on < today {
            return Err(format!("{} is before today, and what was is not changed", day_numbered(on)));
        }
        match self.week(on) {
            Some((week, _)) if on != today && week != on => Err(format!(
                "{} is not the first day of a week of the rotation, which the next is on {}",
                day_numbered(on),
                day_numbered(week + 7)
            )),
            _ => Ok(on),
        }
    }

    /// Keeps the days from `from` up to `until` as `was` had them, whoever's they were, but for
    /// those which have an override already, or which are not `only` someone's, if that is said.
    fn keep(&mut self, was: &Rotation, from: i64, until: i64, only: Option<&str>, reason: &str) {
        let mut runs: Vec<(i64, u32, String)> = Vec::new();
        for day in from..until {
            if self.override_on(day).is_some() {
                continue;
            }
            let Some(oncall) = was.override_on(day).map(|index| was.overrides[index].oncall.as_str()).or_else(|| was.week(day).map(|(_, seat)| seat))
            else {
                continue;
            };
            if only.is_some_and(|only| !same_login(only, oncall)) {
                continue;
            }
            match runs.last_mut() {
                Some((start, days, who)) if *start + i64::from(*days) == day && who == oncall => *days += 1,
                _ => runs.push((day, 1, oncall.to_string())),
            }
        }
        for (start, days, oncall) in runs {
            self.overrides.push(Override { start_date: day_numbered(start), duration_days: days, oncall, reason: Some(reason.to_string()) });
        }
    }

    /// That someone is not in the rotation, whatever the case of their login.
    fn not_in(&self, login: &str) -> Result<(), String> {
        match self.rotation.iter().find(|l| same_login(l, login)) {
            Some(there) => Err(format!("{there} is in the rotation already")),
            None => Ok(()),
        }
    }

    /// Adds someone, last: their first week is after everyone's next. If nobody is on-call this
    /// week by it, as it has nobody, or does not say when it starts, it starts with them.
    pub fn add(&mut self, login: &str, today: &str) -> Result<(), String> {
        self.add_on(login, today, today)
    }

    /// Adds someone, last, from the first day of a week, `on`, which may be after today: the days
    /// until then are kept as they are.
    pub fn add_on(&mut self, login: &str, today: &str, on: &str) -> Result<(), String> {
        let today = day_number(today).ok_or_else(|| format!("\"{today}\" is not a day"))?;
        let on = self.change_from(today, on)?;
        self.not_in(login)?;
        if self.not_started(today) {
            // After everyone, from when it starts, which is as it was going to.
            self.rotation.push(login.to_string());
            self.changed(today);
            return Ok(());
        }
        let (now, _) = self.this_week(today);
        let (week, current) = self.this_week(on);
        let was = self.clone();
        // From whoever's the week of the change is, with them last; or, if nobody's is, as it has
        // nobody or does not say when it starts, from whoever is added.
        match current {
            Some(current) => {
                self.start_so_that(week, &current, week);
                self.rotation.push(login.to_string());
                // From this week, so that the week of the change is still whoever's it was.
                let turns = self.rotation.len() as i64;
                self.rotation.rotate_right(((week - now) / 7).rem_euclid(turns) as usize);
                self.start_date = day_numbered(now);
                self.keep(&was, now, week, None, &format!("As it was before {login} was added"));
            }
            None => {
                self.rotation.push(login.to_string());
                self.start_so_that(week, login, week);
            }
        }
        self.changed(today);
        Ok(())
    }

    /// Puts someone in the place of someone else, which moves nobody's week.
    pub fn replace(&mut self, old: &str, new: &str, today: &str) -> Result<(), String> {
        self.replace_on(old, new, today, today)
    }

    /// Puts someone in the place of someone else from the first day of a week, `on`, which may be
    /// after today: until then the days are still the first's.
    pub fn replace_on(&mut self, old: &str, new: &str, today: &str, on: &str) -> Result<(), String> {
        let today = day_number(today).ok_or_else(|| format!("\"{today}\" is not a day"))?;
        let on = self.change_from(today, on)?;
        let was = self.clone();
        let seat = self.rotation.iter().position(|l| same_login(l, old)).ok_or_else(|| format!("{old} is not in the rotation"))?;
        if !same_login(old, new) {
            self.not_in(new)?;
        }
        self.rotation[seat] = new.to_string();
        self.changed(today);
        // With the days they have of overrides, from then.
        // Whatever of it is of today is theirs now, as it was.
        self.give_overrides_from(old, Some(new), if on == today { i64::MIN } else { on }, None);
        let (now, _) = self.this_week(today);
        self.keep(&was, now, on, Some(old), &format!("As it was before {old} was replaced"));
        Ok(())
    }

    /// Gives the days someone who is removed has of overrides to a substitute, or to nobody
    /// but whose they are by the rotation.
    fn give_overrides(&mut self, login: &str, substitute: Option<&str>) {
        self.give_overrides_from(login, substitute, i64::MIN, Some(format!("Instead of {login}, who was removed")));
    }

    /// The same, of the days from `on`: those of an override which are from before it stay theirs.
    fn give_overrides_from(&mut self, login: &str, substitute: Option<&str>, on: i64, reason: Option<String>) {
        let mut later: Vec<Override> = Vec::new();
        for over in self.overrides.iter_mut().filter(|o| same_login(&o.oncall, login)) {
            let Some((start, end)) = over.days() else { continue };
            if start < on && end > on {
                // Its days from then are the rest of it, which is of someone else.
                let mut rest = over.clone();
                rest.start_date = day_numbered(on);
                rest.duration_days = (end - on) as u32;
                over.duration_days = (on - start) as u32;
                later.push(rest);
            }
        }
        self.overrides.append(&mut later);
        let after = |over: &Override| over.days().is_some_and(|(start, _)| start >= on);
        match substitute {
            Some(substitute) => {
                for over in self.overrides.iter_mut().filter(|o| same_login(&o.oncall, login) && after(o)) {
                    over.oncall = substitute.to_string();
                    if let Some(reason) = &reason {
                        over.reason = Some(reason.clone());
                    }
                }
            }
            None => self.overrides.retain(|o| !(same_login(&o.oncall, login) && after(o))),
        }
    }

    /// Removes someone from a rotation which has not started: it starts when it was going to,
    /// and those after them are each a week sooner, which is asked for if theirs is soon, as
    /// nobody can have a week instead in turns that there have not been.
    fn remove_before_it_starts(&mut self, seat: usize, substitute: Option<&str>, dirty: bool, today: i64) -> Result<(), String> {
        let login = self.rotation[seat].clone();
        let first = day_number(&self.start_date).unwrap_or(today) + seat as i64 * 7;
        let weeks = (first - sunday_of(today)) / 7;
        if weeks < SETTLED_WEEKS && !dirty {
            return Err(format!(
                "{login} is on-call in {weeks} weeks, and removing them would move everyone's after that up a week. \
                 The rotation has not started, so nobody can have that week instead: say that weeks which are soon may move"
            ));
        }
        let overrides = self.overrides.iter().any(|o| same_login(&o.oncall, &login) && o.days().is_some_and(|(_, end)| end > today));
        if overrides && !dirty && substitute.is_none() {
            return Err(format!("{login} has days of an override. Either give a substitute for them, or say that they may go"));
        }
        self.rotation.remove(seat);
        self.changed(today);
        self.give_overrides(&login, substitute);
        Ok(())
    }

    /// Removes someone. If their next week is soon, `substitute` has it instead, and the weeks
    /// until it are kept as they were, or else `dirty` says that weeks which are soon may move.
    /// The days they have of overrides are the substitute's as well, or else nobody's but whose
    /// they are by the rotation.
    pub fn remove(&mut self, login: &str, substitute: Option<&str>, dirty: bool, today: &str) -> Result<(), String> {
        self.remove_on(login, substitute, dirty, today, today)
    }

    /// Removes someone from the first day of a week, `on`, which may be after today: the days
    /// until then are kept as they are, and the rest is as if it was done on it, so whose week is
    /// soon, and needs a substitute, is of the weeks from it.
    pub fn remove_on(&mut self, login: &str, substitute: Option<&str>, dirty: bool, today: &str, on: &str) -> Result<(), String> {
        let today = day_number(today).ok_or_else(|| format!("\"{today}\" is not a day"))?;
        let on = self.change_from(today, on)?;
        let seats = self.rotation.len() as i64;
        let seat = self.rotation.iter().position(|l| same_login(l, login)).ok_or_else(|| format!("{login} is not in the rotation"))? as i64;
        if seats < 2 {
            return Err(format!("{login} is the only one in the rotation"));
        }
        if self.week(on).is_none() {
            return Err(format!("The rotation starts from \"{}\", which is not a day", self.start_date));
        }
        if substitute.is_some_and(|substitute| same_login(substitute, login)) {
            return Err(format!("{login} cannot have their own week instead"));
        }
        if substitute.is_some_and(|substitute| substitute.trim().is_empty()) {
            return Err("The substitute has no login".to_string());
        }
        if self.not_started(today) != self.not_started(on) {
            return Err(format!("The rotation starts on {}, which is after today and not after {}", self.start_date, day_numbered(on)));
        }
        if self.not_started(on) {
            self.remove_before_it_starts(seat as usize, substitute, dirty, on)?;
            self.updated = day_numbered(today);
            return Ok(());
        }
        let (now, _) = self.this_week(today);
        let (week, _) = self.this_week(on);
        let was = self.clone();
        let whose = |weeks: i64| was.week(week + weeks * 7).map(|(_, seat)| seat.to_string()).unwrap_or_default();
        // How many weeks from this one their next is.
        let current = was.rotation.iter().position(|l| *l == whose(0)).unwrap_or_default() as i64;
        let weeks = (seat - current).rem_euclid(seats);
        let moves = weeks < SETTLED_WEEKS;
        let overrides = self.overrides.iter().any(|o| same_login(&o.oncall, login) && o.days().is_some_and(|(_, end)| end > on));
        if (moves || overrides) && !dirty && substitute.is_none() {
            return Err(if moves {
                format!(
                    "{login} is on-call in {weeks} weeks, and removing them would move everyone's after that up a week. \
                     Either give a substitute for that week, or say that weeks which are soon may move"
                )
            } else {
                format!("{login} has days of an override. Either give a substitute for them, or say that they may go")
            });
        }
        self.rotation.remove(seat as usize);
        self.changed(today);
        // The days they have of overrides, before any more are added around them.
        // Whatever of an override is of today is the substitute's now, as it was.
        let from = if on == today { i64::MIN } else { on };
        self.give_overrides_from(login, substitute, from, Some(format!("Instead of {login}, who was removed")));
        let before = format!("As it was before {login} was removed");
        let Some(substitute) = substitute.filter(|_| moves) else {
            // Those after them each move up a week, from theirs, and from this week it reads so that
            // the weeks until then are as they were.
            let next = if weeks == 0 { 1 } else { 0 };
            self.start_so_that(week, &whose(next), now);
            self.keep(&was, now, week, None, &before);
            return Ok(());
        };
        // As it was from the week after theirs, which leaves the weeks until then a turn out.
        self.start_so_that(week + (weeks + 1) * 7, &whose(weeks + 1), now);
        self.keep(&was, now, week, None, &before);
        for ahead in 0..=weeks {
            let (oncall, reason) = if ahead == weeks {
                (substitute.to_string(), format!("Instead of {login}, who was removed"))
            } else {
                (whose(ahead), format!("As it was before {login} was removed"))
            };
            // Even if it is their turn anyway, which another change might have it not be.
            let first = week + ahead * 7;
            for (start, days) in self.free_days(first) {
                self.overrides.push(Override {
                    start_date: day_numbered(start),
                    duration_days: days,
                    oncall: oncall.clone(),
                    reason: Some(reason.clone()),
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::rotation;

    /// Who is on-call on the first day of each of some weeks from that of a day.
    fn weeks(rotation: &Rotation, from: &str, weeks: i64) -> String {
        let first = day_number(from).unwrap();
        (0..weeks).map(|w| rotation.oncall(&day_numbered(first + w * 7)).unwrap_or("?")).collect::<Vec<_>>().join(" ")
    }

    // The rotation is ann, bob and cat, from 2026-11-29, and 2026-12-09 is in a week of bob's.
    const TODAY: &str = "2026-12-09";
    const WEEK: &str = "2026-12-06";

    #[test]
    fn someone_added_is_last() {
        let mut rotation = rotation("");
        assert_eq!(weeks(&rotation, WEEK, 7), "bob cat ann bob cat ann bob");
        rotation.add("dan", TODAY).unwrap();
        // It reads from whoever's this week is, from this week, with them last.
        assert_eq!((rotation.start_date.as_str(), rotation.rotation.clone()), (WEEK, vec!["bob".to_string(), "cat".into(), "ann".into(), "dan".into()]));
        assert_eq!(weeks(&rotation, WEEK, 7), "bob cat ann dan bob cat ann");
        assert_eq!(rotation.updated, TODAY);
        assert!(rotation.problems().is_empty());
        assert_eq!(rotation.add("dan", TODAY), Err("dan is in the rotation already".to_string()));
        assert_eq!(rotation.add("Dan", TODAY), Err("dan is in the rotation already".to_string()));
        assert!(rotation.add("eve", "today").is_err());
    }

    #[test]
    fn the_first_added_starts_it() {
        let mut rotation = Rotation::default();
        rotation.add("ann", TODAY).unwrap();
        assert_eq!((rotation.start_date.as_str(), rotation.oncall(TODAY)), (WEEK, Some("ann")));
        rotation.add("bob", TODAY).unwrap();
        assert_eq!(weeks(&rotation, WEEK, 4), "ann bob ann bob");
        // One which starts on another day of the week is kept to it.
        let mut midweek = Rotation { start_date: "2026-12-02".into(), rotation: vec!["ann".into(), "bob".into()], ..Default::default() };
        midweek.add("cat", TODAY).unwrap();
        assert_eq!(weeks(&midweek, "2026-12-09", 4), "bob ann cat bob");
        // Who was on-call before the week it was changed in is not said.
        assert_eq!(midweek.oncall("2026-12-08"), None);
        // One which does not say when it starts starts from this week, with whoever is added.
        let mut unstarted = Rotation { rotation: vec!["ann".into(), "bob".into()], ..Default::default() };
        unstarted.add("cat", TODAY).unwrap();
        assert_eq!((unstarted.start_date.as_str(), weeks(&unstarted, WEEK, 4).as_str()), (WEEK, "cat ann bob cat"));
    }

    #[test]
    fn someone_is_replaced_where_they_are() {
        let mut rotation = rotation(r#"{"start_date": "2026-11-01", "duration_days": 7, "oncall": "dan"}"#);
        rotation.replace("cat", "dan", TODAY).unwrap();
        assert_eq!(weeks(&rotation, WEEK, 4), "bob dan ann bob");
        // An override which is over is dropped.
        assert!(rotation.overrides.is_empty());
        assert_eq!(rotation.replace("cat", "eve", TODAY), Err("cat is not in the rotation".to_string()));
        assert_eq!(rotation.replace("ann", "Bob", TODAY), Err("bob is in the rotation already".to_string()));
        // With the days they have of overrides, and to the same login in another case.
        rotation.overrides.push(Override { start_date: "2026-12-22".into(), duration_days: 2, oncall: "ann".into(), reason: None });
        rotation.replace("ann", "Ann", TODAY).unwrap();
        rotation.replace("Ann", "eve", TODAY).unwrap();
        assert_eq!((rotation.oncall("2026-12-22"), rotation.oncall("2026-12-20")), (Some("eve"), Some("eve")));
    }

    #[test]
    fn someone_removed_soon_needs_a_substitute() {
        let mut rotation = rotation("");
        let said = rotation.clone().remove("ann", None, false, TODAY).unwrap_err();
        assert!(said.starts_with("ann is on-call in 2 weeks"), "{said}");
        assert_eq!(rotation.clone().remove("ann", Some("ann"), false, TODAY).unwrap_err(), "ann cannot have their own week instead");
        assert_eq!(rotation.clone().remove("eve", None, true, TODAY).unwrap_err(), "eve is not in the rotation");
        rotation.remove("ann", Some("dan"), false, TODAY).unwrap();
        // From this week, as it is from when its overrides are over.
        assert_eq!((rotation.start_date.as_str(), rotation.rotation.clone()), (WEEK, vec!["cat".to_string(), "bob".into()]));
        // As it was, with dan for ann, and then bob and cat in turn.
        assert_eq!(weeks(&rotation, WEEK, 7), "bob cat dan bob cat bob cat");
        let reasons: Vec<_> = rotation.overrides.iter().map(|o| (o.start_date.as_str(), o.oncall.as_str())).collect();
        assert_eq!(reasons, vec![("2026-12-06", "bob"), ("2026-12-13", "cat"), ("2026-12-20", "dan")]);
        assert_eq!(rotation.overrides[2].reason.as_deref(), Some("Instead of ann, who was removed"));
        assert!(rotation.problems().is_empty());
        // It is known from this week, as it is then that it was changed.
        assert_eq!(rotation.known_from().as_deref(), Some(WEEK));
        // Then bob, who is on-call, by an override which kept this week as it was: eve has it.
        rotation.remove("bob", Some("eve"), false, TODAY).unwrap();
        assert_eq!(rotation.rotation, vec!["cat"]);
        assert_eq!(weeks(&rotation, WEEK, 5), "eve cat dan cat cat");
        assert!(rotation.problems().is_empty(), "{:?}", rotation.problems());
    }

    #[test]
    fn whoever_is_on_call_is_removed_with_a_substitute_or_not() {
        let mut substituted = rotation("");
        substituted.remove("bob", Some("ann"), false, TODAY).unwrap();
        assert_eq!(weeks(&substituted, WEEK, 5), "ann cat ann cat ann");
        // Which is ann's turn anyway, of the two who are left, but is kept as an override, so
        // that it is hers whatever else changes.
        assert_eq!(substituted.overrides.len(), 1);
        assert_eq!(substituted.overrides[0].reason.as_deref(), Some("Instead of bob, who was removed"));
        let mut dirty = rotation("");
        dirty.remove("bob", None, true, TODAY).unwrap();
        assert_eq!(weeks(&dirty, WEEK, 4), "cat ann cat ann");
        assert!(dirty.overrides.is_empty());
        // Someone else, with weeks which are soon let move: those after them each move up one.
        let mut moved = rotation("");
        moved.remove("cat", None, true, TODAY).unwrap();
        assert_eq!(weeks(&moved, WEEK, 4), "bob ann bob ann");
        let mut undated = Rotation { rotation: vec!["ann".into(), "bob".into()], ..Default::default() };
        assert_eq!(undated.remove("ann", None, true, TODAY).unwrap_err(), "The rotation starts from \"\", which is not a day");
        let mut only = Rotation { rotation: vec!["ann".into()], start_date: WEEK.into(), ..Default::default() };
        assert_eq!(only.remove("ann", None, true, TODAY).unwrap_err(), "ann is the only one in the rotation");
    }

    #[test]
    fn a_substitute_whose_turn_it_is_anyway_is_in_the_calendar() {
        // Cat has ann's week, which is hers by the turns of the two who are left.
        let mut rotation = rotation("");
        rotation.remove("ann", Some("cat"), false, TODAY).unwrap();
        assert_eq!(weeks(&rotation, WEEK, 5), "bob cat cat bob cat");
        assert!(rotation.start_date.as_str() <= WEEK, "{}", rotation.start_date);
        // Which is in the calendar, as an event of its own.
        assert!(rotation.ical().contains("DTSTART;VALUE=DATE:20261220\r\n"), "{}", rotation.ical());
        // And is still hers when someone else is added, whose turn it would otherwise be.
        rotation.add("dan", TODAY).unwrap();
        assert_eq!(weeks(&rotation, WEEK, 3), "bob cat cat");
        // Whatever the case of a login it is asked by.
        rotation.replace("BOB", "eve", TODAY).unwrap();
        rotation.remove("CAT", None, true, TODAY).unwrap();
        assert!(!rotation.rotation.iter().any(|l| l == "bob" || l == "cat"), "{:?}", rotation.rotation);
    }

    #[test]
    fn the_days_someone_removed_has_of_overrides_go_too() {
        let logins: Vec<String> = "abcdefghij".chars().map(String::from).collect();
        let over = Override { start_date: "2026-12-15".into(), duration_days: 2, oncall: "I".into(), reason: None };
        let rotation = Rotation { start_date: WEEK.into(), rotation: logins, overrides: vec![over], ..Default::default() };
        // Their week is not soon, but the days are.
        let said = rotation.clone().remove("i", None, false, TODAY).unwrap_err();
        assert!(said.starts_with("i has days of an override"), "{said}");
        let mut given = rotation.clone();
        given.remove("i", Some("k"), false, TODAY).unwrap();
        assert_eq!((given.oncall("2026-12-15"), given.overrides.len()), (Some("k"), 1));
        assert_eq!(weeks(&given, WEEK, 10), "a b c d e f g h j a");
        let mut gone = rotation.clone();
        gone.remove("i", None, true, TODAY).unwrap();
        assert_eq!((gone.oncall("2026-12-15"), gone.overrides.len()), (Some("b"), 0));
        assert_eq!(rotation.clone().remove("a", Some(" "), false, TODAY).unwrap_err(), "The substitute has no login");
    }

    #[test]
    fn a_rotation_which_has_not_started_starts_as_it_was_going_to() {
        // From 2026-12-27, which is weeks off: nobody is on-call until then, whatever changes.
        let later = || Rotation { start_date: "2026-12-27".into(), rotation: vec!["ann".into(), "bob".into()], ..Default::default() };
        let told = |rotation: &Rotation| weeks(rotation, WEEK, 7);
        assert_eq!(told(&later()), "? ? ? ann bob ann bob");
        let mut added = later();
        added.add("cat", TODAY).unwrap();
        assert_eq!((told(&added).as_str(), added.start_date.as_str()), ("? ? ? ann bob cat ann", "2026-12-27"));
        added.replace("ann", "dan", TODAY).unwrap();
        assert_eq!(told(&added), "? ? ? dan bob cat dan");
        // Someone whose week would be soon is not removed unless it is said that weeks may move.
        let said = added.clone().remove("bob", Some("eve"), false, TODAY).unwrap_err();
        assert!(said.starts_with("bob is on-call in 4 weeks") && said.contains("has not started"), "{said}");
        added.remove("bob", None, true, TODAY).unwrap();
        assert_eq!((told(&added).as_str(), added.start_date.as_str()), ("? ? ? dan cat dan cat", "2026-12-27"));
        assert!(added.problems().is_empty(), "{:?}", added.problems());
        // And someone whose week is not soon just is.
        let mut many = later();
        many.rotation = "abcdefghij".chars().map(String::from).collect();
        many.remove("j", None, false, TODAY).unwrap();
        assert_eq!((many.rotation.len(), many.start_date.as_str()), (9, "2026-12-27"));
    }

    #[test]
    fn someone_whose_week_is_not_soon_is_just_removed() {
        let logins: Vec<String> = "abcdefghij".chars().map(String::from).collect();
        let mut rotation = Rotation { start_date: WEEK.into(), rotation: logins, ..Default::default() };
        assert_eq!(weeks(&rotation, WEEK, 11), "a b c d e f g h i j a");
        assert!(rotation.clone().remove("h", None, false, TODAY).is_err());
        rotation.remove("i", None, false, TODAY).unwrap();
        assert_eq!(weeks(&rotation, WEEK, 11), "a b c d e f g h j a b");
        assert!(rotation.overrides.is_empty());
    }

    #[test]
    fn overrides_there_are_already_are_kept() {
        // Dan has three days of cat's week, and eve the week ann is to be removed from.
        let mut rotation = rotation(
            r#"{"start_date": "2026-12-15", "duration_days": 3, "oncall": "dan", "reason": "cat is away"},
               {"start_date": "2026-12-20", "duration_days": 7, "oncall": "eve"}"#,
        );
        let before: Vec<_> = (0..21).map(|d| rotation.oncall(&day_numbered(day_number(WEEK).unwrap() + d)).map(String::from)).collect();
        rotation.remove("ann", Some("fay"), false, TODAY).unwrap();
        let after: Vec<_> = (0..21).map(|d| rotation.oncall(&day_numbered(day_number(WEEK).unwrap() + d)).map(String::from)).collect();
        assert_eq!(before, after);
        assert!(rotation.problems().is_empty(), "{:?}", rotation.problems());
        let kept: Vec<_> = rotation.overrides.iter().map(|o| (o.start_date.as_str(), o.duration_days, o.oncall.as_str())).collect();
        assert_eq!(
            kept,
            vec![
                ("2026-12-15", 3, "dan"),
                ("2026-12-20", 7, "eve"),
                ("2026-12-06", 7, "bob"),
                ("2026-12-13", 2, "cat"),
                ("2026-12-18", 2, "cat"),
            ]
        );
        assert_eq!(weeks(&rotation, "2026-12-27", 4), "bob cat bob cat");
    }

    #[test]
    fn a_removal_ahead_leaves_the_days_until_it_as_they_are() {
        let logins: Vec<String> = "abcdefghij".chars().map(String::from).collect();
        let mut rotation = Rotation { start_date: WEEK.into(), rotation: logins, ..Default::default() };
        assert_eq!(weeks(&rotation, WEEK, 13), "a b c d e f g h i j a b c");
        // b's next week from 2026-12-20 is in 9 weeks, which is not soon: nobody else is needed.
        rotation.remove_on("b", None, false, TODAY, "2026-12-20").unwrap();
        assert_eq!(weeks(&rotation, WEEK, 13), "a b c d e f g h i j a c d");
        assert_eq!(rotation.updated, TODAY);
        assert_eq!(rotation.known_from().as_deref(), Some(WEEK));
        assert!(rotation.problems().is_empty(), "{:?}", rotation.problems());
    }

    #[test]
    fn a_removal_ahead_of_someone_whose_week_it_is_then_needs_a_substitute() {
        let mut ahead = rotation("");
        let said = ahead.clone().remove_on("bob", None, false, TODAY, "2026-12-27").unwrap_err();
        assert!(said.starts_with("bob is on-call in 0 weeks"), "{said}");
        ahead.remove_on("bob", Some("dan"), false, TODAY, "2026-12-27").unwrap();
        assert_eq!(weeks(&ahead, WEEK, 7), "bob cat ann dan cat ann cat");
        assert!(ahead.problems().is_empty(), "{:?}", ahead.problems());
    }

    #[test]
    fn a_change_ahead_is_from_a_week_and_not_the_past() {
        let ahead = rotation("");
        let said = |on: &str| ahead.clone().remove_on("cat", Some("dan"), false, TODAY, on).unwrap_err();
        assert_eq!(said("2026-12-28"), "2026-12-28 is not the first day of a week of the rotation, which the next is on 2027-01-03");
        assert_eq!(said("2026-12-06"), "2026-12-06 is before today, and what was is not changed");
        assert_eq!(said("soon"), "\"soon\" is not a day");
        // Today is not the first day of its week, and is as it was.
        ahead.clone().remove_on("cat", Some("dan"), false, TODAY, TODAY).unwrap();
    }

    #[test]
    fn someone_added_ahead_is_last_from_then() {
        let mut ahead = rotation("");
        ahead.add_on("dan", TODAY, "2026-12-27").unwrap();
        // As it was until 2026-12-27, which is bob's, and then bob, cat, ann and dan in turn.
        assert_eq!(weeks(&ahead, WEEK, 8), "bob cat ann bob cat ann dan bob");
        assert!(ahead.problems().is_empty(), "{:?}", ahead.problems());
        // As it is when it is done on the day.
        let mut then = rotation("");
        then.add("dan", "2026-12-27").unwrap();
        assert_eq!(weeks(&then, "2026-12-27", 5), weeks(&ahead, "2026-12-27", 5));
    }

    #[test]
    fn someone_replaced_ahead_has_their_days_until_then() {
        let mut ahead = rotation("");
        ahead.replace_on("cat", "dan", TODAY, "2026-12-27").unwrap();
        assert_eq!(weeks(&ahead, WEEK, 6), "bob cat ann bob dan ann");
        assert!(ahead.problems().is_empty(), "{:?}", ahead.problems());
    }

    #[test]
    fn the_overrides_of_someone_removed_ahead_are_theirs_until_then() {
        // Bob has 2026-12-24 to 2026-12-30, from before the change to after it.
        let mut ahead = rotation(r#"{"start_date": "2026-12-24", "duration_days": 7, "oncall": "cat"}"#);
        ahead.overrides[0].oncall = "bob".into();
        ahead.remove_on("bob", Some("dan"), false, TODAY, "2026-12-27").unwrap();
        let on: Vec<_> = ["2026-12-24", "2026-12-26", "2026-12-27", "2026-12-30", "2026-12-31"].iter().map(|day| ahead.oncall(day)).collect();
        assert_eq!(on, vec![Some("bob"), Some("bob"), Some("dan"), Some("dan"), Some("dan")]);
        assert!(ahead.problems().is_empty(), "{:?}", ahead.problems());
    }
}
