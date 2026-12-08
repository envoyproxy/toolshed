//! Which pull requests' changes have been looked at, from the page, at which commit, so that
//! their CI is only approved once their code has been: as it is kept in the browser, under
//! `VIEWED_KEY`, as JSON, of `<number>@<sha>` to when, to the millisecond. More than one tab
//! may keep it, so what each keeps is added to what the others have, never put in its place.

use std::collections::BTreeMap;

/// Where it is kept, in the browser.
pub const VIEWED_KEY: &str = "ci-tasks-viewed";
/// The most that are kept, the latest, so that it does not grow without end.
pub const MOST_VIEWED: usize = 100;

/// Of a pull request, at a commit, as it is kept.
pub fn viewed_key(number: u64, sha: &str) -> String {
    format!("{number}@{sha}")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Viewed(BTreeMap<String, String>);

impl Viewed {
    /// As it was kept, or, if it was not, or cannot be read, none.
    pub fn of(kept: Option<&str>) -> Viewed {
        Viewed(kept.and_then(|kept| serde_json::from_str(kept).ok()).unwrap_or_default())
    }

    /// As it is to be kept.
    pub fn kept(&self) -> String {
        serde_json::to_string(&self.0).unwrap_or_default()
    }

    /// Whether it has been looked at, as is, so its CI may be approved.
    pub fn has(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    /// That it was looked at, `at`.
    pub fn view(&mut self, key: &str, at: &str) {
        self.0.insert(key.into(), at.into());
    }

    /// With what is kept elsewhere, as another tab has it: each that either has, at the latest
    /// either looked at it.
    pub fn merge(&mut self, other: &Viewed) {
        for (key, at) in &other.0 {
            let ours = self.0.entry(key.clone()).or_default();
            if at > ours {
                ours.clone_from(at);
            }
        }
    }

    /// Only of those still to approve, `waiting`, as of when that was worked out, `as_of`, or
    /// looked at since, as another tab may have a newer list; and only so many: `newest`, if it
    /// is one, as it has just been looked at, and the latest of the rest.
    /// If what is waiting is not all known, `None`, as GitHub did not give all of it, none is
    /// forgotten for not being in it, as it may be, but only for there being too many.
    pub fn reconcile_with(&mut self, waiting: Option<&[String]>, as_of: &str, newest: Option<&str>) {
        let all: Vec<String> = self.0.keys().cloned().collect();
        self.reconcile(waiting.unwrap_or(&all), as_of, newest);
    }

    pub fn reconcile(&mut self, waiting: &[String], as_of: &str, newest: Option<&str>) {
        // To the second, as the list is, and if as late, as it may be of it.
        let since = |at: &String| at.get(..19).zip(as_of.get(..19)).is_some_and(|(at, as_of)| at >= as_of);
        self.0.retain(|key, at| waiting.contains(key) || since(at));
        if self.0.len() <= MOST_VIEWED {
            return;
        }
        let kept = newest.and_then(|key| self.0.remove_entry(key));
        let mut rest: Vec<(String, String)> = std::mem::take(&mut self.0).into_iter().collect();
        rest.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        rest.truncate(MOST_VIEWED - usize::from(kept.is_some()));
        self.0 = rest.into_iter().chain(kept).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_looked_at_unlocks_it_until_it_changes() {
        let mut viewed = Viewed::of(None);
        let (key, newer) = (viewed_key(7, "abc"), viewed_key(7, "def"));
        assert_eq!(key, "7@abc");
        assert!(!viewed.has(&key));
        viewed.view(&key, "2026-12-08T10:00:00.000Z");
        assert!(viewed.has(&key));
        // As it is kept, and read again.
        let kept = Viewed::of(Some(&viewed.kept()));
        assert_eq!(kept, viewed);
        assert!(kept.has(&key));
        // Not once there is another commit of it.
        assert!(!kept.has(&newer));
        // What cannot be read is none.
        assert_eq!(Viewed::of(Some("not json")), Viewed::default());
        assert_eq!(Viewed::of(Some("[1, 2]")), Viewed::default());
    }

    #[test]
    fn what_other_tabs_keep_is_added_to() {
        let (one, two) = (viewed_key(1, "a"), viewed_key(2, "b"));
        let mut here = Viewed::default();
        here.view(&one, "2026-12-08T10:00:00.000Z");
        let mut there = Viewed::default();
        there.view(&two, "2026-12-08T10:00:01.000Z");
        there.view(&one, "2026-12-08T09:00:00.000Z");
        here.merge(&there);
        assert!(here.has(&one) && here.has(&two));
        // At the latest either has.
        assert_eq!(here.0[&one], "2026-12-08T10:00:00.000Z");
        there.merge(&here);
        assert_eq!(there, here);
    }

    #[test]
    fn only_what_is_waiting_is_kept_and_only_so_many() {
        let mut viewed = Viewed::default();
        let (gone, kept) = (viewed_key(1, "a"), viewed_key(2, "b"));
        viewed.view(&gone, "2026-12-08T10:00:00.000Z");
        viewed.view(&kept, "2026-12-08T11:00:00.000Z");
        let as_of = "2026-12-08T12:00:00Z";
        viewed.reconcile(std::slice::from_ref(&kept), as_of, None);
        assert!(!viewed.has(&gone) && viewed.has(&kept));
        // But what was looked at since the list was worked out is kept, as it may be of a newer
        // list, in another tab.
        let newer = viewed_key(3, "c");
        viewed.view(&newer, "2026-12-08T12:00:00.500Z");
        viewed.reconcile(std::slice::from_ref(&kept), as_of, None);
        assert!(viewed.has(&newer));
        // Nor what is not waiting, if what is is not all known.
        viewed.reconcile_with(None, "2026-12-08T12:00:01Z", None);
        assert!(viewed.has(&newer) && viewed.has(&kept));
        viewed.reconcile_with(Some(std::slice::from_ref(&kept)), "2026-12-08T12:00:01Z", None);
        assert!(!viewed.has(&newer));
        // The latest, if there are more than so many.
        let waiting: Vec<String> = (0..MOST_VIEWED as u64 + 5).map(|n| viewed_key(n, "c")).collect();
        for (n, key) in waiting.iter().enumerate() {
            viewed.view(key, &format!("2026-12-08T10:{:02}:{:02}.000Z", n / 60, n % 60));
        }
        let mut capped = viewed.clone();
        capped.reconcile_with(None, as_of, None);
        assert_eq!(capped.0.len(), MOST_VIEWED);
        viewed.reconcile(&waiting, as_of, None);
        assert_eq!(viewed.0.len(), MOST_VIEWED);
        assert!(viewed.has(waiting.last().unwrap()) && !viewed.has(&waiting[0]));
    }

    #[test]
    fn what_was_just_looked_at_is_kept_however_many_were_looked_at_as_late() {
        let mut viewed = Viewed::default();
        // A hundred, all as late, and one more, as late, which, as they are sorted, is last.
        let mut waiting: Vec<String> = (100..100 + MOST_VIEWED as u64).map(|n| viewed_key(n, "a")).collect();
        let at = "2026-12-08T10:00:00.000Z";
        for key in &waiting {
            viewed.view(key, at);
        }
        waiting.push(viewed_key(999, "z"));
        let newest = waiting.last().unwrap();
        assert!(waiting.iter().all(|key| key <= newest));
        viewed.view(newest, at);
        viewed.reconcile(&waiting, "2026-12-08T12:00:00Z", Some(newest));
        assert_eq!(viewed.0.len(), MOST_VIEWED);
        assert!(viewed.has(newest));
    }
}
