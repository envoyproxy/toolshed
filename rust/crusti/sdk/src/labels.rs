//! Labels: the site's own set of them, put on things that plugins say can be labelled.
//!
//! A site writes its labels in one file: each label it has, with what it is for and the kinds
//! of thing it can be put on, and then what has which label, by kind and id, with who put it
//! there and when. A kind is a plugin's own, as `tasks/task`, and a plugin's manifest
//! says which of its kinds can be labelled (`labelled`). `labels` checks the file and writes
//! what the core gives the plugins (`Labels`). A plugin that lists `crusti/labels` in its
//! manifest's `reads` can then ask what labels anything has, and what has a label, whichever
//! plugin's it is.

use crate::data::{self, Fetched};
use crate::model::{day_of, is_day};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// What the file says it is, which changes when what is in it does. Schema 2 added a label's
/// `color`. A file with no colours is written as schema 1, so a reader that knows only that
/// still reads it (`Labels::schema_for`).
pub const SCHEMA: u32 = 2;

/// The schemas this reads: a file written for schema 1 is one with no colours.
pub const READS: [u32; 2] = [1, 2];

/// The labels of a site, and what has which.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Labels {
    pub schema: u32,
    /// When the file was made.
    pub generated: String,
    /// Each label the site has.
    pub labels: Vec<Label>,
    /// What has which label.
    pub given: Vec<Given>,
}

/// A label the site has.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Label {
    /// Its name, as `review:ok`: lower case letters, digits, `-` and `:`. Each part between
    /// the `:`s starts with a letter or a digit.
    pub name: String,
    /// What it means.
    pub about: String,
    /// The kinds of thing it can be put on, as `tasks/task`.
    pub on: Vec<String>,
    /// Its colour, as six hex digits such as `2da44e`, as a forge writes a label's colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// Whether a text is a colour as six hex digits, with no `#`.
pub fn is_color(color: &str) -> bool {
    color.len() == 6 && color.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The dark text that is written on a light colour.
pub const DARK_INK: &str = "#1d2125";
/// The light text that is written on a dark colour.
pub const LIGHT_INK: &str = "#ffffff";

/// The text to write on a colour of six hex digits (`is_color`), so it can be read: dark or
/// light, whichever is further from it in contrast, as WCAG works it out. None if it is not a
/// colour.
pub fn ink(color: &str) -> Option<&'static str> {
    if !is_color(color) {
        return None;
    }
    let luminance = |hex: &str| {
        let channel = |at: usize| {
            let value = f64::from(u8::from_str_radix(hex.get(at..at + 2).unwrap_or("00"), 16).unwrap_or(0)) / 255.0;
            if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(0) + 0.7152 * channel(2) + 0.0722 * channel(4)
    };
    let (of, dark, light) = (luminance(color), luminance(&DARK_INK[1..]), luminance(&LIGHT_INK[1..]));
    let contrast = |a: f64, b: f64| (a.max(b) + 0.05) / (a.min(b) + 0.05);
    Some(if contrast(of, dark) >= contrast(of, light) { DARK_INK } else { LIGHT_INK })
}

/// A label put on something.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Given {
    /// The kind of thing, and which, by its id.
    pub kind: String,
    pub id: String,
    pub label: String,
    /// Who put it there, and when, as `YYYY-MM-DD`, if that is known.
    pub by: Option<String>,
    pub at: Option<String>,
}

/// Whether a text can be the name of a label: lower case letters, digits, `-` and `:`, where
/// each part between the `:`s starts with a letter or a digit.
pub fn is_name(name: &str) -> bool {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let part = |part: &str| part.bytes().next().is_some_and(plain) && part.bytes().all(|b| plain(b) || b == b'-');
    name.len() <= 60 && name.split(':').all(part)
}

/// Whether a text can be a kind of thing that is labelled: `<plugin>/<kind>`, each a name
/// with no `:`.
pub fn is_kind(kind: &str) -> bool {
    kind.split_once('/').is_some_and(|(plugin, what)| is_name(plugin) && is_name(what) && !plugin.contains(':') && !what.contains(':'))
}

