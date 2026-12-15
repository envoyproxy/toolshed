//! The security plugin as the core loads it. Its pages show the advisories and security releases
//! from its data files. The core fetches the files and passes them in (`crusti_sdk::data`).

use super::branches::{self, BRANCHES, BRANCHES_FILES};
use super::inputs::{self, File, Inputs};
use super::linked::{LINKED, LINKED_FILES};
use super::patchset::{self, PATCHES, PATCHES_FILES};
use super::releases::{self, RELEASES, RELEASES_FILES, Release, Releases};
use super::verdict::Evidence;
use super::views::{self, Asked, CLAIM, Section};
use super::{ADVISORIES, ADVISORIES_FILES, ADVISORY};
use crusti_sdk::abi::{Plugin, answered};
use crusti_sdk::core::{LABELS, MINUTE};
use crusti_sdk::slot::{self, Crumb, Page};
use crusti_sdk::view::{Node, View};

/// The plugin's name.
pub const NAME: &str = "security";

/// The plugin: pages for advisories, releases, branches and the calendar, and the badge in the
/// header.
pub static PLUGIN: Plugin = Plugin {
    answers: &[(slot::PAGE, |args| answered(args, page)), (slot::CRUMBS, |args| answered(args, crumbs)), (slot::HEADER, |_| serde_json::to_value(header()).ok())],
    takes: &[(crate::email::BUILD, |args| answered(args, crate::email::build)), (patchset::BUILD, |args| answered(args, patchset::build))],
    data: &[(ADVISORIES.0, ADVISORIES_FILES.at), (RELEASES.0, RELEASES_FILES.at), (BRANCHES.0, BRANCHES_FILES.at), (PATCHES.0, PATCHES_FILES.at), (LINKED.0, LINKED_FILES.at)],
    section: Some((CLAIM.name, CLAIM.rest)),
    reads: &[LABELS, MINUTE],
    labelled: &[ADVISORY],
    ..Plugin::named(NAME)
};

/// The header on every page: a badge that links to the security page, once advisories are
/// loaded. Empty on a site with no advisories file.
fn header() -> View {
    inputs::advisories().iter().map(|advisories| views::badge(advisories, &inputs::warned(advisories))).collect()
}

fn crumbs(of: &Page) -> Option<Vec<Crumb>> {
    let security = ("security".to_string(), Some(Asked::default().href()));
    let releases = ("releases".to_string(), Some(releases::href()));
    if let Some(id) = asked(of, "advisory") {
        return Some(vec![security, ("advisories".into(), Some(Asked::default().href())), (id.to_string(), None)]);
    }
    Some(match (asked(of, "release"), asked(of, "branch"), view(of)) {
        (Some(slug), _, Some("patches")) => vec![security, releases, (release_name(slug), Some(releases::href_of(slug))), ("patches".into(), None)],
        (Some(slug), _, _) => vec![security, releases, (release_name(slug), None)],
        (None, Some(branch), _) => vec![security, ("patches".into(), Some(branches::href())), (branch.to_string(), None)],
        (None, None, Some("releases")) => vec![security, ("releases".into(), None)],
        (None, None, Some("patches")) => vec![security, ("patches".into(), None)],
        (None, None, Some("calendar")) => vec![security, ("calendar".into(), None)],
        _ => vec![security, ("advisories".into(), None)],
    })
}

/// A release's name, by slug. Falls back to the slug while the releases are not loaded.
fn release_name(slug: &str) -> String {
    inputs::releases().ok().and_then(|found| found.find(slug).map(|release| release.name.clone())).unwrap_or_else(|| slug.to_string())
}

/// The page title: the path within the security pages, down to the release, and the branch, a
/// literal name, if the page is one.
fn titled(of: &Page) -> Node {
    let branch = asked(of, "branch").filter(|_| asked(of, "release").is_none() && view(of) != Some("releases"));
    Node::Title { text: title(of), code: false, literal: branch.map(String::from) }
}

/// The page title as text, down to the release.
fn title(of: &Page) -> String {
    let release = asked(of, "release").map(release_name);
    let branch = asked(of, "branch");
    let in_releases = release.is_some() || view(of) == Some("releases");
    let mut title = vec!["Security".to_string()];
    if in_releases {
        title.push("Release".into());
        title.extend(release);
    } else if branch.is_some() || view(of) == Some("patches") {
        title.push("Patches".into());
    } else if view(of) == Some("calendar") {
        title.push("Calendar".into());
    } else {
        title.push("Advisories".into());
    }
    title.join(" / ")
}

