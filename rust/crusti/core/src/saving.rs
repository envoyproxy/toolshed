//! What the core does with a download (`view::Node::Download`) that is not the browser's: which
//! downloads are being prepared, and when to stop asking a plugin for a file. The site uses
//! this in `app::download` and `app::load`, and it is tested here.
//!
//! A download is known by its action (`key`), so that a button drawn again for the same action
//! is the same download, and pressing either while it is being prepared does nothing. Each
//! press has a ticket. Leaving the page forgets every download (`Downloads::leave`), so the
//! ticket of one being prepared is no longer wanted: the plugin is not asked again for it, and
//! what it answers is not saved.

use std::collections::HashMap;

/// How many times a plugin is asked for a file, at most. A plugin's download request should
/// change nothing, as it may be asked this often for one press.
pub const ASKS: usize = 8;

/// How long the core waits for what a plugin read to be fetched, in all, in milliseconds.
pub const WAIT: f64 = 30_000.0;

/// How often the core looks at whether what a plugin read for a file has arrived, in
/// milliseconds.
pub const LOOK: i32 = 100;

/// What the reader is told when the plugin has no file, and nothing it read is new to it.
pub const NO_FILE: &str = "There is no file to save.";

/// What the reader is told when the plugin has no file, and some of what it read could not be
/// fetched.
pub const UNFETCHED: &str = "There is no file to save: what it is made from could not be fetched.";

/// What the reader is told when what the plugin read did not arrive in time.
pub const TOO_LONG: &str = "The file took too long to prepare.";

/// What the reader is told when the plugin was asked as often as it is, and had no file.
pub const UNFINISHED: &str = "There is no file to save: the plugin did not finish it.";

/// What the reader is told when the plugin stopped.
pub const STOPPED: &str = "The plugin stopped.";

/// What the reader is told when the plugin was answering something else. It is only while
/// the page is being drawn, so pressing again is enough.
pub const BUSY: &str = "The plugin was busy. Press the button again.";

/// What the reader is told when the plugin's answer was longer than the core reads
/// (`abi::REPLY_MOST`). A file the core would save is never that long as a `file::Saved`.
pub const TOO_LONG_REPLY: &str = "The plugin's answer was too long to read.";

/// What the reader is told when the plugin does not build the file the button asks for.
pub const NOT_TAKEN: &str = "The plugin does not build this file.";

/// Why a download that is no longer wanted ended. The reader is not told.
pub const CANCELLED: &str = "The page was left.";

/// Why a plugin's reply could not be had.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreplied {
    /// It could not be asked, or its reply could not be read.
    Failed,
    /// Its reply is longer than the core reads. It was given back unread.
    TooLong,
}

/// What becomes of asking a plugin for a file once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Once<T> {
    /// It answered, or had no answer, and said what it read.
    Asked(T),
    /// Its reply was too long. The reader is told, and the plugin goes on.
    Refused(&'static str),
    /// It failed, or would not say what it read: it is stopped.
    Stop,
}

/// What becomes of asking a plugin for a file once, from how the asking went and whether it
/// then said what it read. A reply too long to read does not stop it, as a reply to a request
/// for a view does: it was only asked because the reader pressed a button.
pub fn once<T>(asked: Result<T, Unreplied>, said_what_it_read: bool) -> Once<T> {
    match (asked, said_what_it_read) {
        (Ok(asked), true) => Once::Asked(asked),
        (Err(Unreplied::TooLong), true) => Once::Refused(TOO_LONG_REPLY),
        _ => Once::Stop,
    }
}

/// What a download is known by: its action's name and arguments.
pub fn key(name: &str, args: &serde_json::Value) -> String {
    format!("{name}\n{args}")
}

/// What a download is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Doing {
    #[default]
    Nothing,
    Preparing,
    /// Why there is no file.
    Failed(String),
}

/// The downloads on the page, by their key, each with the ticket of the press it is doing.
#[derive(Debug, Default)]
pub struct Downloads {
    tickets: u64,
    each: HashMap<String, (u64, Doing)>,
}

