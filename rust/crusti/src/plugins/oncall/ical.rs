//! The rotation as a calendar (RFC 5545), to be subscribed to.

use super::{Override, Rotation};
use crate::model::{day_number, day_numbered};
use std::collections::BTreeSet;

/// A day as a calendar has them: `20261213`.
fn date(day: i64) -> String {
    day_numbered(day).replace('-', "")
}

/// Text as a calendar has it, which escapes what would end it, or be another line of it.
fn text(text: &str) -> String {
    text.chars()
        .filter(|c| *c != '\r')
        .map(|c| match c {
            '\\' => "\\\\".to_string(),
            ';' => "\\;".to_string(),
            ',' => "\\,".to_string(),
            '\n' => "\\n".to_string(),
            c => c.to_string(),
        })
        .collect()
}

/// An event of whole days from `start`, which `rest` says how many of, and whether it recurs.
fn event(uid: String, stamp: &str, start: i64, rest: &[String], who: &str) -> Vec<String> {
    let mut lines = vec![
        "BEGIN:VEVENT".to_string(),
        format!("UID:{}", text(&uid)),
        format!("DTSTAMP:{stamp}"),
        format!("DTSTART;VALUE=DATE:{}", date(start)),
    ];
    lines.extend_from_slice(rest);
    lines.extend([format!("SUMMARY:Envoy on-call ({})", text(who)), "END:VEVENT".to_string()]);
    lines
}

impl Rotation {
    /// The first days of the weeks which have an override in them.
    fn overridden_weeks(&self) -> BTreeSet<i64> {
        self.overrides
            .iter()
            .filter_map(Override::days)
            .filter(|(start, end)| end > start)
            .filter_map(|(start, end)| Some((self.week(start)?.0, end)))
            .flat_map(|(week, end)| (week..end).step_by(7))
            .collect()
    }