/// The page's view. `branches` is another name for the patches.
fn view(of: &Page) -> Option<&str> {
    asked(of, "view").map(|view| if view == "branches" { "patches" } else { view })
}

/// The value of this query key in the page address, if present and not empty.
fn asked<'a>(of: &'a Page, key: &str) -> Option<&'a str> {
    of.query.iter().find(|(name, _)| name == key).map(|(_, value)| value.as_str()).filter(|value| !value.is_empty())
}

pub(crate) fn page(of: &Page) -> Option<View> {
    let inputs = Inputs::read();
    let (release, branch, view) = (asked(of, "release"), asked(of, "branch"), view(of));
    let (section, title, shown) = match asked(of, "advisory") {
        Some(id) => {
            let (title, shown) = crate::advisory::page(id, &inputs);
            (Section::Advisories, Node::Title { text: title, code: false, literal: None }, shown)
        }
        None => {
            let (section, shown) = match (release, branch, view) {
                (Some(_), _, _) | (None, None, Some("releases")) => (Section::Releases, releases_page(&inputs, release, of)),
                (None, Some(_), _) | (None, None, Some("patches")) => (Section::Branches, branches_page(&inputs, branch)),
                (None, None, Some("calendar")) => (Section::Calendar, calendar_page(&inputs, asked(of, "month"), &of.today)),
                _ => (Section::Advisories, views::page(&inputs, &Asked::of(&of.query))),
            };
            (section, titled(of), shown)
        }
    };
    // The section tabs first, then the page's title under them.
    Some([views::sections(section, inputs.releasing()), vec![title], shown].concat())
}

/// The list of releases, or one of them. It waits for every file it is made from, and says which
/// of them cannot be relied on.
fn releases_page(inputs: &Inputs, slug: Option<&str>, of: &Page) -> View {
    let Ok(found) = &inputs.releases else { return inputs.said(File::Releases) };
    let evidence = Evidence::of(inputs);
    if evidence.loading {
        return vec![waiting()];
    }
    let Some(slug) = slug else { return releases::list(found, &evidence) };
    // What names them is shown only of the advisories that are not in it.
    let mut page = if found.find(slug).is_some_and(Release::lists_others) { inputs.said(File::Linked) } else { Vec::new() };
    let tools = found.find(slug).map(|release| tools(found, release, &evidence, &of.query, of.asked.as_deref() == Some(patchset::ANYWAY))).unwrap_or_default();
    page.extend(releases::release(found, slug, &evidence, &inputs.linked, tools));
    page
}

/// The branches, or one of them.
fn branches_page(inputs: &Inputs, name: Option<&str>) -> View {
    let Ok(found) = &inputs.releases else { return inputs.said(File::Releases) };
    let evidence = Evidence::of(inputs);
    if evidence.loading {
        return vec![waiting()];
    }
    let mut page = [File::Releases, File::Branches, File::Patches].map(|file| inputs.said(file)).concat();
    if let Some(known) = &evidence.branches.file {
        page.extend(match name {
            Some(name) => branches::branch(found, known, &evidence, name),
            None => branches::overview(found, known, &evidence),
        });
    }
    page
}

/// The calendar, which needs only the releases.
fn calendar_page(inputs: &Inputs, month: Option<&str>, today: &str) -> View {
    let mut page = inputs.said(File::Releases);
    if let Ok(found) = &inputs.releases {
        page.extend(crate::calendar::page(found, month, today));
    }
    page
}

/// The release page with a dialog open, or with none if `dialog` is empty. Either way it keeps
/// what the patch set's fields have in the query, so closing the dialog does not lose it.
fn tool_href(slug: &str, query: &[(String, String)], dialog: &str) -> String {
    let value = |key: &str| query.iter().find(|(name, _)| name == key).map(|(_, value)| value.clone()).unwrap_or_default();
    let fields = ["name", "prefix", "suffix", "stamp"].map(|key| (key, value(key)));
    let pairs: Vec<(&str, String)> = [("release", slug.to_string()), ("dialog", dialog.to_string())].into_iter().chain(fields).collect();
    crusti_sdk::route::with_query(&views::CLAIM.href("").unwrap_or_default(), &pairs)
}

