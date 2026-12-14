//! The issues and pull requests in a repository that are about an advisory. An item counts when
//! its description names the advisory's GHSA id, or its CVE id once it has one. That is the only
//! way an issue or pull request is tied to an advisory.
//!
//! `security linked --repo <owner>/<name> [--forge https://<host>] --unpublished` reads the
//! repository's issues and pull requests from the forge's list (`GET
//! /repos/{owner}/{name}/issues`). The input is one array, or one array per page in sequence. The
//! command writes the file the plugin reads (`Linked`). It keeps each item's number, title, kind
//! and state, never its description.
//!
//! One that belongs to another repository, by its links, fails the command.
//!
//! Issues and pull requests of a private repository are private too. Serve the file only where
//! nobody else can read it, like a file of unpublished advisories.

use super::{Advisory, is_cve, is_ghsa, is_repo, place, plain};
use crusti_sdk::model::{Files, Kind, Named};
use crusti_sdk::view::{Cell, Head, Link, Marked, Node, State as Going, Table, TableLook, View};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The data kind for the file that holds all the linked issues and pull requests.
pub const LINKED: Kind = Kind("security/linked");
/// The file's location under the site's data.
pub const LINKED_FILES: Files = Files { at: "security/linked", named: Named::One };

/// The file's schema version. It changes when the file's format changes.
pub const SCHEMA: u32 = 1;

/// The maximum number of characters kept from a title.
const TITLE: usize = 200;

/// The file the plugin reads.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Linked {
    pub schema: u32,
    /// Whether the file has what is under embargo, which it always does.
    pub unpublished: bool,
    /// When the file was made.
    pub generated: String,
    pub forge: String,
    pub repo: String,
    /// The issues and pull requests that name each GHSA or CVE id, keyed by it, newest first.
    pub links: BTreeMap<String, Vec<Item>>,
}

/// An issue or pull request.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub number: u64,
    pub title: String,
    pub pull: bool,
    pub state: State,
    pub draft: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Open,
    Closed,
    Merged,
}

impl Item {
    /// Its state in a word, and its colour.
    pub fn said(&self) -> (&'static str, Going) {
        match self.state {
            State::Open if self.draft => ("draft", Going::Quiet),
            State::Open => ("open", Going::Warn),
            State::Merged => ("merged", Going::Good),
            State::Closed => ("closed", Going::Quiet),
        }
    }
}

/// An issue or pull request from the forge's list. Only the fields used are declared.
#[derive(Debug, Deserialize)]
struct Fetched {
    number: u64,
    html_url: Option<String>,
    url: Option<String>,
    title: Option<String>,
    state: String,
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    pull_request: Option<FetchedPull>,
}

#[derive(Debug, Deserialize)]
struct FetchedPull {
    merged_at: Option<String>,
}

/// The GHSA and CVE ids a text names, alone or in a link, without duplicates. They are taken in
/// any case, and kept as the forge writes them.
pub(crate) fn ids_in(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let text = text.to_ascii_uppercase();
    let word = |at: usize| text[..at].chars().next_back().is_none_or(|c| !c.is_ascii_alphanumeric());
    for (at, _) in text.match_indices("GHSA-") {
        let Some(id) = text.get(at..at + 19) else { continue };
        let id = format!("GHSA-{}", id[5..].to_ascii_lowercase());
        let ends = text[at + 19..].chars().next().is_none_or(|c| !c.is_ascii_alphanumeric());
        if word(at) && ends && is_ghsa(&id) && !found.contains(&id) {
            found.push(id);
        }
    }
    for (at, _) in text.match_indices("CVE-") {
        let tail = &text[at..];
        let end = tail.char_indices().skip(4).find(|(_, c)| !(c.is_ascii_digit() || *c == '-')).map_or(tail.len(), |(end, _)| end);
        let id = tail[..end].trim_end_matches('-').to_string();
        if word(at) && is_cve(&id) && !found.contains(&id) {
            found.push(id);
        }
    }
    found
}

