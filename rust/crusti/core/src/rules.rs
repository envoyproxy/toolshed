//! What the pages decide about history, paging and controls, apart from the browser, so that it
//! can be tested: whether two fragments are the same place, whether the core goes to a place in
//! place, what a typed page goes to, and what a control shows while its message is answered.

use crate::{route, sift};
use std::collections::BTreeSet;

/// Where a fragment is, without its query: the route of the page.
pub fn route_of(hash: &str) -> &str {
    hash.split_once('?').map_or(hash, |(path, _)| path).trim_start_matches('#').trim_start_matches('/')
}

/// Whether two fragments are the same place, however each is written: the same path, and the
/// same query in the same order.
pub fn same_place(one: &str, other: &str) -> bool {
    route_of(one) == route_of(other) && route::query(one) == route::query(other)
}

/// The page a typed text goes to, of a table on page `now` of `pages`: a page, as
/// `sift::parse_page` reads it, and the nearest there is. None if it is not a page, or is the
/// page it is on, and the box then shows that page again.
pub fn page_typed(typed: &str, now: usize, pages: usize) -> Option<usize> {
    sift::parse_page(typed.trim()).map(|wanted| wanted.clamp(1, pages.max(1))).filter(|wanted| *wanted != now)
}

/// What the page box does with what was typed in it as the focus leaves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    /// Goes to the page typed.
    Goes,
    /// Puts the page it is on back in the box: the reader went to a link, or a control that
    /// goes somewhere, and that is where they go.
    Drops,
    /// Leaves what was typed as it is, as the reader is still on the box, only left the
    /// window, or the box was taken off the page.
    Stays,
}

/// What the page box does as the focus leaves it, told once it has settled: whether the box is
/// still on the page, whether the window still has the focus, whether the box does, and whether
/// the focus went to a link or a control that goes somewhere (`data-navigates`). Only Enter, or
/// leaving for anything else, goes to what was typed.
pub fn page_box_left(on_page: bool, window_focused: bool, still_on_box: bool, to_navigating: bool) -> Left {
    if !on_page || !window_focused || still_on_box {
        Left::Stays
    } else if to_navigating {
        Left::Drops
    } else {
        Left::Goes
    }
}

/// The page a list the core pages itself under `key` is on, as the URL `hash` says, unless its
/// filters, as `pairs`, are not what that says: they are about to be put in it, with its first
/// page (`app::ui::keep_in_url`).
pub fn page_after(hash: &str, key: &str, pairs: &[(&str, String)]) -> usize {
    let query = route::query(hash);
    let said = |name: &str| query.iter().find(|(at, _)| at == name).map_or("", |(_, value)| value.as_str());
    if pairs.iter().all(|(name, value)| said(name) == value) { sift::page_number(hash, key) } else { 1 }
}

/// How long a control that sent its message shows what the reader chose, at least, if the
/// plugin's view does not answer it, in milliseconds.
pub const HELD_FOR: f64 = 2000.0;

/// What the reader chose in a control with an action, until the plugin's view answers it: what
/// they chose, what the view said then, when, and on which page (`sift::page`).
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub chosen: String,
    pub said: String,
    pub at: f64,
    pub page: String,
}

/// What a control of which the view says `said` shows: what the reader chose, while that is
/// held, the page is of the same thing as the one it was chosen on (`same`), and the view says
/// what it did then. Otherwise the view has answered, or it is another thing's control, and it
/// shows what the view says.
pub fn shown<'a>(held: Option<&'a Held>, said: &str, same: impl Fn(&str) -> bool) -> Option<&'a str> {
    held.filter(|held| held.said == said && same(&held.page)).map(|held| held.chosen.as_str())
}

/// Whether a control that is still held, at the time `now`, goes back to what the view says,
/// as the plugin did not take what was chosen: once it has been held a while, none of the
/// data plugins and pages read is being fetched (`app::fetch::fetching`), and the reader is
/// not on it.
pub fn reverts(held: &Held, now: f64, focused: bool, fetching: bool) -> bool {
    now - held.at >= HELD_FOR && !focused && !fetching
}

