//! The security plugin as the core loads it. Its page shows the advisories from its data
//! files. The core fetches the files and passes them in (`crusti_sdk::data`).

use super::inputs::{self, Inputs};
use super::linked::{LINKED, LINKED_FILES};
use super::views::{self, Asked, CLAIM};
use super::{ADVISORIES, ADVISORIES_FILES, ADVISORY};
use crusti_sdk::abi::{Plugin, answered};
use crusti_sdk::core::{LABELS, MINUTE};
use crusti_sdk::slot::{self, Crumb, Page};
use crusti_sdk::view::{Node, View};

/// The plugin's name.
pub const NAME: &str = "security";

/// The plugin: the list of advisories, a page for each, and the badge in the header.
pub static PLUGIN: Plugin = Plugin {
    answers: &[(slot::PAGE, |args| answered(args, page)), (slot::CRUMBS, |args| answered(args, crumbs)), (slot::HEADER, |_| serde_json::to_value(header()).ok())],
    data: &[(ADVISORIES.0, ADVISORIES_FILES.at), (LINKED.0, LINKED_FILES.at)],
    section: Some((CLAIM.name, CLAIM.rest)),
    reads: &[LABELS, MINUTE],
    labelled: &[ADVISORY],
    ..Plugin::named(NAME)
};

/// The header on every page: a badge that links to the security page, once advisories are
/// loaded. Empty on a site with no advisories file.
fn header() -> View {
    inputs::advisories().iter().map(|advisories| views::badge(advisories, &inputs::warned(advisories, inputs::now()))).collect()
}

fn crumbs(of: &Page) -> Option<Vec<Crumb>> {
    let list = || Some(Asked::default().href());
    let security = ("security".to_string(), list());
    Some(match asked(of, "advisory") {
        Some(id) => vec![security, ("advisories".into(), list()), (id.to_string(), None)],
        None => vec![security, ("advisories".into(), None)],
    })
}

/// The value of this query key in the page address, if present and not empty.
fn asked<'a>(of: &'a Page, key: &str) -> Option<&'a str> {
    of.query.iter().find(|(name, _)| name == key).map(|(_, value)| value.as_str()).filter(|value| !value.is_empty())
}

fn page(of: &Page) -> Option<View> {
    let inputs = Inputs::read();
    let (title, shown) = match asked(of, "advisory") {
        Some(id) => crate::advisory::page(id, &inputs),
        None => ("Security / Advisories".into(), views::page(&inputs, &Asked::of(&of.query))),
    };
    Some([vec![Node::Title { text: title, code: false, literal: None }], shown].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_it_reads_and_answers() {
        let manifest = PLUGIN.manifest();
        assert_eq!(manifest.name, NAME);
        assert_eq!(manifest.answers, vec![slot::PAGE.to_string(), slot::CRUMBS.to_string(), slot::HEADER.to_string()]);
        // The minute, or nothing would be known to be old.
        assert_eq!(manifest.reads, [LABELS, MINUTE]);
        assert!(CLAIM.allowed());
    }

    #[test]
    fn an_advisory_is_under_the_advisories_in_the_crumbs() {
        let of = |query: &[(&str, &str)]| Page { query: query.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect(), ..Page::default() };
        let names = |of: &Page| crumbs(of).unwrap().into_iter().map(|(name, _)| name).collect::<Vec<_>>();
        assert_eq!(names(&of(&[])), ["security", "advisories"]);
        assert_eq!(names(&of(&[("state", "all")])), ["security", "advisories"]);
        let crumbs = crumbs(&of(&[("advisory", "GHSA-a")])).unwrap();
        assert_eq!(crumbs[1..], [("advisories".to_string(), Some("#/security".to_string())), ("GHSA-a".to_string(), None)]);
    }

    #[test]
    fn what_is_not_known_or_is_old_is_said_on_both_pages() {
        use crate::inputs::tests::at_minute;
        use crusti_sdk::data::{Given, give, give_as};
        let both = |day: &str| {
            at_minute(&format!("{day}T00:00"));
            [vec![], vec![("advisory".to_string(), "GHSA-abcd-1234-wxyz".to_string())]].map(|query| format!("{:?}", page(&Page { query, ..Page::default() }).unwrap()))
        };
        let file = || Given::Loaded(r#"{"schema": 1, "generated": "2099-02-02T10:20:30Z"}"#.into());
        give(ADVISORIES.0, "", Given::Loaded(r#"{"schema": 1, "generated": "2099-02-02T10:20:30Z", "unpublished": true}"#.into()));
        for kind in [LINKED.0, LABELS] {
            give(kind, "", file());
        }
        assert!(both("2099-02-03").iter().all(|page| !page.contains("are not known") && page.contains("advisories 2099-02-02 10:20 UTC")), "{:?}", both("2099-02-03"));
        assert!(both("2099-02-09").iter().all(|page| page.contains("collected more than 2 days ago")));
        for (kind, what) in [(LINKED.0, "issues and pull requests"), (LABELS, "labels"), (ADVISORIES.0, "advisories")] {
            give(kind, "", Given::Failed);
            assert!(both("2099-02-03").iter().all(|page| page.contains(&format!("The {what} are not known: the file could not be fetched or read."))), "{what}: {:?}", both("2099-02-03"));
        }
        assert!(header().is_empty());
        give(ADVISORIES.0, "", file());
        assert_eq!(header().len(), 1);
        // The header warns of the advisories as the list does, and else says nothing of it.
        let same = |minute: &str, warns: &str| {
            at_minute(minute);
            let (list, header) = (format!("{:?}", page(&Page::default()).unwrap()), format!("{:?}", header()));
            assert!(list.contains(warns) && header.contains(warns), "{minute}: {list} {header}");
        };
        same("2099-02-04T10:21", "The advisories were collected more than 2 days ago, at 2099-02-02 10:20 UTC");
        same("2099-02-02T10:00", "The advisories are said to be collected at 2099-02-02 10:20 UTC");
        at_minute("2099-02-02T10:30");
        assert!(format!("{:?}", header()).contains("only published ones are known here\""), "{:?}", header());
        give_as(ADVISORIES.0, "", file(), true);
        same("2099-02-02T10:30", "The advisories changed but could not be fetched again");
        give(ADVISORIES.0, "", Given::Loaded(r#"{"schema": 1}"#.into()));
        same("2099-02-02T10:30", "It is not known when the advisories were collected");
    }
}
