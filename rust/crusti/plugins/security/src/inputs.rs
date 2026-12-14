//! The files the pages read, and what is known from each, by one rule: a file is loaded, or
//! there is a note of why what it has is not known, as it is on its way, missing, or cannot be
//! read. So that nothing is said to be "none" that is only not known.

use super::linked::{self, LINKED, Linked};
use super::{ADVISORIES, Advisories, SCHEMA};
use crusti_sdk::core::{self, LABELS};
use crusti_sdk::data::{self, Fetched};
use crusti_sdk::labels::{Labels, READS};
use crusti_sdk::model::seconds_of;
use crusti_sdk::view::{Node, View};
use serde::de::DeserializeOwned;
use std::rc::Rc;

/// What a file has, or a note of why that is not known.
pub type Input<T> = Result<Rc<T>, Box<Node>>;

/// After how many days the advisories, and what names them, are said to be old. They are to be
/// collected at least daily.
const OLD: i64 = 2;

/// How many seconds a reader's clock can be behind the one of what collected a file.
const AHEAD: i64 = 5 * 60;

/// What the files are of, as the pages call it.
const OF_ADVISORIES: &str = "advisories";
const OF_LINKED: &str = "issues and pull requests";
const OF_LABELS: &str = "labels";

/// All the files, as they are now.
pub struct Inputs {
    pub advisories: Input<Advisories>,
    pub linked: Input<Linked>,
    pub labels: Input<Labels>,
    /// Now, to the minute, in seconds from 1970, once the core has said.
    pub now: Option<i64>,
}

impl Inputs {
    pub fn read() -> Inputs {
        let advisories = advisories();
        let mut linked = read(LINKED.0, OF_LINKED, |linked: &Linked| linked.schema, &[linked::SCHEMA]);
        // What names the advisories of another repository says nothing of these.
        if let (Ok(advisories), Ok(of)) = (&advisories, &linked)
            && advisories.repo != of.repo
        {
            linked = Err(Box::new(Node::problem(format!("The {OF_LINKED} are not known: the file is of another repository."))));
        }
        Inputs { advisories, linked, labels: read(LABELS, OF_LABELS, |labels: &Labels| labels.schema, &READS), now: now() }
    }

    /// Warnings about what is loaded: each file that changed and could not be fetched again, and
    /// each that was collected too long ago, or at no time that can be right. The labels are
    /// written only as they change, so they are never too old.
    pub fn warnings(&self) -> View {
        let advisories = self.advisories.as_ref().map_or_else(|_| Vec::new(), |of| warned(of, self.now));
        let linked = self.linked.as_ref().map_or_else(|_| Vec::new(), |of| [changed(LINKED.0, OF_LINKED), aged(OF_LINKED, &of.generated, self.now)].into_iter().flatten().collect());
        let labels = self.labels.as_ref().ok().and_then(|_| changed(LABELS, OF_LABELS));
        advisories.into_iter().chain(linked).chain(labels).map(Node::problem).collect()
    }

    /// Why what each file has is not known, for those of which it is not. Those of `but` are left
    /// out, as the page says it of them itself (`absent`).
    pub fn unknown(&self, but: &[&str]) -> View {
        let notes = [(OF_ADVISORIES, self.advisories.as_ref().err()), (OF_LINKED, self.linked.as_ref().err()), (OF_LABELS, self.labels.as_ref().err())];
        notes.into_iter().filter(|(what, _)| !but.contains(what)).filter_map(|(_, note)| note).map(|note| (**note).clone()).collect()
    }