impl Linked {
    /// Parses the forge's list of issues and pull requests. The input is one array, or one array
    /// per page in sequence.
    pub fn of_forge(text: &str, forge: &str, repo: &str, now: &str) -> Result<Linked, String> {
        if !is_repo(repo) {
            return Err(format!("not a repository: {repo}"));
        }
        // Where the links of an issue or pull request of the repository lead: on the forge, and
        // on its API, which is on a host of its own.
        let (page, api) = (format!("{forge}/{repo}/"), format!("/repos/{repo}/issues/"));
        let ours = |fetched: &Fetched| {
            let number = fetched.number;
            let path = |url: &str| url.strip_prefix("https://").and_then(|rest| rest.find('/').map(|at| rest[at..].to_string()));
            fetched.html_url.as_deref().is_none_or(|url| ["issues", "pull"].iter().any(|kind| url == format!("{page}{kind}/{number}")))
                && fetched.url.as_deref().is_none_or(|url| path(url).is_some_and(|path| path == format!("{api}{number}") || path == format!("/api/v3{api}{number}")))
        };
        let mut links: BTreeMap<String, Vec<Item>> = BTreeMap::new();
        let mut pages = 0;
        for page in serde_json::Deserializer::from_str(text).into_iter::<Vec<Fetched>>() {
            pages += 1;
            for fetched in page.map_err(|problem| format!("the input is not a list of issues: {}", place(&problem)))? {
                if !ours(&fetched) {
                    return Err(format!("#{} does not belong to {repo}: its link points to another repository or forge", fetched.number));
                }
                let state = match (fetched.state.as_str(), &fetched.pull_request) {
                    ("open", _) => State::Open,
                    ("closed", Some(FetchedPull { merged_at: Some(_) })) => State::Merged,
                    ("closed", _) => State::Closed,
                    _ => return Err(format!("#{} has an unknown state", fetched.number)),
                };
                let item = Item { number: fetched.number, title: plain(fetched.title.as_deref(), TITLE), pull: fetched.pull_request.is_some(), state, draft: fetched.draft };
                for id in ids_in(fetched.body.as_deref().unwrap_or_default()) {
                    let items = links.entry(id).or_default();
                    if !items.iter().any(|seen| seen.number == item.number) {
                        items.push(item.clone());
                    }
                }
            }
        }
        // Empty input is what a failed fetch gives.
        if pages == 0 {
            return Err("the input is empty: a repository with no issues gives an empty list".into());
        }
        for items in links.values_mut() {
            items.sort_by_key(|item| std::cmp::Reverse(item.number));
        }
        Ok(Linked { schema: SCHEMA, unpublished: true, generated: now.to_string(), forge: forge.to_string(), repo: repo.to_string(), links })
    }

    /// The issues and pull requests about an advisory: those naming its GHSA id or its CVE id,
    /// newest first.
    pub fn about(&self, ghsa: &str, cve: Option<&str>) -> Vec<&Item> {
        let mut items: Vec<&Item> = Vec::new();
        for id in std::iter::once(ghsa).chain(cve) {
            for item in self.links.get(id).into_iter().flatten() {
                if !items.iter().any(|seen| seen.number == item.number) {
                    items.push(item);
                }
            }
        }
        items.sort_by_key(|item| std::cmp::Reverse(item.number));
        items
    }

    /// How many pull requests that name an advisory are merged, open, in draft or closed, in
    /// words. It is not known what any of them does.
    pub fn pulls(&self, advisory: &Advisory) -> String {
        let about = self.about(&advisory.id, advisory.cve.as_deref());
        let count = |state: &str| Some(about.iter().filter(|item| item.pull && item.said().0 == state).count()).filter(|count| *count > 0).map(|count| format!("{count} {state}"));
        let counts: Vec<String> = ["merged", "open", "draft", "closed"].into_iter().filter_map(count).collect();
        if counts.is_empty() { "none".into() } else { counts.join(", ") }
    }

    /// The link to an issue or pull request. Which repository it is in is said on hover.
    pub fn link(&self, item: &Item) -> Link {
        let (path, mark) = if item.pull { ("pull", Marked::Pull) } else { ("issues", Marked::Issue) };
        Link { href: Some(format!("{}/{}/{path}/{}", self.forge, self.repo, item.number)), text: format!("#{}", item.number), title: Some(format!("{}#{}", self.repo, item.number)), mark: Some(mark), ..Link::default() }
    }
}

/// A table of the issues and pull requests about an advisory, or `None` if there are none.
pub fn of(linked: &Linked, ghsa: &str, cve: Option<&str>) -> Option<Table> {
    let items = Some(linked.about(ghsa, cve)).filter(|items| !items.is_empty())?;
    let rows = items
        .iter()
        .map(|item| {
            let (text, going) = item.said();
            vec![Cell::Of(vec![Node::Link(linked.link(item))]), Cell::Of(vec![Node::Text(item.title.clone())]), Cell::Of(vec![Node::Said { text: text.into(), title: None, state: going }])]
        })
        .collect();
    Some(Table { look: TableLook::Plain, name: "linked".into(), head: ["", "Title", "State"].into_iter().map(Head::text).collect(), rows, ..Table::default() })
}

