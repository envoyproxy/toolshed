//! Months, days and weeks, as the reports name them: `YYYY-MM` and `YYYY-MM-DD`, in UTC.

/// Whether a text is a month (`YYYY-MM`) that there is.
pub fn is_month(text: &str) -> bool {
    text.len() == 7
        && text.char_indices().all(|(i, c)| if i == 4 { c == '-' } else { c.is_ascii_digit() })
        && text[5..7].parse::<u32>().is_ok_and(|m| (1..=12).contains(&m))
}

/// Whether a text is a day (`YYYY-MM-DD`) that there is.
pub fn is_day(text: &str) -> bool {
    text.len() == 10
        && text.as_bytes()[7] == b'-'
        && is_month(&text[..7])
        && days_of(&text[..7]).iter().any(|day| day == text)
}

/// The day of a time (`YYYY-MM-DDTHH:MM:SSZ`), if it has one.
pub fn day_of(time: &str) -> Option<&str> {
    time.get(..10).filter(|day| is_day(day))
}

/// A time as it is shown, to the minute: `2026-11-05 10:42`.
pub fn when(time: &str) -> String {
    time.replace('T', " ").chars().take(16).collect()
}

/// The months of a year that there may be reports of, by `today` (`YYYY-MM-DD`).
pub fn months_of(year: i32, today: &str) -> Vec<String> {
    let (this_year, this_month) = (
        today.get(..4).and_then(|y| y.parse::<i32>().ok()).unwrap_or(year),
        today.get(5..7).and_then(|m| m.parse::<u32>().ok()).unwrap_or(12),
    );
    let last = match year.cmp(&this_year) {
        std::cmp::Ordering::Less => 12,
        std::cmp::Ordering::Equal => this_month,
        std::cmp::Ordering::Greater => 0,
    };
    (1..=last).map(|month| format!("{year}-{month:02}")).collect()
}

/// The month before or after `month` (`YYYY-MM`).
pub fn month_step(month: &str, step: i32) -> String {
    let year: i32 = month.get(..4).and_then(|y| y.parse().ok()).unwrap_or(1970);
    let number: i32 = month.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(1);
    let index = year * 12 + (number - 1) + step;
    format!("{}-{:02}", index.div_euclid(12), index.rem_euclid(12) + 1)
}

/// The day before (`-1`) or after (`1`) a day (`YYYY-MM-DD`), across months and years.
pub fn day_step(day: &str, step: i32) -> String {
    let month = day.get(..7).unwrap_or(day);
    let days = days_of(month);
    // A day which is not in its month is taken as the first of it.
    let index = days.iter().position(|d| d == day).map_or(0, |i| i as i32) + step.signum();
    if index < 0 {
        days_of(&month_step(month, -1)).pop().unwrap_or_default()
    } else if index as usize >= days.len() {
        days_of(&month_step(month, 1)).swap_remove(0)
    } else {
        days[index as usize].clone()
    }
}

/// The days of a month (`YYYY-MM`), as `YYYY-MM-DD`.
pub fn days_of(month: &str) -> Vec<String> {
    let year: i32 = month.get(..4).and_then(|y| y.parse().ok()).unwrap_or(1970);
    let number: u32 = month.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(1);
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match number {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    (1..=days).map(|day| format!("{month}-{day:02}")).collect()
}

/// The short name of a month (`YYYY-MM`): `Mar`.
pub fn month_name(month: &str) -> &'static str {
    const NAMES: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    month_number(month).map_or("?", |m| NAMES[m - 1])
}

/// A month (`YYYY-MM`), or a day of it, as people write them: `March 2026`, `5 March 2026`.
pub fn period_name(month: &str, day: Option<&str>) -> String {
    const NAMES: [&str; 12] = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
        "November", "December",
    ];
    let name = month_number(month).map_or("?", |m| NAMES[m - 1]);
    let year = month.get(..4).unwrap_or_default();
    match day.and_then(|d| d.get(8..10)).and_then(|d| d.parse::<u32>().ok()) {
        Some(day) => format!("{day} {name} {year}"),
        None => format!("{name} {year}"),
    }
}

fn month_number(month: &str) -> Option<usize> {
    month.get(5..7).and_then(|m| m.parse::<usize>().ok()).filter(|m| (1..=12).contains(m))
}

/// A month, and the one after it if that has begun by `today`, as a commit's runs may be then.
pub fn month_and_next(month: &str, today: &str) -> Vec<String> {
    let next = month_step(month, 1);
    if today.get(..7).is_some_and(|now| next.as_str() <= now) { vec![month.to_string(), next] } else { vec![month.to_string()] }
}