/// The release page's two dialogs: the embargo email and the patch set. Each is open when the
/// query names it. The patch set's fields keep their values in the query too. `anyway` is whether the
/// reader pressed for what is not complete in the one that is open, which the address never says.
fn tools(found: &Releases, release: &Release, evidence: &Evidence, query: &[(String, String)], anyway: bool) -> View {
    let value = |key: &str| query.iter().find(|(name, _)| name == key).map(|(_, value)| value.as_str());
    let open = value("dialog");
    let chosen = patchset::Chosen {
        release: release.slug.clone(),
        name: value("name").unwrap_or_default().trim().into(),
        prefix: value("prefix").unwrap_or_default().trim().into(),
        suffix: value("suffix").unwrap_or_default().trim().into(),
        stamp: value("stamp") != Some("0"),
    };
    let at = |dialog: &str| tool_href(&release.slug, query, dialog);
    let email = Node::Dialog {
        text: "Embargo email".into(),
        title: format!("Embargo email for {}", release.name),
        href: Some(at("email")),
        open: open == Some("email"),
        close: Some(at("")),
        body: if open == Some("email") { crate::email::dialog(found, release, evidence, &chosen, anyway) } else { Vec::new() },
        icon: Some(views::mail_icon()),
    };
    // An email that has the patch set attached has its dialog too, so the patch set has none of its own.
    let attach = found.email.as_ref().is_some_and(|email| email.attach);
    let patches = Node::Dialog {
        text: "Patch set".into(),
        title: format!("Patch set for {}", release.name),
        href: Some(at("patches")),
        open: open == Some("patches"),
        close: Some(at("")),
        body: if open == Some("patches") { patchset::dialog(found, release, evidence, &chosen, anyway) } else { Vec::new() },
        icon: Some(views::package_icon()),
    };
    // At the right, at the top of the release page.
    let tools = if attach { vec![email] } else { vec![email, patches] };
    vec![Node::Section { name: "tools".into(), of: tools }]
}