impl Labels {
    /// The labels written, checked: each label once, put only on what it can be, and once on
    /// each. Anything that is not what it should be fails, with where it is: its place in
    /// `labels` or `given`, counted from 1. What is written there is not said, as an error can
    /// go to a log that more can read than the labels.
    pub fn checked(written: Labels, now: &str) -> Result<Labels, String> {
        if written.schema != 0 && !READS.contains(&written.schema) {
            return Err(format!("the labels are written for a schema that this does not read: it reads schemas 1 and {SCHEMA}"));
        }
        let Some(today) = day_of(now) else {
            return Err(format!("the time now, {now:?}, is not a time"));
        };
        let mut names = BTreeSet::new();
        for (at, label) in written.labels.iter().enumerate() {
            let fails = |why: &str| Err(format!("entry {} of `labels` {why}", at + 1));
            if !is_name(&label.name) {
                return fails("has a name that is not lower case letters, digits, - and :");
            }
            if !names.insert(label.name.as_str()) {
                return fails("has the name of one before it");
            }
            if label.on.is_empty() {
                return fails("is not on any kind of thing");
            }
            if label.color.as_deref().is_some_and(|color| !is_color(color)) {
                return fails("has a colour that is not six hex digits");
            }
            if !label.on.iter().all(|kind| is_kind(kind)) {
                return fails("is on what is not a kind as <plugin>/<kind>");
            }
            if label.on.iter().collect::<BTreeSet<_>>().len() != label.on.len() {
                return fails("is on a kind twice");
            }
        }
        let mut seen = BTreeSet::new();
        for (at, given) in written.given.iter().enumerate() {
            let fails = |why: &str| Err(format!("entry {} of `given` {why}", at + 1));
            if !is_kind(&given.kind) {
                return fails("has a kind that is not one as <plugin>/<kind>");
            }
            let Some(label) = written.labels.iter().find(|label| label.name == given.label) else {
                return fails("has a label that the site does not have");
            };
            if !label.on.contains(&given.kind) {
                return fails("has a label that is not put on its kind");
            }
            if given.id.is_empty() || given.id.len() > 100 || given.id.chars().any(char::is_control) {
                return fails("has an id that cannot be one");
            }
            if given.by.as_deref().is_some_and(|by| by.trim().is_empty()) {
                return fails("is by no one: leave `by` out if it is not known");
            }
            if let Some(day) = &given.at {
                if !is_day(day) {
                    return fails("has an `at` that is not a day as YYYY-MM-DD");
                }
                if day.as_str() > today {
                    return fails(&format!("has an `at` that is after today, {today}"));
                }
            }
            if !seen.insert((&given.kind, &given.id, &given.label)) {
                return fails("gives what one before it gives");
            }
        }
        Ok(Labels { schema: Labels::schema_for(&written.labels), generated: now.to_string(), ..written })
    }

    /// The schema labels are written as: 1 if none has a colour, else this one.
    pub fn schema_for(labels: &[Label]) -> u32 {
        if labels.iter().any(|label| label.color.is_some()) { SCHEMA } else { 1 }
    }

    /// The labels of something.
    pub fn of(&self, kind: &str, id: &str) -> Vec<&Given> {
        self.given.iter().filter(|given| given.kind == kind && given.id == id).collect()
    }

    /// Whether something has a label.
    pub fn has(&self, kind: &str, id: &str, label: &str) -> bool {
        self.given.iter().any(|given| given.kind == kind && given.id == id && given.label == label)
    }

    /// What has a label, of any kind, whichever plugin's it is.
    pub fn labelled(&self, label: &str) -> Vec<&Given> {
        self.given.iter().filter(|given| given.label == label).collect()
    }
}