/// The names in a page's own query which change how it is shown, and not what it is of, as the
/// page's controls and dialogs have said.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Within {
    /// The `param` of each control, which can have any value.
    pub params: BTreeSet<String>,
    /// What each dialog's button puts in the query and closing it takes out. One that has
    /// another value, and not none, is of another thing: a dialog to edit one, then the next.
    pub dialogs: BTreeSet<String>,
}

/// Whether two fragments are the same page of the same thing, shown otherwise at most: the same
/// path, and the same own query but for what is changed `within` the page. What tables keep is
/// not looked at.
pub fn same_item(one: &str, other: &str, within: &Within) -> bool {
    let own = |hash: &str| sift::own_query(route::query(hash)).into_iter().filter(|(name, _)| !within.params.contains(name)).collect::<BTreeSet<_>>();
    let (one, other, same) = (own(one), own(other), route_of(one) == route_of(other));
    let other_has = |name: &str, of: &BTreeSet<(String, String)>| of.iter().any(|(at, _)| at == name);
    same && one.symmetric_difference(&other).all(|(name, _)| within.dialogs.contains(name) && other_has(name, &one) != other_has(name, &other))
}

/// The names of the page's own query that a dialog is open by: those that its button's link
/// `href` and its `close` do not agree on. With no `close`, those that `href` adds to the page
/// the reader is on, `here`: one that `href` only leaves out may say what the page is of.
pub fn opened_by(href: &str, close: Option<&str>, here: &str) -> BTreeSet<String> {
    let own = |hash: &str| sift::own_query(route::query(hash)).into_iter().collect::<BTreeSet<_>>();
    let name = |(name, _): &(String, String)| name.clone();
    let (opens, shut) = (own(href), own(close.unwrap_or(here)));
    match close {
        Some(_) => opens.symmetric_difference(&shut).map(name).collect(),
        None => opens.iter().filter(|(name, _)| !shut.iter().any(|(at, _)| at == name)).map(name).collect(),
    }
}

/// The link `href`, which was made when the page was at `was`, as it would be made now that it
/// is at `now`: the page as it is now, with what the link changes of it. A link to another path
/// changes nothing of this one, and is as it is.
pub fn carried(href: &str, was: &str, now: &str) -> String {
    if was == now || route_of(href) != route_of(was) || route_of(now) != route_of(was) {
        return href.to_string();
    }
    let (wants, had) = (route::query(href), route::query(was));
    let value = |of: &[(String, String)], name: &str| of.iter().find(|(at, _)| at == name).map(|(_, value)| value.clone()).unwrap_or_default();
    let names: Vec<&String> = had.iter().filter(|(name, _)| !wants.iter().any(|(at, _)| at == name)).chain(&wants).map(|(name, _)| name).collect();
    let changed: Vec<(&str, String)> = names.into_iter().map(|name| (name.as_str(), value(&wants, name))).filter(|(name, wants)| *wants != value(&had, name)).collect();
    route::with_params(now, &changed)
}

/// How the core goes to another place on the site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    /// As a link does, with an entry in history to go back to.
    Push,
    /// In place of the entry the reader is on.
    Replace,
}

/// How the core goes from `here` to `to`, for a dialog's button or something in an open dialog
/// (`dialog`), or for anything else. What a dialog does stays in the history entry it is in, so
/// long as it is on the same path. None if it is the same place.
pub fn going(here: &str, to: &str, dialog: bool) -> Option<Go> {
    if same_place(here, to) {
        return None;
    }
    Some(if dialog && route_of(here) == route_of(to) { Go::Replace } else { Go::Push })
}