/// That a page waits for the files a release is made from, as it would say what is not so without
/// one of them.
pub(crate) fn waiting() -> Node {
    Node::Fetching("what the releases are made from".into())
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
        assert_eq!(manifest.data.len(), 5);
        assert!(CLAIM.allowed());
    }

    /// A page with this query, on a day.
    fn of(query: &[(&str, &str)]) -> Page {
        Page { query: query.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect(), today: "2099-01-10".into(), ..Page::default() }
    }

    #[test]
    fn a_patch_set_attached_to_the_email_has_no_dialog_of_its_own() {
        let release = Release { slug: "2099-01".into(), name: "2099 January".into(), ..Release::default() };
        let dialogs = |attach: bool| {
            let found = Releases { releases: vec![release.clone()], email: Some(crate::email::Settings { attach, ..Default::default() }), ..Releases::default() };
            format!("{:?}", tools(&found, &release, &Evidence::of(&crate::inputs::Inputs::at("2099-01-05T18:00:00Z")), &[], false))
        };
        assert!(dialogs(false).contains("Embargo email") && dialogs(false).contains("\"Patch set\""));
        assert!(dialogs(true).contains("Embargo email") && !dialogs(true).contains("\"Patch set\""));
    }

    #[test]
    fn closing_a_dialog_keeps_what_its_fields_have() {
        let query: Vec<(String, String)> = [("release", "2099-01"), ("dialog", "patches"), ("name", "a b"), ("stamp", "0"), ("other", "x")].map(|(key, value)| (key.into(), value.into())).into();
        assert_eq!(tool_href("2099-01", &query, ""), "#/security?release=2099-01&name=a+b&stamp=0");
        assert_eq!(tool_href("2099-01", &query, "email"), "#/security?release=2099-01&dialog=email&name=a+b&stamp=0");
        assert_eq!(tool_href("2099-01", &[], ""), releases::href_of("2099-01"));
    }

    #[test]
    fn what_is_not_complete_is_asked_for_in_the_dialog_and_never_by_the_address() {
        use crate::branches::{Branches, tests as made};
        use crate::inputs::tests::at_minute;
        use crusti_sdk::data::{Given, give};
        at_minute("2099-01-10T00:00");
        let found = made::releases();
        give(RELEASES.0, "", Given::Loaded(serde_json::to_string(&found).unwrap()));
        give(BRANCHES.0, "", Given::Loaded(serde_json::to_string(&Branches::of_forge(&found, made::fetched(), "2099-01-10T00:00:00Z").unwrap()).unwrap()));
        give(ADVISORIES.0, "", Given::Loaded(serde_json::json!({"schema": 1, "generated": "2099-01-10T00:00:00Z", "unpublished": true, "advisories": [{"id": found.releases[0].advisories[0].ghsa}]}).to_string()));
        for kind in [PATCHES.0, LINKED.0, LABELS] {
            give(kind, "", Given::Missing);
        }
        let shown = |query: &[(&str, &str)], asked: Option<&str>| format!("{:?}", page(&Page { asked: asked.map(String::from), ..of(query) }).unwrap());
        let open = [("release", "next"), ("dialog", "email")];
        let typed = [open[0], open[1], ("anyway", "1"), ("asked", "anyway")];
        let (asks, ready) = (format!("{:?}", patchset::ask("Generate email anyway")), "text: \"Download as .eml\"");
        let asks = asks.trim_start_matches('[').trim_end_matches(']');
        for query in [&open[..], &typed[..]] {
            let first = shown(query, None);
            assert!(first.contains(asks) && !first.contains(ready), "{query:?}: {first}");
        }
        let then = shown(&open, Some(patchset::ANYWAY));
        assert!(then.contains(ready) && !then.contains(asks), "{then}");
        // The button has nowhere to go, so a press of it leaves the address as it is.
        assert!(asks.contains("href: None") && asks.contains("asks: Some(\"anyway\")"), "{asks}");
        // No link on the page says it.
        assert!(!then.contains("anyway"), "{then}");
    }

    #[test]
    fn each_page_is_under_its_list_in_the_crumbs() {
        let names = |of: &Page| crumbs(of).unwrap().into_iter().map(|(name, _)| name).collect::<Vec<_>>();
        assert_eq!(names(&of(&[])), ["security", "advisories"]);
        assert_eq!(names(&of(&[("state", "all")])), ["security", "advisories"]);
        let crumbs = crumbs(&of(&[("advisory", "GHSA-a")])).unwrap();
        assert_eq!(crumbs[1..], [("advisories".to_string(), Some("#/security".to_string())), ("GHSA-a".to_string(), None)]);
        assert_eq!(names(&of(&[("view", "calendar")])), ["security", "calendar"]);
        assert_eq!(names(&of(&[("view", "releases")])), ["security", "releases"]);
        assert_eq!(super::crumbs(&of(&[("release", "2099-01")])).unwrap()[1], ("releases".to_string(), Some("#/security?view=releases".to_string())));
        assert_eq!(names(&of(&[("release", "2099-01")])), ["security", "releases", "2099-01"]);
        assert_eq!(names(&of(&[("release", "2099-01"), ("view", "patches")])), ["security", "releases", "2099-01", "patches"]);
        // The patches have two names.
        for view in ["patches", "branches"] {
            assert_eq!(names(&of(&[("view", view)])), ["security", "patches"]);
            assert_eq!(title(&of(&[("view", view)])), "Security / Patches");
        }
        assert_eq!(names(&of(&[("branch", "fixes/main")])), ["security", "patches", "fixes/main"]);
        assert_eq!(title(&of(&[])), "Security / Advisories");
        assert_eq!(title(&of(&[("view", "releases")])), "Security / Release");
        assert_eq!(title(&of(&[("view", "calendar")])), "Security / Calendar");
        assert_eq!(title(&of(&[("release", "2099-01"), ("view", "patches")])), "Security / Release / 2099-01");
        assert!(matches!(titled(&of(&[("branch", "fixes/main")])), Node::Title { literal: Some(name), .. } if name == "fixes/main"));
    }

    #[test]
    fn every_page_made_from_the_releases_says_which_file_is_old_and_waits_for_those_loading() {
        use crate::branches::{Branches, tests as made};
        use crate::inputs::tests::at_minute;
        use crusti_sdk::data::{Given, give};
        let mut found = made::releases();
        let time = |day: &str| day.to_string() + "T00:00:00Z";
        let shown = |query: &[(&str, &str)]| format!("{:?}", page(&of(query)).unwrap());
        let mut load = |releases: &str, branches: &str| {
            found.generated = time(releases);
            give(RELEASES.0, "", Given::Loaded(serde_json::to_string(&found).unwrap()));
            give(BRANCHES.0, "", Given::Loaded(serde_json::to_string(&Branches::of_forge(&found, made::fetched(), &time(branches)).unwrap()).unwrap()));
            for kind in [ADVISORIES.0, PATCHES.0, LINKED.0, LABELS] {
                give(kind, "", Given::Missing);
            }
        };
        let pages: [&[(&str, &str)]; 5] = [&[("view", "releases")], &[("release", "next")], &[("view", "patches")], &[("branch", "fixes/main")], &[("advisory", "GHSA-aaaa-aaaa-aaaa")]];
        at_minute("2099-01-10T00:00");
        load("2099-01-10", "2099-01-10");
        for of in pages {
            let page = shown(of);
            assert!(!page.contains("out of date") && page.contains("Table("), "{of:?}: {page}");
        }
        load("2099-01-01", "2099-01-02");
        for of in pages {
            let page = shown(of);
            assert!(page.contains("security/releases.json was last collected 9 days ago, at 2099-01-01 00:00 UTC") && page.contains("security/branches.json was last collected 8 days ago, at 2099-01-02 00:00 UTC"), "{of:?}: {page}");
        }
        let calendar: &[(&str, &str)] = &[("view", "calendar")];
        assert!(shown(calendar).contains("The releases may be out of date"));
        // Without the releases, each says that they are not known, and why.
        for (given, why) in [(Given::Failed, "The releases are missing from this page: security/releases.json could not be fetched or read."), (Given::Missing, "The releases are missing from this page: this site has no list of releases (security/releases.json)."), (Given::Loading, "Fetching(\"the releases\")")] {
            give(RELEASES.0, "", given);
            for of in pages.into_iter().chain([calendar]) {
                let page = shown(of);
                assert!(page.contains(why) && !page.contains("\"pending\"") && (of[0].0 == "advisory" || !page.contains("Table(")), "{of:?}: {page}");
            }
        }
        // What is made from several files waits for each of them.
        for kind in [BRANCHES.0, PATCHES.0, ADVISORIES.0, LABELS] {
            load("2099-01-10", "2099-01-10");
            give(kind, "", Given::Loading);
            for of in pages {
                let page = shown(of);
                assert!(page.contains(&format!("{:?}", waiting())), "{kind} {of:?}: {page}");
                assert!(of[0].0 == "advisory" || !page.contains("Table("), "{kind} {of:?}: {page}");
            }
        }
        // Those that show what is on the branches say why their patches are not known.
        load("2099-01-10", "2099-01-10");
        for of in &pages[1..] {
            assert!(shown(of).contains("this site has no list of patches (security/patches.json)."), "{of:?}");
        }
        // A release's page says why what names the advisories that it lists is not known.
        load("2099-01-10", "2099-01-10");
        assert!(!shown(&[("release", "next")]).contains("security/linked.json"));
        found.releases[0].dropped.push(releases::Dropped { ghsa: "GHSA-zzzz-zzzz-zzzz".into(), ..Default::default() });
        give(RELEASES.0, "", Given::Loaded(serde_json::to_string(&found).unwrap()));
        assert!(shown(&[("release", "next")]).contains("this site has no list of issues and pull requests (security/linked.json)."));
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
        let labels = || Given::Loaded(r#"{"schema": 1, "generated": "2099-02-02T10:20:30Z", "given": []}"#.into());
        give(ADVISORIES.0, "", Given::Loaded(r#"{"schema": 1, "generated": "2099-02-02T10:20:30Z", "unpublished": true}"#.into()));
        for kind in [LINKED.0, LABELS] {
            give(kind, "", if kind == LABELS { labels() } else { file() });
        }
        assert!(both("2099-02-03").iter().all(|page| !page.contains("missing from this page") && page.contains("advisories 2099-02-02 10:20 UTC")), "{:?}", both("2099-02-03"));
        assert!(both("2099-02-09").iter().all(|page| page.contains("collected 6 days ago")));
        for (kind, what) in [(LINKED.0, "linked"), (LABELS, "labels"), (ADVISORIES.0, "advisories")] {
            give(kind, "", Given::Failed);
            assert!(both("2099-02-03").iter().all(|page| page.contains(&format!("{what}.json could not be fetched or read."))), "{what}: {:?}", both("2099-02-03"));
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
        same("2099-02-04T10:21", "security/advisories.json was last collected 2 days ago, at 2099-02-02 10:20 UTC");
        same("2099-02-02T10:00", "security/advisories.json says that it was collected at 2099-02-02 10:20 UTC");
        at_minute("2099-02-02T10:30");
        assert!(format!("{:?}", header()).contains("only published ones are known here\""), "{:?}", header());
        give_as(ADVISORIES.0, "", file(), true);
        same("2099-02-02T10:30", "a newer security/advisories.json could not be fetched");
        give(ADVISORIES.0, "", Given::Loaded(r#"{"schema": 1}"#.into()));
        same("2099-02-02T10:30", "security/advisories.json does not say when it was collected");
    }
}