/// The site's labels, as the core gives them to a plugin that reads them. None until it has,
/// or if the site has none.
pub fn site() -> Option<std::rc::Rc<Labels>> {
    match data::fetched::<Labels>(crate::core::LABELS, "") {
        Fetched::Loaded(labels) if READS.contains(&labels.schema) => Some(labels),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = "2026-06-15T12:00:00Z";

    fn written() -> Labels {
        Labels {
            labels: vec![
                Label { name: "review:ok".into(), about: "Looked at and fine".into(), on: vec!["tasks/task".into()], color: Some("2da44e".into()) },
                Label { name: "later".into(), about: "Not now".into(), on: vec!["tasks/task".into(), "notes/note".into()], color: None },
            ],
            given: vec![
                Given { kind: "tasks/task".into(), id: "T-1".into(), label: "review:ok".into(), by: Some("someone".into()), at: Some("2026-06-15".into()) },
                Given { kind: "notes/note".into(), id: "n1".into(), label: "later".into(), by: None, at: None },
            ],
            ..Labels::default()
        }
    }

    fn fails(change: impl FnOnce(&mut Labels), says: &str) {
        let mut bad = written();
        change(&mut bad);
        let problem = Labels::checked(bad, NOW).unwrap_err();
        assert!(problem.contains(says), "{problem}");
    }

    #[test]
    fn what_has_which_label() {
        let labels = Labels::checked(written(), NOW).unwrap();
        assert_eq!((labels.schema, labels.generated.as_str()), (2, NOW));
        assert!(labels.has("tasks/task", "T-1", "review:ok"));
        assert!(!labels.has("tasks/task", "T-2", "review:ok") && !labels.has("notes/note", "T-1", "review:ok"));
        assert_eq!((labels.of("tasks/task", "T-1").len(), labels.of("tasks/task", "T-2").len()), (1, 0));
        assert_eq!((labels.labelled("review:ok").len(), labels.labelled("later").len(), labels.labelled("none").len()), (1, 1, 0));
    }

    #[test]
    fn a_colour_is_six_hex_digits() {
        assert!(is_color("2da44e") && is_color("ABCDEF"));
        assert!(!is_color("#2da44e") && !is_color("2da44") && !is_color("red;x:y") && !is_color("gggggg"));
        fails(|bad| bad.labels[0].color = Some("red".into()), "entry 1 of `labels` has a colour that is not six hex digits");
    }

    #[test]
    fn text_on_a_colour_is_dark_or_light_as_it_can_be_read() {
        // White and pale colours have dark text, and black and deep colours light text.
        for light in ["ffffff", "FFFFFF", "fef2c0", "2da44e", "a2eeef", "e4e669"] {
            assert_eq!(ink(light), Some(DARK_INK), "{light}");
        }
        for dark in ["000000", "16191c", "0e8a16", "d73a4a", "5319e7", "0052cc"] {
            assert_eq!(ink(dark), Some(LIGHT_INK), "{dark}");
        }
        assert_eq!((ink("#ffffff"), ink("fff"), ink("red;x:y")), (None, None, None));
    }

    #[test]
    fn the_schema_is_this_one_an_older_one_or_none() {
        let mut this = written();
        this.schema = SCHEMA;
        assert!(Labels::checked(this, NOW).is_ok());
        // A file written for schema 1 is read. Labels with no colour are written as schema 1,
        // and with one as schema 2, whatever the file said.
        let mut older = written();
        older.schema = 1;
        older.labels.iter_mut().for_each(|label| label.color = None);
        assert_eq!(Labels::checked(older.clone(), NOW).unwrap().schema, 1);
        older.schema = SCHEMA;
        assert_eq!(serde_json::to_value(Labels::checked(older, NOW).unwrap()).unwrap()["schema"], 1);
        assert_eq!(serde_json::to_value(Labels::checked(written(), NOW).unwrap()).unwrap()["schema"], 2);
        let mut coloured = written();
        coloured.schema = 1;
        assert_eq!(Labels::checked(coloured, NOW).unwrap().schema, 2);
        fails(|bad| bad.schema = SCHEMA + 1, "schema");
        let problem = Labels::checked(written(), "now").unwrap_err();
        assert!(problem.contains("is not a time"), "{problem}");
    }

    #[test]
    fn names_are_plain() {
        for good in ["ok", "review:ok", "a-b:c-d:9", "0"] {
            assert!(is_name(good), "{good}");
        }
        for bad in ["", "Not OK", ":a", "a:", "a::b", "-a", "a:-b", "a b", "a/b", &"a".repeat(61)] {
            assert!(!is_name(bad), "{bad}");
        }
        fails(|bad| bad.labels[0].name = "Not OK".into(), "lower case");
        fails(|bad| bad.labels[0].name = "review::ok".into(), "lower case");
        fails(|bad| bad.labels.push(bad.labels[0].clone()), "entry 3 of `labels` has the name of one before it");
    }

    #[test]
    fn a_label_is_on_kinds_of_thing() {
        assert!(is_kind("tasks/task") && !is_kind("tasks") && !is_kind("tasks/a:b") && !is_kind("/task") && !is_kind("tasks/a/b"));
        fails(|bad| bad.labels[0].on = vec![], "not on any kind");
        fails(|bad| bad.labels[0].on = vec!["task".into()], "is not a kind as");
        fails(|bad| bad.labels[0].on = vec!["tasks/task".into(), "tasks/task".into()], "on a kind twice");
    }

    #[test]
    fn a_label_is_given_only_where_it_can_be() {
        fails(|bad| bad.given[0].label = "nope".into(), "entry 1 of `given` has a label that the site does not have");
        fails(|bad| bad.given[0].kind = "other/thing".into(), "has a label that is not put on its kind");
        fails(|bad| bad.given[0].kind = "other".into(), "has a kind that is not one");
        fails(|bad| bad.given[0].id = String::new(), "cannot be one");
        fails(|bad| bad.given.push(bad.given[0].clone()), "entry 3 of `given` gives what one before it gives");
    }

    #[test]
    fn who_gave_it_and_when() {
        fails(|bad| bad.given[0].by = Some(" ".into()), "by no one");
        fails(|bad| bad.given[0].at = Some("2026-02-30".into()), "not a day");
        fails(|bad| bad.given[0].at = Some("15/06/2026".into()), "not a day");
        fails(|bad| bad.given[0].at = Some("2026-06-16".into()), "after today");
    }

    #[test]
    fn a_problem_says_where_it_is_and_not_what() {
        // Each change writes something wrong that has a SECRET in it, or on the second thing
        // that has a label, whose id is one.
        let changes: [fn(&mut Labels); 11] = [
            |bad| bad.labels[1].name = "SECRET".into(),
            |bad| bad.labels[1].color = Some("SECRET".into()),
            |bad| bad.labels[1].on = vec!["SECRET".into()],
            |bad| bad.labels[1].on = vec![],
            |bad| bad.given[1].kind = "SECRET".into(),
            |bad| bad.given[1].label = "SECRET".into(),
            |bad| bad.given[1].label = "review:ok".into(),
            |bad| bad.given[1].id = "SECRET\n".into(),
            |bad| bad.given[1].by = Some(String::new()),
            |bad| bad.given[1].at = Some("SECRET".into()),
            |bad| bad.given[1].at = Some("9999-01-01".into()),
        ];
        for (at, change) in changes.into_iter().enumerate() {
            let mut bad = written();
            bad.given[1].id = "SECRET".into();
            change(&mut bad);
            let problem = Labels::checked(bad, NOW).unwrap_err();
            let list = if at < 4 { "labels" } else { "given" };
            assert!(problem.starts_with(&format!("entry 2 of `{list}` ")), "{at}: {problem}");
            assert!(!["SECRET", "review:ok", "notes/note", "9999"].iter().any(|said| problem.contains(said)), "{at}: {problem}");
        }
    }

    #[test]
    fn nothing_written_is_left_out() {
        let read = |json: &str| serde_json::from_str::<Labels>(json).map(|_| ()).map_err(|problem| problem.to_string());
        assert!(read(r#"{"labels": [], "given": []}"#).is_ok());
        assert!(read(r#"{"labels": [], "give": []}"#).unwrap_err().contains("unknown field"));
        assert!(read(r#"{"labels": [{"name": "a", "about": "", "on": [], "colour": "red"}]}"#).unwrap_err().contains("unknown field"));
        assert!(read(r#"{"given": [{"kind": "tasks/task", "id": "1", "label": "a", "who": "me"}]}"#).unwrap_err().contains("unknown field"));
    }
}