    /// Which of the other files there are none of, as on a site of only what is published.
    pub fn absent(&self) -> Vec<&'static str> {
        let absent = |why: Option<&Box<Node>>, what: &'static str| why.filter(|why| ***why == no_file(what)).map(|_| what);
        [absent(self.linked.as_ref().err(), OF_LINKED), absent(self.labels.as_ref().err(), OF_LABELS)].into_iter().flatten().collect()
    }

    /// When each file was collected, in words.
    pub fn collected(&self) -> String {
        let said = self.times().map(|(what, time)| format!("{what} {}", time.map_or("not known".into(), |time| at(&time))));
        said.join(", ")
    }

    /// When each file was made, if it is loaded, the labels last.
    fn times(&self) -> [(&'static str, Option<String>); 3] {
        [
            (OF_ADVISORIES, self.advisories.as_ref().ok().map(|of| of.generated.clone())),
            (OF_LINKED, self.linked.as_ref().ok().map(|of| of.generated.clone())),
            (OF_LABELS, self.labels.as_ref().ok().map(|of| of.generated.clone())),
        ]
    }
}

/// The advisories alone, which are all that the header needs.
pub fn advisories() -> Input<Advisories> {
    read(ADVISORIES.0, OF_ADVISORIES, |advisories: &Advisories| advisories.schema, &[SCHEMA])
}

/// Now, to the minute, once the core has said.
pub fn now() -> Option<i64> {
    seconds_of(&format!("{}:00Z", core::minute()?))
}

/// What there is to warn of the advisories, on the pages and in the header alike.
pub fn warned(advisories: &Advisories, now: Option<i64>) -> Vec<String> {
    [changed(ADVISORIES.0, OF_ADVISORIES), aged(OF_ADVISORIES, &advisories.generated, now)].into_iter().flatten().collect()
}

/// That a file is an old copy, if it is.
fn changed(kind: &str, what: &str) -> Option<String> {
    data::old(kind, "").then(|| format!("The {what} changed but could not be fetched again. Showing the old copy."))
}

/// That a file was collected too long ago, or that when is not known, if so.
fn aged(what: &str, time: &str, now: Option<i64>) -> Option<String> {
    let Some(then) = seconds_of(time) else { return Some(format!("It is not known when the {what} were collected, so they may be old.")) };
    match now? - then {
        old if old >= OLD * 86_400 => Some(format!("The {what} were collected more than {OLD} days ago, at {}, so what is shown may have changed since.", at(time))),
        old if old < -AHEAD => Some(format!("The {what} are said to be collected at {}, which is still to come, so they may be old.", at(time))),
        _ => None,
    }
}

/// That what a file would have is not known, as there is none.
fn no_file(what: &str) -> Node {
    Node::note(format!("The {what} are not known: there is no file of them."))
}

/// A file the core has fetched, if it is of a schema that is read.
fn read<T: DeserializeOwned + 'static>(kind: &str, what: &str, schema: fn(&T) -> u32, reads: &[u32]) -> Input<T> {
    let unknown = |why: String| format!("The {what} are not known: {why}.");
    Err(Box::new(match data::fetched::<T>(kind, "") {
        Fetched::Loaded(of) if reads.contains(&schema(&of)) => return Ok(of),
        Fetched::Loaded(of) => Node::problem(unknown(format!("the file uses schema {}, which this page does not read", schema(&of)))),
        Fetched::Loading => Node::Fetching(format!("the {what}")),
        Fetched::Missing => no_file(what),
        Fetched::Unreadable | Fetched::Failed => Node::problem(unknown("the file could not be fetched or read".into())),
    }))
}