/// Some months, in order, and the one after the last if that has begun by `today`, as the runs
/// of their commits may be then.
pub fn months_and_next(months: &[String], today: &str) -> Vec<String> {
    let Some((last, before)) = months.split_last() else { return Vec::new() };
    before.iter().cloned().chain(month_and_next(last, today)).collect()
}

/// Labels of months, at the first of these days (`YYYY-MM-DD`) that is in each.
pub fn month_labels<'a>(days: impl IntoIterator<Item = &'a str>) -> Vec<(usize, String)> {
    let mut last = "";
    let mut labels = Vec::new();
    for (i, day) in days.into_iter().enumerate() {
        let month = day.get(..7).unwrap_or_default();
        if month != last {
            labels.push((i, month_name(month).to_string()));
            last = month;
        }
    }
    labels
}

/// The days of a year up to `today`, seven at a time from the first. The last few days of a
/// year that has ended are in its last week, which is then longer, rather than a week of their
/// own.
pub fn week_days(year: i32, today: &str) -> Vec<Vec<String>> {
    let today = today.get(..10).unwrap_or(today);
    let days: Vec<String> = months_of(year, today)
        .iter()
        .flat_map(|month| days_of(month))
        .filter(|day| day.as_str() <= today)
        .collect();
    let ended = days.last().is_some_and(|day| day.ends_with("-12-31"));
    let mut weeks: Vec<Vec<String>> = days.chunks(7).map(<[String]>::to_vec).collect();
    if ended && weeks.len() > 1 && weeks.last().is_some_and(|week| week.len() < 7) {
        let rest = weeks.pop().unwrap_or_default();
        if let Some(last) = weeks.last_mut() {
            last.extend(rest);
        }
    }
    weeks
}

/// The days that the weeks of a year up to `today` start on.
pub fn week_starts(year: i32, today: &str) -> Vec<String> {
    week_days(year, today).into_iter().filter_map(|week| week.into_iter().next()).collect()
}

/// Which of the weeks a time is in, if it is in any.
pub fn week_of(starts: &[String], time: &str) -> Option<usize> {
    let day = time.get(..10)?;
    let first = starts.first()?;
    if day < first.as_str() || !day.starts_with(first.get(..5)?) {
        return None;
    }
    starts.iter().rposition(|start| start.as_str() <= day)
}

/// The number of a day (`YYYY-MM-DD`), counted from 1970-01-01, if it is one.
pub fn day_number(day: &str) -> Option<i64> {
    if !day.is_ascii() || !is_day(day) {
        return None;
    }
    let (year, month, date): (i64, i64, i64) = (day[..4].parse().ok()?, day[5..7].parse().ok()?, day[8..].parse().ok()?);
    // Years are counted from March, so that the day a leap year adds is the last of them.
    let year = if month <= 2 { year - 1 } else { year };
    let (era, of_era) = (year.div_euclid(400), year.rem_euclid(400));
    let of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + date - 1;
    Some(era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468)
}

/// The day (`YYYY-MM-DD`) of a number, counted from 1970-01-01.
pub fn day_numbered(number: i64) -> String {
    let days = number + 719_468;
    let (era, of_era) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let from_march = (5 * of_year + 2) / 153;
    let date = of_year - (153 * from_march + 2) / 5 + 1;
    let month = if from_march < 10 { from_march + 3 } else { from_march - 9 };
    format!("{:04}-{month:02}-{date:02}", year + era * 400 + i64::from(month <= 2))
}

/// The day some days after a day (`YYYY-MM-DD`), or before it, or the day itself if it is not one.
pub fn day_step_by(day: &str, days: i64) -> String {
    day_number(day).map_or_else(|| day.to_string(), |number| day_numbered(number + days))
}

/// A day (`YYYY-MM-DD`) as it is shown in a list of them: `Sun 13 Dec`.
pub fn short_day(day: &str) -> String {
    const NAMES: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    match day_number(day) {
        // 1970-01-01 was a Thursday.
        Some(number) => {
            format!("{} {} {}", NAMES[(number + 4).rem_euclid(7) as usize], day[8..].trim_start_matches('0'), month_name(day))
        }
        None => day.to_string(),
    }
}

/// The second of a time (`YYYY-MM-DDTHH:MM:SSZ`), counted from 1970-01-01, if it is one, as
/// GitHub gives them, to the second and in UTC.
pub fn seconds_of(time: &str) -> Option<i64> {
    let bytes = time.as_bytes();
    if bytes.len() != 20 || bytes[10] != b'T' || bytes[13] != b':' || bytes[16] != b':' || bytes[19] != b'Z' {
        return None;
    }
    let day = day_number(&time[..10])?;
    let part = |at: usize, below: i64| {
        let text = &time[at..at + 2];
        text.bytes().all(|b| b.is_ascii_digit()).then(|| text.parse::<i64>().ok()).flatten().filter(|n| *n < below)
    };
    Some(day * 86_400 + part(11, 24)? * 3_600 + part(14, 60)? * 60 + part(17, 60)?)
}