    /// The rotation as a calendar (RFC 5545), to be subscribed to: an event for each of those in
    /// it, which recurs, and events for the shifts of the weeks which have overrides, which are
    /// left out of those.
    pub fn ical(&self) -> String {
        let stamp = format!("{}T000000Z", day_number(&self.updated).map_or_else(|| "19700101".to_string(), date));
        let mut lines: Vec<String> =
            ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Envoy//On-call rotation//EN", "X-WR-CALNAME:Envoy on-call"]
                .map(String::from)
                .into();
        let overridden = self.overridden_weeks();
        let start = day_number(&self.start_date).filter(|_| !self.rotation.is_empty());
        let cycle = self.rotation.len() as i64 * 7;
        for (seat, login) in self.rotation.iter().enumerate() {
            let Some(mut first) = start.map(|start| start + seat as i64 * 7) else { break };
            // From their first week that it is known from.
            let since = self.since().unwrap_or(first);
            first += ((since - first).max(0) + cycle - 1) / cycle * cycle;
            let mut rest = vec!["DURATION:P1W".to_string(), format!("RRULE:FREQ=WEEKLY;INTERVAL={}", self.rotation.len())];
            let left_out: Vec<String> =
                overridden.iter().filter(|week| **week >= first && (**week - first) % cycle == 0).map(|week| date(*week)).collect();
            if !left_out.is_empty() {
                rest.push(format!("EXDATE;VALUE=DATE:{}", left_out.join(",")));
            }
            lines.extend(event(format!("envoy-oncall-{login}"), &stamp, first, &rest, login));
        }
        for shift in overridden.iter().flat_map(|week| self.shifts_between(*week, *week + 7)) {
            let (Some(first), Some(last)) = (day_number(&shift.start), day_number(&shift.last)) else { continue };
            let uid = format!("envoy-oncall-{}-{}", shift.oncall, date(first));
            lines.extend(event(uid, &stamp, first, &[format!("DURATION:P{}D", last - first + 1)], &shift.oncall));
        }
        lines.push("END:VCALENDAR".to_string());
        lines.iter().map(|line| format!("{line}\r\n")).collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::plugins::oncall::tests::rotation;

    #[test]
    fn logins_which_could_not_be_are_escaped() {
        let mut odd = rotation("");
        odd.rotation[0] = "a,b;c\\d\r\nEND:VCALENDAR".into();
        let calendar = odd.ical();
        assert!(calendar.contains("UID:envoy-oncall-a\\,b\\;c\\\\d\\nEND:VCALENDAR\r\n"), "{calendar}");
        assert!(calendar.contains("SUMMARY:Envoy on-call (a\\,b\\;c\\\\d\\nEND:VCALENDAR)\r\n"), "{calendar}");
        assert_eq!(calendar.matches("\r\nEND:VCALENDAR\r\n").count(), 1);
        assert_eq!(odd.problems(), vec![r#""a,b;c\\d\r\nEND:VCALENDAR" could not be a login on GitHub."#]);
    }

    #[test]
    fn as_a_calendar() {
        let plain = rotation("").ical();
        assert_eq!(
            plain,
            [
                "BEGIN:VCALENDAR",
                "VERSION:2.0",
                "PRODID:-//Envoy//On-call rotation//EN",
                "X-WR-CALNAME:Envoy on-call",
                "BEGIN:VEVENT",
                "UID:envoy-oncall-ann",
                "DTSTAMP:20261201T000000Z",
                "DTSTART;VALUE=DATE:20261129",
                "DURATION:P1W",
                "RRULE:FREQ=WEEKLY;INTERVAL=3",
                "SUMMARY:Envoy on-call (ann)",
                "END:VEVENT",
                "BEGIN:VEVENT",
                "UID:envoy-oncall-bob",
                "DTSTAMP:20261201T000000Z",
                "DTSTART;VALUE=DATE:20261206",
                "DURATION:P1W",
                "RRULE:FREQ=WEEKLY;INTERVAL=3",
                "SUMMARY:Envoy on-call (bob)",
                "END:VEVENT",
                "BEGIN:VEVENT",
                "UID:envoy-oncall-cat",
                "DTSTAMP:20261201T000000Z",
                "DTSTART;VALUE=DATE:20261213",
                "DURATION:P1W",
                "RRULE:FREQ=WEEKLY;INTERVAL=3",
                "SUMMARY:Envoy on-call (cat)",
                "END:VEVENT",
                "END:VCALENDAR",
                "",
            ]
            .join("\r\n")
        );
        // A week which has an override is left out of whose it is, and is events of its own.
        // 2027-01-17 is a week of bob's as well, six after his first.
        let overridden = rotation(
            r#"{"start_date": "2026-12-08", "duration_days": 3, "oncall": "dan"},
               {"start_date": "2027-01-17", "duration_days": 7, "oncall": "cat"}"#,
        )
        .ical();
        let events: Vec<&str> = overridden.split("BEGIN:VEVENT\r\n").skip(1).collect();
        assert_eq!(events.len(), 7);
        assert!(!events[0].contains("EXDATE"));
        assert!(events[1].contains("DTSTART;VALUE=DATE:20261206\r\nDURATION:P1W\r\nRRULE:FREQ=WEEKLY;INTERVAL=3\r\nEXDATE;VALUE=DATE:20261206,20270117\r\n"));
        assert!(events[0].contains("RRULE") && !events[2].contains("EXDATE"));
        let single: Vec<String> = events[3..]
            .iter()
            .map(|event| event.lines().filter(|l| !l.starts_with("DTSTAMP") && !l.starts_with("END")).collect::<Vec<_>>().join(" "))
            .collect();
        assert_eq!(
            single,
            vec![
                "UID:envoy-oncall-bob-20261206 DTSTART;VALUE=DATE:20261206 DURATION:P2D SUMMARY:Envoy on-call (bob)",
                "UID:envoy-oncall-dan-20261208 DTSTART;VALUE=DATE:20261208 DURATION:P3D SUMMARY:Envoy on-call (dan)",
                "UID:envoy-oncall-bob-20261211 DTSTART;VALUE=DATE:20261211 DURATION:P2D SUMMARY:Envoy on-call (bob)",
                "UID:envoy-oncall-cat-20270117 DTSTART;VALUE=DATE:20270117 DURATION:P7D SUMMARY:Envoy on-call (cat)",
            ]
        );
    }
}