impl Downloads {
    pub fn doing(&self, key: &str) -> Doing {
        self.each.get(key).map(|(_, doing)| doing.clone()).unwrap_or_default()
    }

    /// The reader pressed a download's button. Its ticket, unless it is being prepared already,
    /// when the press does nothing. Why it had no file before is forgotten.
    pub fn press(&mut self, key: &str) -> Option<u64> {
        if self.doing(key) == Doing::Preparing {
            return None;
        }
        self.tickets += 1;
        self.each.insert(key.to_string(), (self.tickets, Doing::Preparing));
        Some(self.tickets)
    }

    /// Whether the press with this ticket is still wanted: the download is being prepared for
    /// it, and the page was not left since.
    pub fn wanted(&self, key: &str, ticket: u64) -> bool {
        self.each.get(key).is_some_and(|(of, doing)| *of == ticket && *doing == Doing::Preparing)
    }

    /// A press is done: the file was saved, or there was none, and why. Returns whether that
    /// changed anything, which it does not if the press is no longer wanted.
    pub fn done(&mut self, key: &str, ticket: u64, saved: Result<(), String>) -> bool {
        if !self.wanted(key, ticket) {
            return false;
        }
        let doing = saved.err().map_or(Doing::Nothing, Doing::Failed);
        self.each.insert(key.to_string(), (ticket, doing));
        true
    }

    /// The page was left: every download is forgotten, and none being prepared is wanted.
    /// Returns whether there were any.
    pub fn leave(&mut self) -> bool {
        let any = !self.each.is_empty();
        self.each.clear();
        any
    }
}

/// What to do once a plugin had no file and what it read has been looked at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// Some of it is still being fetched: look again in a while.
    Wait,
    /// It has been told something new: ask it again.
    Ask,
    /// Stop, and tell the reader why there is no file.
    Stop(&'static str),
}