/// The note shown instead of the table when nothing links to an advisory.
pub fn none() -> View {
    vec![Node::note("No issue or pull request names this advisory.")]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PAGE: &str = "https://forge.example/acme/widget/security/advisories/";

    #[test]
    fn what_links_to_an_advisory_is_of_it() {
        let first = json!([
            {"number": 3, "title": "Fix it", "state": "closed", "body": format!("Fixes {PAGE}GHSA-aaaa-aaaa-aaaa and again {PAGE}GHSA-aaaa-aaaa-aaaa"), "pull_request": {"merged_at": "2099-01-01T00:00:00Z"}, "user": {"login": "someone"}},
            {"number": 4, "title": "Report", "state": "open", "body": format!("See {PAGE}GHSA-aaaa-aaaa-aaaa, and {PAGE}GHSA-bbbb-bbbb-bbbb.")},
            {"number": 5, "title": "Named", "state": "open", "body": "GHSA-AAAA-AAAA-AAAA, named, not linked, and CVE-2099-1234."},
            {"number": 8, "title": "Nothing", "state": "open", "body": "xGHSA-aaaa-aaaa-aaaa GHSA-aaaa-aaaa-aaaab CVE-99-1"},
            {"number": 6, "title": "No body", "state": "closed", "body": null, "pull_request": {"merged_at": null}},
        ]);
        let second = json!([{"number": 7, "title": "Draft", "state": "open", "draft": true, "body": format!("{PAGE}GHSA-bbbb-bbbb-bbbb"), "pull_request": {"merged_at": null}}]);
        let linked = Linked::of_forge(&format!("{first}\n{second}"), "https://forge.example", "acme/widget", "now").unwrap();
        let numbers = |id: &str| linked.links[id].iter().map(|item| item.number).collect::<Vec<_>>();
        assert_eq!((numbers("GHSA-aaaa-aaaa-aaaa"), numbers("GHSA-bbbb-bbbb-bbbb"), numbers("CVE-2099-1234")), (vec![5, 4, 3], vec![7, 4], vec![5]));
        // Pull requests are counted by their state, apart from issues, by either id.
        let named = |id: &str, cve: Option<&str>| Advisory { id: id.into(), cve: cve.map(String::from), ..Advisory::default() };
        assert_eq!(linked.pulls(&named("GHSA-zzzz-zzzz-zzzz", None)), "none");
        let given = |number: u32, state: &str, pull: serde_json::Value| json!({"number": number, "state": state, "body": "cve-2099-1234", "pull_request": pull});
        let given = json!([given(9, "closed", json!({"merged_at": null})), given(10, "closed", json!({"merged_at": "2099-01-01T00:00:00Z"})), given(11, "open", json!({"merged_at": null})), given(12, "closed", json!(null))]);
        let counted = Linked::of_forge(&given.to_string(), "https://forge.example", "acme/widget", "now").unwrap();
        assert_eq!(counted.pulls(&named("GHSA-zzzz-zzzz-zzzz", Some("CVE-2099-1234"))), "1 merged, 1 open, 1 closed");
        // Empty input is what a failed fetch gives. No issues is an empty list.
        let read = |text: &str| Linked::of_forge(text, "https://forge.example", "acme/widget", "now");
        assert!(read(" \n").unwrap_err().starts_with("the input is empty") && read("[]").unwrap().links.is_empty());
        assert_eq!(linked.links.len(), 3);
        // An advisory's items are those naming its GHSA id or its CVE id, each once.
        let about = |ghsa: &str, cve: Option<&str>| linked.about(ghsa, cve).iter().map(|item| item.number).collect::<Vec<_>>();
        assert_eq!((about("GHSA-bbbb-bbbb-bbbb", Some("CVE-2099-1234")), about("GHSA-aaaa-aaaa-aaaa", Some("CVE-2099-1234"))), (vec![7, 5, 4], vec![5, 4, 3]));
        let fix = &linked.links["GHSA-aaaa-aaaa-aaaa"][2];
        assert_eq!((fix.pull, fix.state, fix.title.as_str()), (true, State::Merged, "Fix it"));
        // No description text is kept.
        assert!(!serde_json::to_string(&linked).unwrap().contains("See "));
        // Each row shows the item's state and links to the item on the forge.
        let table = format!("{:?}", of(&linked, "GHSA-bbbb-bbbb-bbbb", None).unwrap().rows);
        assert!(table.contains("acme/widget/pull/7") && table.contains("acme/widget/issues/4") && table.contains("\"draft\"") && table.contains("text: \"#7\""), "{table}");
        // Which repository they are in is said on hover only.
        assert!(table.contains("title: Some(\"acme/widget#7\")") && !table.contains("text: \"acme"), "{table}");
        assert!(of(&linked, "GHSA-cccc-cccc-cccc", None).is_none());
        assert!(Linked::of_forge("{}", "https://forge.example", "acme/widget", "now").is_err());
        assert!(Linked::of_forge("[]", "https://forge.example", "nope", "now").is_err());
    }

    #[test]
    fn what_is_of_another_repository_fails() {
        let of = |html_url: &str, url: &str| Linked::of_forge(&json!([{"number": 3, "state": "open", "html_url": html_url, "url": url}]).to_string(), "https://forge.example", "acme/widget", "now").map(|_| ());
        let (page, api) = ("https://forge.example/acme/widget/issues/3", "https://api.forge.example/repos/acme/widget/issues/3");
        for good in [page, "https://forge.example/acme/widget/pull/3"] {
            assert_eq!(of(good, api), Ok(()), "{good}");
        }
        assert_eq!(of(page, "https://forge.example/api/v3/repos/acme/widget/issues/3"), Ok(()));
        for (html_url, url) in [
            ("https://forge.example/acme/other/issues/3", api),
            ("https://elsewhere.example/acme/widget/issues/3", api),
            ("https://forge.example/acme/widget/issues/4", api),
            (page, "https://api.forge.example/repos/acme/other/issues/3"),
            (page, "https://api.forge.example/x/repos/acme/widget/issues/3"),
        ] {
            let problem = of(html_url, url).unwrap_err();
            assert_eq!(problem, "#3 does not belong to acme/widget: its link points to another repository or forge");
        }
    }
}