/// A time to the minute, or that it is not known.
fn at(time: &str) -> String {
    if seconds_of(time).is_some() { format!("{} UTC", crusti_sdk::model::when(time)) } else { "at a time that is not known".into() }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crusti_sdk::data::{Given, give, give_as};

    /// The files as they are when all are loaded, collected at the same time, today.
    pub fn inputs(advisories: Advisories, linked: Linked) -> Inputs {
        Inputs { advisories: Ok(Rc::new(advisories)), linked: Ok(Rc::new(linked)), labels: Ok(Rc::default()), now: seconds_of("2099-02-02T10:20:00Z") }
    }

    /// Gives the core's time, to the minute.
    pub fn at_minute(minute: &str) {
        give(core::MINUTE, "", Given::Loaded(format!("{minute:?}")));
    }

    /// Gives the core's copies of the three files, all good, but for the one that is said.
    fn given(but: Option<(&str, Given)>) {
        for (kind, text) in [(ADVISORIES.0, r#"{"schema": 1, "generated": "2099-02-02T10:20:30Z"}"#), (LINKED.0, r#"{"schema": 1, "generated": "2099-02-02T10:20:30Z"}"#), (LABELS, r#"{"schema": 1, "generated": "2098-02-02T10:20:30Z"}"#)] {
            let given = but.as_ref().filter(|(of, _)| *of == kind).map(|(_, given)| given.clone());
            give_as(kind, "", given.unwrap_or(Given::Loaded(text.into())), false);
        }
    }

    #[test]
    fn each_file_is_loaded_or_there_is_why_it_is_not() {
        at_minute("2099-02-03T00:00");
        given(None);
        let all = Inputs::read();
        assert!(all.unknown(&[]).is_empty() && all.warnings().is_empty(), "{:?}", all.warnings());
        assert_eq!(all.collected(), "advisories 2099-02-02 10:20 UTC, issues and pull requests 2099-02-02 10:20 UTC, labels 2098-02-02 10:20 UTC");
        for (kind, what) in [(ADVISORIES.0, "advisories"), (LINKED.0, "issues and pull requests"), (LABELS, "labels")] {
            for (state, says) in [
                (Given::Loading, Node::Fetching(format!("the {what}"))),
                (Given::Missing, Node::note(format!("The {what} are not known: there is no file of them."))),
                (Given::Unreadable, Node::problem(format!("The {what} are not known: the file could not be fetched or read."))),
                (Given::Failed, Node::problem(format!("The {what} are not known: the file could not be fetched or read."))),
                (Given::Loaded(r#"{"schema": 99}"#.into()), Node::problem(format!("The {what} are not known: the file uses schema 99, which this page does not read."))),
            ] {
                given(Some((kind, state)));
                let all = Inputs::read();
                assert_eq!(all.unknown(&[]), [says]);
                assert!(all.collected().contains(&format!("{what} not known")), "{}", all.collected());
            }
        }
        given(Some((LINKED.0, Given::Loaded(r#"{"schema": 1, "repo": "acme/other"}"#.into()))));
        assert_eq!(Inputs::read().unknown(&[]), [Node::problem("The issues and pull requests are not known: the file is of another repository.")]);
    }

    #[test]
    fn what_is_old_is_said() {
        let warned = |minute: &str| {
            at_minute(minute);
            Inputs::read().warnings().iter().map(|note| format!("{note:?}")).collect::<Vec<_>>()
        };
        given(None);
        // The limit is to the minute. Labels have none.
        assert!(warned("2099-02-04T10:20").is_empty());
        let old = warned("2099-02-04T10:21");
        assert!(old.len() == 2 && old[0].contains("The advisories were collected more than 2 days ago, at 2099-02-02 10:20 UTC") && old[1].contains("The issues and pull requests were"), "{old:?}");
        // A clock can be a few minutes behind, and no more.
        assert!(warned("2099-02-02T10:16").is_empty());
        let early = warned("2099-02-02T10:15");
        assert!(early.len() == 2 && early[0].contains("The advisories are said to be collected at 2099-02-02 10:20 UTC, which is still to come") && early[1].contains("The issues and pull requests are said"), "{early:?}");
        for generated in ["now", ""] {
            given(Some((ADVISORIES.0, Given::Loaded(format!(r#"{{"schema": 1, "generated": "{generated}"}}"#)))));
            let undated = warned("2099-02-03T00:00");
            assert!(undated.len() == 1 && undated[0].contains("It is not known when the advisories were collected"), "{undated:?}");
        }
        for (kind, what) in [(ADVISORIES.0, "advisories"), (LINKED.0, "issues and pull requests"), (LABELS, "labels")] {
            given(None);
            give_as(kind, "", Given::Loaded(r#"{"schema": 1, "generated": "2099-02-02T10:20:30Z"}"#.into()), true);
            let old = warned("2099-02-03T00:00");
            assert!(old.len() == 1 && old[0].contains(&format!("The {what} changed but could not be fetched again")), "{old:?}");
        }
    }
}