/// Whether a click on a link in an open dialog is followed by the core, and not by the browser:
/// a `plain` click, not taken already, on a link to a place on the site that opens here.
pub fn taken_over(plain: bool, prevented: bool, href: &str, target: Option<&str>) -> bool {
    plain && !prevented && href.starts_with('#') && target.is_none_or(|target| target.is_empty() || target == "_self")
}

/// Whether a press of the mouse may be the start of a click that a field's change waits for: of
/// the first button or the middle one, which follow links. Not of the right one, which opens a
/// menu that is told it was let go in place of the page, nor on a `list`, which opens too.
pub fn presses(button: i16, list: bool) -> bool {
    matches!(button, 0 | 1) && !list
}

/// Whether a dialog like one that views have let go of is that one, with its text or its title
/// changed: it is `shown`, or the reader `shut` it on the page they are still on. Otherwise it
/// is another, as when its own button was pressed, or the first closes to it.
pub fn renamed(shown: bool, shut: Option<&str>, here: &str) -> bool {
    shown || shut == Some(here)
}

/// Where a dialog that was closed on `here` goes, if the plugin says where (`close`), with what
/// the page's tables keep. None if that is nowhere else, and the dialog is then only closed.
pub fn closes_to(close: Option<&str>, here: &str) -> Option<String> {
    close.map(|close| sift::with_tables(close, here)).filter(|to| !same_place(to, here))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_place_is_written_many_ways() {
        assert!(same_place("#/a/b?x=1", "/a/b?x=1"));
        assert!(same_place("#a/b?x=1&y=", "#/a/b?x=1"));
        assert!(same_place("#/?x=1", "#?x=1"));
        assert!(same_place("#/a?x=a%20b", "#/a?x=a+b"));
        assert!(!same_place("#/a?x=1", "#/b?x=1"));
        assert!(!same_place("#/a?x=1&y=2", "#/a?y=2&x=1"));
        assert!(!same_place("#/a?x=1", "#/a?x=2"));
    }

    #[test]
    fn a_typed_page_is_a_page_there_is_and_not_this_one() {
        assert_eq!(page_typed("3", 1, 7), Some(3));
        assert_eq!(page_typed(" 3 ", 1, 7), Some(3));
        assert_eq!(page_typed("99", 1, 7), Some(7));
        assert_eq!(page_typed("007", 1, 7), Some(7));
        assert_eq!(page_typed("7", 7, 7), None);
        assert_eq!(page_typed("99", 7, 7), None);
        for bad in ["", "0", "-1", "+3", "1e2", "two", "3.5"] {
            assert_eq!(page_typed(bad, 2, 7), None, "{bad}");
        }
    }

    #[test]
    fn the_page_box_goes_only_on_leaving_for_what_does_not_go_somewhere() {
        assert_eq!(page_box_left(true, true, false, false), Left::Goes);
        // A link or a control that goes somewhere, as a step of this bar or another's.
        assert_eq!(page_box_left(true, true, false, true), Left::Drops);
        // Taken off the page, the window left, or still on the box.
        assert_eq!(page_box_left(false, true, false, false), Left::Stays);
        assert_eq!(page_box_left(true, false, false, false), Left::Stays);
        assert_eq!(page_box_left(true, false, false, true), Left::Stays);
        assert_eq!(page_box_left(true, true, true, false), Left::Stays);
    }

    #[test]
    fn a_dialog_goes_in_place_on_its_path() {
        // Opening it, a param, what a table keeps, a dialog in it, and the page without it.
        for to in ["#/p?d=1&x=1", "#/p?d=1&t.page=2", "#/p?d=1&e=1", "#/p", "#p?x=1"] {
            assert_eq!(going("#/p?d=1", to, true), Some(Go::Replace), "{to}");
            assert_eq!(going("#/p?d=1", to, false), Some(Go::Push), "{to}");
        }
        for to in ["#/q?d=1", "#/p/a?d=1", "#/"] {
            assert_eq!(going("#/p?d=1", to, true), Some(Go::Push), "{to}");
        }
        assert_eq!(going("#/p?x=1", "#p?x=1", true), None);
        assert_eq!(going("#/p?x=1", "/p?x=1", false), None);
        assert_eq!((route_of("#/p/a?x=1"), route_of("p/a"), route_of("#/")), ("p/a", "p/a", ""));
    }

    #[test]
    fn only_plain_clicks_on_links_here_are_taken_over() {
        for target in [None, Some("_self"), Some("")] {
            assert!(taken_over(true, false, "#/p?t.page=2", target));
        }
        assert!(!taken_over(false, false, "#/p", None));
        assert!(!taken_over(true, true, "#/p", None));
        for href in ["", "https://example.com/", "/data/x.json"] {
            assert!(!taken_over(true, false, href, None), "{href:?}");
        }
        assert!(!taken_over(true, false, "#/p", Some("_blank")));
    }

    #[test]
    fn a_dialog_closes_with_what_was_changed_in_it() {
        assert_eq!(closes_to(Some("#/p"), "#/p?d=1").as_deref(), Some("#/p"));
        // The plugin says its own query in `close`, and the tables' is added.
        assert_eq!(closes_to(Some("#/p?x=1"), "#/p?d=1&x=1&t.page=2&t.q=fix").as_deref(), Some("#/p?x=1&t.page=2&t.q=fix"));
        assert_eq!(closes_to(None, "#/p?d=1"), None);
        assert_eq!(closes_to(Some("#/p?d=1"), "#/p?d=1&t.page=2"), None);
    }

    #[test]
    fn a_list_is_on_its_first_page_once_its_filters_change() {
        let hash = "#/commits?status=bad&commits.page=3";
        assert_eq!(page_after(hash, "commits", &[("status", "bad".into()), ("workflow", String::new())]), 3);
        assert_eq!(page_after(hash, "commits", &[("status", "good".into())]), 1);
        assert_eq!(page_after(hash, "commits", &[("workflow", "build".into())]), 1);
        assert_eq!(page_after(hash, "commits", &[("status", String::new())]), 1);
        assert_eq!(page_after("#/commits?commits.page=2", "commits", &[]), 2);
    }

    #[test]
    fn a_control_shows_what_was_chosen_until_the_view_answers() {
        let held = Held { chosen: "b".into(), said: "a".into(), at: 1000.0, page: "#/p?x=1".into() };
        // The view has not answered: drawn again as it was, it shows what was chosen, however
        // long that takes.
        assert_eq!(shown(Some(&held), "a", |_| true), Some("b"));
        // The view answered, with the choice or another.
        assert_eq!(shown(Some(&held), "b", |_| true), None);
        assert_eq!(shown(Some(&held), "c", |_| true), None);
        assert_eq!(shown(None, "a", |_| true), None);
        // A control kept the same on another page is that page's.
        assert_eq!(shown(Some(&held), "a", |page| page != "#/p?x=1"), None);
    }

    fn within(params: &[&str], dialogs: &[&str]) -> Within {
        let names = |of: &[&str]| of.iter().map(|name| name.to_string()).collect();
        Within { params: names(params), dialogs: names(dialogs) }
    }

    #[test]
    fn a_page_is_of_the_same_thing_however_it_is_filtered() {
        let within = within(&["who", "flaky"], &["open", "edit"]);
        let same = |one: &str, other: &str| {
            let is = same_item(one, other, &within);
            assert_eq!(is, same_item(other, one, &within));
            is
        };
        // Its controls' params, with any value, and in any order.
        assert!(same("#/p?item=1", "#/p?who=a&item=1"));
        assert!(same("#/p?who=a&item=1&flaky=1", "#/p?item=1&who=b"));
        // A dialog opened, and closed.
        assert!(same("#/p?item=1", "#/p?item=1&open=1&who=a"));
        assert!(same("#/p?edit=a", "#/p"));
        // What tables keep.
        assert!(same("#/p?item=1&t.page=2", "#/p?t.q=x&item=1"));
        // Another thing: another path, another value, or a dialog of another.
        assert!(!same("#/p?item=1", "#/q?item=1"));
        assert!(!same("#/p?item=1", "#/p?item=2"));
        assert!(!same("#/p?item=1", "#/p"));
        assert!(!same("#/p?edit=a", "#/p?edit=b"));
    }

    #[test]
    fn a_dialogs_names_are_what_opening_it_changes() {
        let names = |href: &str, close: Option<&str>, here: &str| opened_by(href, close, here).into_iter().collect::<Vec<_>>();
        assert_eq!(names("#/p?x=1&open=1", Some("#/p?x=1"), "#/p?x=1&y=2"), ["open"]);
        assert_eq!(names("#/p?open=1&x=1", Some("#/p?x=1&t.page=2"), "#/p"), ["open"]);
        assert_eq!(names("#/p?edit=a", Some("#/p?edit=b"), "#/p"), ["edit"]);
        assert!(names("#/p?x=1&y=2", Some("#/p?y=2&x=1"), "#/p").is_empty());
        // With no close, what its link adds, and not what it leaves out or the item it is on.
        assert_eq!(names("#/p?open=1", None, "#/p?item=2"), ["open"]);
        assert!(names("#/p?item=1&open=1", None, "#/p?item=2&open=1").is_empty());
    }

    #[test]
    fn a_dialog_like_one_that_was_closed_is_another() {
        assert!(renamed(true, None, "#/p?open=a"));
        // Closed and not left, as with no close: a count in its title changed, and it stays shut.
        assert!(renamed(false, Some("#/p?open=a"), "#/p?open=a"));
        // The button of another was pressed, or it closed to another.
        assert!(!renamed(false, Some("#/p?open=a"), "#/p?open=b"));
        assert!(!renamed(false, None, "#/p?open=b"));
    }

    #[test]
    fn only_a_press_that_can_follow_a_link_is_waited_for() {
        assert!(presses(0, false) && presses(1, false));
        assert!(!presses(2, false) && !presses(3, false));
        assert!(!presses(0, true));
    }

    #[test]
    fn a_link_made_before_a_change_is_followed_with_it() {
        let (was, now) = ("#/p?x=1&t.page=3", "#/p?x=1&who=bob");
        // A step, a sort, a chip and a dialog's button, as each was made from `was`.
        assert_eq!(carried("#/p?x=1&t.page=4", was, now), "#/p?x=1&who=bob&t.page=4");
        assert_eq!(carried("#/p?x=1&t.sort=n", was, now), "#/p?x=1&who=bob&t.sort=n");
        assert_eq!(carried("#/p?x=1&t.page=3&open=1", was, now), "#/p?x=1&who=bob&open=1");
        // A link that takes something out, or changes the same thing.
        assert_eq!(carried("#/p?t.page=3", was, now), "#/p?who=bob");
        assert_eq!(carried("#/p?x=1&who=ann", was, now), "#/p?x=1&who=ann");
        assert_eq!(carried("#/p", "#/p?who=a", "#/p?who=b"), "#/p");
        // Another path, and nothing changed.
        assert_eq!(carried("#/q?x=2", was, now), "#/q?x=2");
        assert_eq!(carried("#/p?x=2", was, was), "#/p?x=2");
    }

    #[test]
    fn a_control_goes_back_only_once_nothing_is_waited_on_and_the_reader_left_it() {
        let held = Held { chosen: "b".into(), said: "a".into(), at: 1000.0, page: "#/p?x=1".into() };
        let later = 1000.0 + HELD_FOR;
        assert!(reverts(&held, later, false, false));
        assert!(!reverts(&held, later - 1.0, false, false));
        assert!(!reverts(&held, later, true, false));
        assert!(!reverts(&held, later, false, true));
    }
}
