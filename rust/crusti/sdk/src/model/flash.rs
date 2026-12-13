//! What changed when the data was updated live, so the page can flash it, as a price ticker does.
//!
//! Values and rows are noted each time they are drawn. One flashes only if it is drawn just
//! after data from a live update arrived, and it differs from how it was last drawn: a value
//! that is different, a row that is new, or a row whose fingerprint is different. Drawing for
//! any other reason, such as going to another page or the clock moving on, flashes nothing.

use super::{Commit, Failure};
use std::collections::{BTreeSet, HashMap};
use std::fmt::Debug;
use std::hash::{DefaultHasher, Hash, Hasher};

/// How long after data arrives a redraw is taken to be caused by it, in milliseconds. A redraw
/// follows within a few milliseconds, so this only needs to allow for a slow page.
pub const ARRIVED_MS: f64 = 1000.0;

/// What was last drawn, and when data from a live update last arrived.
#[derive(Default)]
pub struct Changes {
    /// When data last arrived, unless something else has redrawn the page since.
    arrived: Option<f64>,
    /// Each value, by where it is drawn.
    values: HashMap<String, String>,
    /// The fingerprints of the rows of each list, by their keys, by the list.
    rows: HashMap<String, HashMap<String, u64>>,
}

impl Changes {
    /// Notes that data from a live update arrived, at `now` (milliseconds).
    pub fn arrived(&mut self, now: f64) {
        self.arrived = Some(now);
    }

    /// Notes that the page is about to be redrawn for a reason other than new data, so nothing
    /// drawn next is flashed.
    pub fn quiet(&mut self) {
        self.arrived = None;
    }

    /// Notes that the page in view is being left for another, or another view of it. What was
    /// drawn on it is forgotten, so that what is drawn next on a page is drawn for the first
    /// time, whenever its data comes, and nothing drawn next flashes.
    pub fn left_page(&mut self) {
        self.quiet();
        self.values.retain(|at, _| !at.starts_with(PAGE));
        self.rows.retain(|list, _| !list.starts_with(PAGE));
    }

    /// Whether what is drawn at `now` is drawn because data just arrived.
    fn fresh(&self, now: f64) -> bool {
        self.arrived.is_some_and(|at| (0.0..ARRIVED_MS).contains(&(now - at)))
    }

    /// Whether the value drawn `at` somewhere changed with the data that just arrived. It is
    /// noted either way, so it is compared with this next time.
    pub fn value(&mut self, at: &str, value: &str, now: f64) -> bool {
        let fresh = self.fresh(now);
        match self.values.get_mut(at) {
            Some(was) if was == value => false,
            Some(was) => {
                *was = value.to_string();
                fresh
            }
            None => {
                self.values.insert(at.to_string(), value.to_string());
                false
            }
        }
    }

    /// The rows of a list which changed with the data that just arrived, by their keys: those
    /// which are new, and those whose fingerprints are different. All of them are noted, so they
    /// are compared with these next time. A list not drawn before has no rows that changed.
    /// Rows which share a key are taken as one, whose fingerprint is of all of them, in order.
    pub fn rows<K: Into<String>>(&mut self, list: &str, rows: impl IntoIterator<Item = (K, u64)>, now: f64) -> BTreeSet<String> {
        let mut prints: HashMap<String, u64> = HashMap::new();
        for (key, print) in rows {
            prints.entry(key.into()).and_modify(|was| *was = was.rotate_left(1) ^ print).or_insert(print);
        }
        let rows = prints;
        let changed = match self.rows.get(list) {
            Some(was) if self.fresh(now) => rows.iter().filter(|(key, print)| was.get(*key) != Some(print)).map(|(key, _)| key.clone()).collect(),
            _ => BTreeSet::new(),
        };
        self.rows.insert(list.to_string(), rows);
        changed
    }

    /// `rows`, for a list of which only some rows are shown, such as one that is filtered: each
    /// row is given with whether it is shown. A row is noted only as it is shown, so one that
    /// changes, or is new, while it is hidden is told from how it was when it was last shown.
    /// A row that is no longer in the list is forgotten.
    pub fn rows_shown<K: Into<String>>(&mut self, list: &str, rows: impl IntoIterator<Item = (K, u64, bool)>, now: f64) -> BTreeSet<String> {
        let mut shown: HashMap<String, u64> = HashMap::new();
        let mut hidden: BTreeSet<String> = BTreeSet::new();
        for (key, print, seen) in rows {
            let key = key.into();
            if seen {
                shown.entry(key).and_modify(|was| *was = was.rotate_left(1) ^ print).or_insert(print);
            } else {
                hidden.insert(key);
            }
        }
        let fresh = self.fresh(now);
        let Some(was) = self.rows.get(list) else {
            self.rows.insert(list.to_string(), shown);
            return BTreeSet::new();
        };
        let changed = if fresh { shown.iter().filter(|(key, print)| was.get(*key) != Some(print)).map(|(key, _)| key.clone()).collect() } else { BTreeSet::new() };
        let mut noted = shown;
        for key in hidden {
            if !noted.contains_key(&key)
                && let Some(print) = was.get(&key)
            {
                noted.insert(key, *print);
            }
        }
        self.rows.insert(list.to_string(), noted);
        changed
    }
}