/// The time (`YYYY-MM-DDTHH:MM:SSZ`) of a second, counted from 1970-01-01.
pub fn time_of(seconds: i64) -> String {
    let of_day = seconds.rem_euclid(86_400);
    format!("{}T{:02}:{:02}:{:02}Z", day_numbered(seconds.div_euclid(86_400)), of_day / 3_600, of_day / 60 % 60, of_day % 60)
}

/// How long something has been, in days and hours, or hours and minutes if it is less than a
/// day: `3d 4h`, `5h 12m`.
pub fn age(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3_600 % 24, seconds / 60 % 60);
    if days > 0 { format!("{days}d {hours}h") } else { format!("{hours}h {minutes}m") }
}

/// How long it has been from one time (`YYYY-MM-DDTHH:MM:SSZ`) until another, as `age` says it,
/// or nothing if either is not a time.
pub fn age_since(since: &str, now: &str) -> String {
    seconds_of(now).zip(seconds_of(since)).map(|(now, since)| age(now - since)).unwrap_or_default()
}

/// Whether a day (`YYYY-MM-DD`) is a Monday.
pub fn is_monday(day: &str) -> bool {
    // 1970-01-01 was a Thursday.
    day_number(day).is_some_and(|number| (number + 4).rem_euclid(7) == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_counted_in_seconds() {
        assert_eq!(seconds_of("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(seconds_of("2026-12-07T20:26:05Z"), Some(20_794 * 86_400 + 20 * 3_600 + 26 * 60 + 5));
        for time in ["1969-12-31T23:59:59Z", "2026-12-07T20:26:05Z", "2028-02-29T00:00:00Z"] {
            assert_eq!(time_of(seconds_of(time).unwrap()), time);
        }
        for not in ["2026-12-07T24:00:00Z", "2026-12-07T20:60:00Z", "2026-12-07 20:26:05Z", "2026-12-07T20:26:05", "2026-12-07T20:26:05.1Z", "2026-02-30T00:00:00Z", "2026-12-07T+1:00:00Z", ""] {
            assert_eq!(seconds_of(not), None, "{not}");
        }
        assert_eq!(age(3 * 86_400 + 4 * 3_600 + 59), "3d 4h");
        assert_eq!(age(5 * 3_600 + 12 * 60), "5h 12m");
        assert_eq!(age(-5), "0h 0m");
        assert_eq!(age_since("2026-12-07T10:00:00Z", "2026-12-08T12:30:00Z"), "1d 2h");
        assert_eq!(age_since("soon", "2026-12-08T12:30:00Z"), "");
        assert!(is_monday("2026-12-07"));
        assert!(!is_monday("2026-12-08"));
        assert!(!is_monday("soon"));
    }

    #[test]
    fn days_are_numbered() {
        assert_eq!(day_number("1970-01-01"), Some(0));
        assert_eq!(day_number("2026-12-07"), Some(20_794));
        assert_eq!(day_number("2026-02-29"), None);
        assert_eq!(day_number("2026-12-7"), None);
        assert_eq!(day_number("é26-12-07"), None);
        for day in ["1969-12-31", "2000-02-29", "2026-03-01", "2026-12-31", "2027-01-01", "2028-02-29", "2100-03-01"] {
            assert_eq!(day_numbered(day_number(day).unwrap()), day);
        }
        assert_eq!(day_number("2028-03-01").unwrap() - day_number("2028-02-28").unwrap(), 2);
        assert_eq!(day_step_by("2026-12-30", 3), "2027-01-02");
        assert_eq!(day_step_by("2026-03-01", -1), "2026-02-28");
        assert_eq!(day_step_by("soon", 1), "soon");
        assert_eq!(short_day("2026-12-13"), "Sun 13 Dec");
        assert_eq!(short_day("2026-12-07"), "Mon 7 Dec");
        assert_eq!(short_day("soon"), "soon");
    }

    #[test]
    fn months_and_days() {
        assert_eq!(months_of(2026, "2026-03-04"), vec!["2026-01", "2026-02", "2026-03"]);
        assert_eq!(months_of(2025, "2026-03-04").len(), 12);
        assert!(months_of(2027, "2026-03-04").is_empty());
        assert_eq!(month_step("2026-01", -1), "2025-12");
        assert_eq!(month_step("2026-12", 1), "2027-01");
        assert_eq!(month_step("2026-06", 1), "2026-07");
        assert_eq!(days_of("2026-02").len(), 28);
        assert_eq!(days_of("2028-02").len(), 29);
        assert_eq!(days_of("2026-11").last().unwrap(), "2026-11-30");
    }

    #[test]
    fn days_step_across_months_and_years() {
        assert_eq!(day_step("2026-11-05", 1), "2026-11-06");
        assert_eq!(day_step("2026-11-30", 1), "2026-12-01");
        assert_eq!(day_step("2026-03-01", -1), "2026-02-28");
        assert_eq!(day_step("2027-01-01", -1), "2026-12-31");
        assert_eq!(day_step("2026-12-31", 1), "2027-01-01");
    }

    #[test]
    fn only_months_and_days_there_are() {
        assert!(is_month("2026-01") && is_month("2026-12"));
        assert!(!is_month("2026-00") && !is_month("2026-13") && !is_month("2026-1") && !is_month("2026/01"));
        assert!(is_day("2028-02-29") && is_day("2026-11-30"));
        assert!(!is_day("2026-02-29") && !is_day("2026-11-31") && !is_day("2026-13-01") && !is_day("2026-11-00"));
        assert_eq!(day_of("2026-11-05T10:00:00Z"), Some("2026-11-05"));
        assert_eq!(day_of(""), None);
        assert_eq!(day_of("2026-1"), None);
        assert_eq!(when("2026-11-05T10:42:07Z"), "2026-11-05 10:42");
    }

    #[test]
    fn months_are_named() {
        assert_eq!(month_name("2026-03"), "Mar");
        assert_eq!(month_name("2026-00"), "?");
        assert_eq!(month_name("2026-13"), "?");
        assert_eq!(month_name(""), "?");
        assert_eq!(period_name("2026-03", None), "March 2026");
        assert_eq!(period_name("2026-03", Some("2026-03-05")), "5 March 2026");
        assert_eq!(period_name("2026-00", None), "? 2026");
    }

    #[test]
    fn months_to_label_and_look_in() {
        assert_eq!(month_and_next("2026-11", "2026-12-01"), vec!["2026-11", "2026-12"]);
        assert_eq!(month_and_next("2026-11", "2026-11-30"), vec!["2026-11"]);
        assert_eq!(month_and_next("2026-12", "2027-01-01"), vec!["2026-12", "2027-01"]);
        let months = ["2026-01".to_string(), "2026-02".into(), "2026-03".into()];
        assert_eq!(months_and_next(&months, "2026-03-05"), months);
        assert_eq!(months_and_next(&months, "2026-04-01"), ["2026-01", "2026-02", "2026-03", "2026-04"]);
        assert!(months_and_next(&[], "2026-04-01").is_empty());
        let starts = week_starts(2026, "2026-02-20");
        assert_eq!(month_labels(starts.iter().map(String::as_str)), vec![(0, "Jan".to_string()), (5, "Feb".to_string())]);
    }

    #[test]
    fn times_are_in_weeks() {
        let starts = week_starts(2026, "2026-01-20T10:00:00Z");
        assert_eq!(starts, vec!["2026-01-01", "2026-01-08", "2026-01-15"]);
        assert_eq!(week_of(&starts, "2026-01-07T23:59:00Z"), Some(0));
        assert_eq!(week_of(&starts, "2026-01-08T00:00:00Z"), Some(1));
        assert_eq!(week_of(&starts, "2026-01-20T00:00:00Z"), Some(2));
        assert_eq!(week_of(&starts, "2025-12-31T00:00:00Z"), None);
        assert_eq!(week_of(&starts, "2027-01-02T00:00:00Z"), None);
        assert_eq!(week_of(&[], "2026-01-02T00:00:00Z"), None);
    }

    #[test]
    fn the_last_days_of_a_year_are_in_its_last_week() {
        let weeks = week_days(2026, "2027-01-05");
        assert_eq!(weeks.len(), 52);
        assert_eq!(weeks[51].len(), 8);
        assert_eq!(weeks[51].last().unwrap(), "2026-12-31");
        let leap = week_days(2028, "2029-01-05");
        assert_eq!(leap.len(), 52);
        assert_eq!(leap[51].len(), 9);
        // A week which has not ended yet is not.
        let now = week_days(2026, "2026-12-29");
        assert_eq!(now.len(), 52);
        assert_eq!(now[51].len(), 6);
        assert_eq!(week_days(2026, "2026-12-31").len(), 52);
        assert_eq!(week_days(2026, "2026-12-30")[51].len(), 7);
    }
}