/// What to do once a plugin, asked `asked` times, had no file. `elapsed` is how long it has
/// been since the reader pressed the button, in milliseconds. `states` are the states of what
/// it read, as it has been told them (`abi`), and `changed` whether any of them is new to it
/// since it was last asked.
pub fn next(asked: usize, elapsed: f64, states: &[&str], changed: bool) -> Next {
    if states.contains(&"loading") {
        return if elapsed > WAIT { Next::Stop(TOO_LONG) } else { Next::Wait };
    }
    if !changed {
        // It would answer the same.
        let unfetched = states.iter().any(|state| matches!(*state, "failed" | "unreadable"));
        return Next::Stop(if unfetched { UNFETCHED } else { NO_FILE });
    }
    if asked >= ASKS { Next::Stop(UNFINISHED) } else { Next::Ask }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_reply_too_long_is_refused_and_the_plugin_goes_on() {
        assert_eq!(once(Ok(Some(1)), true), Once::Asked(Some(1)));
        assert_eq!(once(Ok(None::<u8>), true), Once::Asked(None));
        assert_eq!(once(Err::<u8, _>(Unreplied::TooLong), true), Once::Refused(TOO_LONG_REPLY));
        // A plugin that fails, or then will not say what it read, is stopped, too long or not.
        assert_eq!(once(Err::<u8, _>(Unreplied::Failed), true), Once::Stop);
        assert_eq!(once(Err::<u8, _>(Unreplied::TooLong), false), Once::Stop);
        assert_eq!(once(Ok(Some(1)), false), Once::Stop);
    }

    #[test]
    fn a_download_is_known_by_its_action() {
        assert_eq!(key("notes/save", &json!({"day": 1})), key("notes/save", &json!({"day": 1})));
        assert_ne!(key("notes/save", &json!({"day": 1})), key("notes/save", &json!({"day": 2})));
        assert_ne!(key("notes/save", &json!(null)), key("notes/other", &json!(null)));
        // A name cannot run into the arguments.
        assert_ne!(key("a/b", &json!("c")), key("a/b\"c", &json!(null)));
    }

    #[test]
    fn a_press_while_preparing_does_nothing() {
        let mut downloads = Downloads::default();
        assert_eq!(downloads.doing("a"), Doing::Nothing);
        let first = downloads.press("a").unwrap();
        assert_eq!(downloads.doing("a"), Doing::Preparing);
        // The second press of a double click, or of a button drawn again for it.
        assert_eq!(downloads.press("a"), None);
        // Another download is pressed on its own.
        let other = downloads.press("b").unwrap();
        assert_ne!(first, other);
        assert!(downloads.wanted("a", first) && downloads.wanted("b", other));
        assert!(downloads.done("a", first, Ok(())));
        assert_eq!(downloads.doing("a"), Doing::Nothing);
        assert!(!downloads.wanted("a", first));
        // Done once is done.
        assert!(!downloads.done("a", first, Err("late".into())));
        assert_eq!(downloads.doing("a"), Doing::Nothing);
        assert!(downloads.press("a").is_some());
    }

    #[test]
    fn why_there_was_no_file_is_forgotten_on_the_next_press() {
        let mut downloads = Downloads::default();
        let ticket = downloads.press("a").unwrap();
        assert!(downloads.done("a", ticket, Err("No notes.".into())));
        assert_eq!(downloads.doing("a"), Doing::Failed("No notes.".into()));
        let again = downloads.press("a").unwrap();
        assert_eq!(downloads.doing("a"), Doing::Preparing);
        // An older press is not wanted.
        assert!(!downloads.wanted("a", ticket) && downloads.wanted("a", again));
    }

    #[test]
    fn leaving_the_page_drops_what_is_being_prepared() {
        let mut downloads = Downloads::default();
        let preparing = downloads.press("a").unwrap();
        let failed = downloads.press("b").unwrap();
        downloads.done("b", failed, Err("No notes.".into()));
        assert!(downloads.leave());
        assert!(!downloads.leave());
        // Nothing is said of either, and what the plugin answers for the first is dropped.
        assert_eq!((downloads.doing("a"), downloads.doing("b")), (Doing::Nothing, Doing::Nothing));
        assert!(!downloads.wanted("a", preparing));
        assert!(!downloads.done("a", preparing, Ok(())));
        assert_eq!(downloads.doing("a"), Doing::Nothing);
        // Pressed again on the next page, it is a download of its own.
        let next = downloads.press("a").unwrap();
        assert!(next != preparing && downloads.wanted("a", next));
        assert!(!downloads.done("a", preparing, Err("late".into())));
        assert_eq!(downloads.doing("a"), Doing::Preparing);
    }

    #[test]
    fn a_plugin_is_waited_for_while_what_it_read_is_fetched() {
        assert_eq!(next(1, 0.0, &["loaded", "loading"], false), Next::Wait);
        assert_eq!(next(1, 0.0, &["loading"], true), Next::Wait);
        assert_eq!(next(1, WAIT, &["loading"], true), Next::Wait);
        assert_eq!(next(1, WAIT + 1.0, &["loading"], true), Next::Stop(TOO_LONG));
    }

    #[test]
    fn a_plugin_is_asked_again_only_when_it_has_been_told_something_new() {
        assert_eq!(next(1, 0.0, &["loaded"], true), Next::Ask);
        assert_eq!(next(1, 0.0, &["missing", "loaded"], true), Next::Ask);
        assert_eq!(next(ASKS - 1, 0.0, &["loaded"], true), Next::Ask);
        assert_eq!(next(ASKS, 0.0, &["loaded"], true), Next::Stop(UNFINISHED));
        // After the wait has run out too, as it was told what arrived last.
        assert_eq!(next(1, WAIT + 1.0, &["loaded"], true), Next::Ask);
    }

    #[test]
    fn a_plugin_with_nothing_new_to_it_and_no_file_has_none() {
        assert_eq!(next(1, 0.0, &[], false), Next::Stop(NO_FILE));
        assert_eq!(next(1, 0.0, &["loaded", "missing"], false), Next::Stop(NO_FILE));
        assert_eq!(next(1, 0.0, &["loaded", "failed"], false), Next::Stop(UNFETCHED));
        assert_eq!(next(2, 0.0, &["unreadable"], false), Next::Stop(UNFETCHED));
    }
}