/// What marks the keys of what is drawn on a page, rather than around it, as the header is.
const PAGE: &str = "page ";

/// The key of something drawn `at` somewhere on a page, by where the page is (its URL's `#`,
/// less any query), which is forgotten when the page is left. No `#`, or one with nothing
/// after it, is the same page as `#/`.
pub fn on_page(at: &str, page: &str) -> String {
    // Not by its query, which filters what is shown, and is rewritten as they change without the
    // page being left: what was drawn before is still what a change is told from.
    let page = page.split_once('?').map_or(page, |(path, _)| path);
    let page = if page.is_empty() || page == "#" { "#/" } else { page };
    format!("{PAGE}{page} {at}")
}

/// A fingerprint of what a row shows, to tell whether it changed. Give it only what does not
/// change as the clock moves on, such as when something was, but not how long ago that is.
pub fn fingerprint(shown: &impl Debug) -> u64 {
    let mut hasher = DefaultHasher::new();
    format!("{shown:?}").hash(&mut hasher);
    hasher.finish()
}

/// The rows of a table of commits, by their shas, with fingerprints of what each shows: its
/// runs, what was not green, and `more`, which is a fingerprint of what else is shown of each,
/// by the first seven characters of its sha, as its tests. They are of all the commits,
/// whichever are shown, so that one revealed later, as a filter changes, is not new then. None
/// while what else is shown is not known, as the rows are not all drawn until it is: so that,
/// when it is, the rows are drawn for the first time.
pub fn commit_rows<'a>(commits: &'a [Commit], failures: &[Failure], more: Option<&HashMap<String, u64>>) -> Option<Vec<(&'a str, u64)>> {
    let more = more?;
    let row = |commit: &'a Commit| {
        let failed: Vec<&Failure> = failures.iter().filter(|failure| failure.sha == commit.sha).collect();
        (commit.sha.as_str(), fingerprint(&(commit, failed, more.get(&commit.short()))))
    };
    Some(commits.iter().map(row).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn keys(keys: &[&str]) -> BTreeSet<String> {
        keys.iter().map(|key| key.to_string()).collect()
    }

    fn changes() -> Changes {
        let mut changes = Changes::default();
        changes.value("rate", "90%", 0.0);
        changes.rows("commits", [("a", 1), ("b", 1)], 0.0);
        changes
    }

    #[test]
    fn a_row_is_noted_only_as_it_is_shown() {
        let mut changes = Changes::default();
        changes.rows_shown("fruit", [("pear", 1, true), ("fig", 1, true), ("kiwi", 1, false)], 0.0);
        // The fig changes and the kiwi is new while they are hidden: neither is noted.
        changes.arrived(100.0);
        assert!(changes.rows_shown("fruit", [("pear", 1, true), ("fig", 2, false), ("kiwi", 1, false)], 110.0).is_empty());
        // Shown again by a filter, which is not data arriving, nothing flashes.
        changes.quiet();
        assert!(changes.rows_shown("fruit", [("pear", 1, false), ("fig", 2, true), ("kiwi", 1, true)], 120.0).is_empty());
        let mut changes = Changes::default();
        changes.rows_shown("fruit", [("pear", 1, true), ("fig", 1, true), ("kiwi", 1, false)], 0.0);
        changes.arrived(100.0);
        changes.rows_shown("fruit", [("pear", 1, true), ("fig", 2, false), ("kiwi", 1, false)], 110.0);
        // Shown as data arrives, they flash: the fig as changed, and the kiwi as new.
        changes.arrived(200.0);
        assert_eq!(changes.rows_shown("fruit", [("pear", 1, true), ("fig", 2, true), ("kiwi", 1, true)], 210.0), keys(&["fig", "kiwi"]));
        // A row gone from the list is forgotten, so it is new when it comes back.
        changes.rows_shown("fruit", [("pear", 1, true)], 220.0);
        assert_eq!(changes.rows_shown("fruit", [("pear", 1, true), ("fig", 2, true)], 230.0), keys(&["fig"]));
    }

    #[test]
    fn nothing_flashes_before_data_arrives() {
        let mut changes = changes();
        assert!(!changes.value("rate", "80%", 10.0));
        assert!(changes.rows("commits", [("a", 2), ("b", 1), ("c", 1)], 10.0).is_empty());
    }

    #[test]
    fn a_changed_value_flashes_once_data_arrives() {
        let mut changes = changes();
        changes.arrived(100.0);
        assert!(!changes.value("rate", "90%", 105.0));
        assert!(changes.value("rate", "80%", 110.0));
        // Drawn again as it is, it is not new.
        assert!(!changes.value("rate", "80%", 120.0));
    }

    #[test]
    fn a_value_not_drawn_before_does_not_flash() {
        let mut changes = changes();
        changes.arrived(100.0);
        assert!(!changes.value("other", "1", 105.0));
        assert!(changes.value("other", "2", 110.0));
    }

    #[test]
    fn a_redraw_long_after_data_arrived_does_not_flash() {
        let mut changes = changes();
        changes.arrived(100.0);
        assert!(!changes.value("rate", "80%", 100.0 + ARRIVED_MS));
        // But it is noted, so it does not flash later either.
        changes.arrived(5000.0);
        assert!(!changes.value("rate", "80%", 5001.0));
    }

    #[test]
    fn a_quiet_redraw_does_not_flash() {
        let mut changes = changes();
        changes.arrived(100.0);
        changes.quiet();
        assert!(!changes.value("rate", "80%", 110.0));
        assert!(changes.rows("commits", [("a", 2), ("b", 1), ("c", 1)], 110.0).is_empty());
    }

    #[test]
    fn new_rows_flash_once_data_arrives() {
        let mut changes = changes();
        changes.arrived(100.0);
        let new = changes.rows("commits", [("c", 1), ("a", 1)], 110.0);
        assert_eq!(new, keys(&["c"]));
        // Drawn again, they are no longer new, and a row which left and came back is.
        assert!(changes.rows("commits", [("c", 1), ("a", 1)], 120.0).is_empty());
        let back = changes.rows("commits", [("c", 1), ("a", 1), ("b", 1)], 130.0);
        assert_eq!(back, keys(&["b"]));
    }

    #[test]
    fn rows_that_show_something_else_flash_once_data_arrives() {
        let mut changes = changes();
        changes.arrived(100.0);
        assert_eq!(changes.rows("commits", [("a", 2), ("b", 1)], 110.0), keys(&["a"]));
        assert!(changes.rows("commits", [("a", 2), ("b", 1)], 120.0).is_empty());
    }

    #[test]
    fn rows_that_change_without_data_do_not_flash() {
        let mut changes = changes();
        assert!(changes.rows("commits", [("a", 2), ("b", 1)], 10.0).is_empty());
        // Nor once that is noted, when data arrives that does not change them.
        changes.arrived(100.0);
        assert!(changes.rows("commits", [("a", 2), ("b", 1)], 110.0).is_empty());
    }

    #[test]
    fn rows_that_share_a_key_flash_if_either_changed() {
        let mut changes = Changes::default();
        changes.rows("deploys", [("#8", 1), ("#8", 2)], 0.0);
        changes.arrived(100.0);
        assert!(changes.rows("deploys", [("#8", 1), ("#8", 2)], 110.0).is_empty());
        assert_eq!(changes.rows("deploys", [("#8", 1), ("#8", 3)], 120.0), keys(&["#8"]));
    }

    #[test]
    fn a_value_that_was_a_placeholder_flashes_once_data_arrives() {
        let mut changes = Changes::default();
        changes.value("year main 2026-12", "–", 0.0);
        changes.arrived(100.0);
        assert!(changes.value("year main 2026-12", "100%", 110.0));
    }

    fn commit(sha: &str) -> Commit {
        Commit { sha: sha.into(), checks: [("CI".to_string(), vec!["success".to_string()])].into(), ..Commit::default() }
    }

    // What a column says of a commit, as a plugin's `shown` gives it: a fingerprint by short sha.
    fn tested(sha: &str, failed: u64) -> HashMap<String, u64> {
        [(sha.to_string(), failed)].into()
    }

    #[test]
    fn all_commits_are_noted_so_none_revealed_later_flash() {
        let none = HashMap::new();
        let list = on_page("commits", "#/runs/2026-12/main");
        let mut changes = Changes::default();
        let before = [commit("aaaaaaa1"), commit("bbbbbbb1")];
        changes.rows(&list, commit_rows(&before, &[], Some(&none)).unwrap(), 0.0);
        // A commit comes with data, while a filter hides it: its row is noted all the same.
        changes.arrived(100.0);
        let now = [commit("aaaaaaa1"), commit("bbbbbbb1"), commit("ccccccc1")];
        let rows = commit_rows(&now, &[], Some(&none)).unwrap();
        assert_eq!(rows.iter().map(|(sha, _)| *sha).collect::<Vec<_>>(), ["aaaaaaa1", "bbbbbbb1", "ccccccc1"]);
        assert_eq!(changes.rows(&list, rows.clone(), 110.0), keys(&["ccccccc1"]));
        // So when the filter changes, still just after the data came, it is not new.
        assert!(changes.rows(&list, rows, 120.0).is_empty());
    }

    #[test]
    fn commit_rows_are_not_noted_while_their_tests_load() {
        let list = on_page("commits", "#/runs/2026-12/main");
        let commits = [commit("aaaaaaa1")];
        let mut changes = Changes::default();
        changes.arrived(100.0);
        // While the tests load, there are no rows to note.
        assert_eq!(commit_rows(&commits, &[], None), None);
        // When they come, just after other data arrived, the rows are drawn for the first time.
        let passed = tested("aaaaaaa", 0);
        assert!(changes.rows(&list, commit_rows(&commits, &[], Some(&passed)).unwrap(), 110.0).is_empty());
        // And a row flashes when its tests then change.
        changes.arrived(200.0);
        let failed = tested("aaaaaaa", 1);
        let rows = commit_rows(&commits, &[], Some(&failed)).unwrap();
        assert_eq!(changes.rows(&list, rows, 210.0), keys(&["aaaaaaa1"]));
        assert!(changes.rows(&list, commit_rows(&commits, &[], Some(&failed)).unwrap(), 220.0).is_empty());
    }

    #[test]
    fn commit_rows_flash_when_a_run_changes_or_fails() {
        let none = HashMap::new();
        let list = on_page("commits", "#/runs/2026-12/main");
        let mut changes = Changes::default();
        changes.rows(&list, commit_rows(&[commit("aaaaaaa1")], &[], Some(&none)).unwrap(), 0.0);
        changes.arrived(100.0);
        let mut failing = commit("aaaaaaa1");
        failing.checks.insert("CI".into(), vec!["failure".into()]);
        let failure = Failure { sha: "aaaaaaa1".into(), workflow: "CI".into(), ..Failure::default() };
        let failed = [failing];
        assert_eq!(changes.rows(&list, commit_rows(&failed, &[], Some(&none)).unwrap(), 110.0), keys(&["aaaaaaa1"]));
        changes.arrived(200.0);
        assert_eq!(changes.rows(&list, commit_rows(&failed, &[failure], Some(&none)).unwrap(), 210.0), keys(&["aaaaaaa1"]));
    }

    #[test]
    fn fingerprints_are_of_what_is_shown() {
        assert_eq!(fingerprint(&("abc", ["success"])), fingerprint(&("abc", ["success"])));
        assert_ne!(fingerprint(&("abc", ["success"])), fingerprint(&("abc", ["failure"])));
    }

    #[test]
    fn a_page_gone_to_is_drawn_for_the_first_time() {
        let mut changes = Changes::default();
        let (here, there) = (on_page("headline", "#/2026-11/main"), on_page("headline", "#/2026-12/main"));
        assert_eq!(on_page("headline", "#/2026-12/main?workflow=x"), there);
        for home in ["", "#", "#/", "#?a.q=x", "#/?a.q=x", "?a.q=x"] {
            assert_eq!(on_page("headline", home), on_page("headline", "#/"), "{home}");
        }
        changes.value(&here, "90%", 0.0);
        changes.value("badge main status", "passing", 0.0);
        changes.left_page();
        // What another page fetches, as it is gone to, is drawn just after other data arrived.
        changes.arrived(100.0);
        assert!(!changes.value(&there, "80%", 110.0));
        assert!(changes.rows(&on_page("commits", "#/2026-12/main"), [("a", 1)], 110.0).is_empty());
        // Nor is going back compared with how it was before.
        changes.left_page();
        changes.arrived(200.0);
        assert!(!changes.value(&here, "70%", 210.0));
        // What is drawn around the page, as the header is, is still compared.
        assert!(changes.value("badge main status", "failing", 220.0));
    }

    #[test]
    fn the_first_row_of_an_empty_list_flashes() {
        let mut changes = changes();
        changes.rows("tasks", [] as [(&str, u64); 0], 0.0);
        changes.arrived(100.0);
        assert_eq!(changes.rows("tasks", [("x", 1)], 110.0), keys(&["x"]));
    }

    #[test]
    fn rows_of_a_list_not_drawn_before_do_not_flash() {
        let mut changes = changes();
        changes.arrived(100.0);
        assert!(changes.rows("tasks", [("x", 1)], 110.0).is_empty());
    }
}
