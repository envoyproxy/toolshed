//! The plugin's pages: the bazel modules, and where the CVEs will be, and the badge in the
//! header. They are laid out as the security plugin's advisories are: the tabs of the section,
//! its title, a table of what there is, the filters, and the list a page at a time.

use super::{BAZEL, Bazel, Module, SCHEMA};
use crusti_sdk::data::{self, Fetched};
use crusti_sdk::model::{day_number, seconds_of, when};
use crusti_sdk::route::{self, Claim};
use crusti_sdk::text;
use crusti_sdk::view::{About, Cell, Control, Head, Icon, Link, Node, State, Tab, Table, TableLook, View};
use std::rc::Rc;

/// The plugin's section of the site, `#/deps`.
pub const CLAIM: Claim = Claim { name: "deps", rest: false };

/// What the list of modules is sorted and paged by in the page's address.
const SIFT: &str = "deps/bazel";
/// The state of a module whose pins disagree, as the address says it.
const MISMATCH: &str = "mismatch";
/// The most of a search that is kept.
const SHORT: usize = 120;

/// The pages of the section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Dependencies,
    Cves,
}

impl Section {
    /// The page the address asks for: the dependencies, unless it asks for the CVEs.
    pub fn asked(query: &[(String, String)]) -> Section {
        match query.iter().find(|(name, _)| name == "view").map(|(_, view)| view.as_str()) {
            Some("cves") => Section::Cves,
            _ => Section::Dependencies,
        }
    }

    pub fn href(self) -> String {
        let section = CLAIM.href("").unwrap_or_default();
        match self {
            Section::Dependencies => section,
            Section::Cves => route::with_query(&section, &[("view", "cves".into())]),
        }
    }

    /// The page's title.
    pub fn title(self) -> &'static str {
        match self {
            Section::Dependencies => "Deps / Dependencies",
            Section::Cves => "Deps / CVEs",
        }
    }

    /// The page as a step of the crumbs.
    pub fn crumb(self) -> &'static str {
        match self {
            Section::Dependencies => "dependencies",
            Section::Cves => "CVEs",
        }
    }

    pub fn called(self) -> &'static str {
        match self {
            Section::Dependencies => "Dependencies",
            Section::Cves => "CVEs",
        }
    }
}

/// What the list of modules is filtered by, from the page's address: whether only those whose
/// pins disagree (`state=mismatch`), a category (`category`), and a search (`q`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    pub mismatched: bool,
    pub category: String,
    pub query: String,
}

impl Asked {
    /// Reads the filters from the page's address. Unknown values fall back to the default. If a
    /// name appears twice, the first value wins.
    pub fn of(query: &[(String, String)]) -> Asked {
        let value = |name: &str| query.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str()).unwrap_or_default();
        Asked { mismatched: value("state") == MISMATCH, category: value("category").to_string(), query: text::plain(Some(value("q")), SHORT) }
    }

    fn pairs(&self) -> Vec<(&'static str, String)> {
        vec![("state", if self.mismatched { MISMATCH.into() } else { String::new() }), ("category", self.category.clone()), ("q", self.query.clone())]
    }

    /// The link to the list with these filters, on its first page: the address has only them.
    pub fn href(&self) -> String {
        route::with_query(&Section::Dependencies.href(), &self.pairs())
    }

    /// Whether a module is listed: a search finds it if each of its words is in the module's
    /// name or its project's, in any case.
    pub fn lists(&self, module: &Module) -> bool {
        let listed = module.listed.as_ref();
        let named = format!("{} {}", module.name, listed.map(|listed| listed.project.as_str()).unwrap_or_default()).to_lowercase();
        (!self.mismatched || module.mismatch().is_some())
            && (self.category.is_empty() || listed.is_some_and(|listed| listed.categories.contains(&self.category)))
            && self.query.to_lowercase().split_whitespace().all(|word| named.contains(word))
    }

    pub fn listed<'a>(&self, bazel: &'a Bazel) -> Vec<&'a Module> {
        bazel.modules.iter().filter(|module| self.lists(module)).collect()
    }
}

/// The categories the list of dependencies gives the modules, in order.
fn categories(bazel: &Bazel) -> Vec<String> {
    let mut categories: Vec<String> = bazel.modules.iter().filter_map(|module| module.listed.as_ref()).flat_map(|listed| listed.categories.iter().cloned()).collect();
    categories.sort();
    categories.dedup();
    categories
}

/// The bazel modules file, or what to say in its place.
pub fn bazel() -> Result<Rc<Bazel>, Box<Node>> {
    match data::fetched::<Bazel>(BAZEL.0, "") {
        Fetched::Loaded(bazel) if bazel.schema == SCHEMA => Ok(bazel),
        Fetched::Loaded(bazel) => Err(Box::new(Node::problem(format!(
            "The bazel modules (deps/bazel.json) have version {} of their format, which this page cannot read. The site and the job that makes the file have to use the same version of the deps plugin.",
            bazel.schema
        )))),
        Fetched::Loading => Err(Box::new(Node::Fetching("the bazel modules".into()))),
        Fetched::Missing => Err(Box::new(Node::note("This site has no list of bazel modules (deps/bazel.json). The job that builds the site has to collect it, with `crusti-deps bazel`."))),
        Fetched::Unreadable | Fetched::Failed => Err(Box::new(Node::problem("The bazel modules (deps/bazel.json) could not be fetched or read. Reload the page. If this stays, the next rebuild of the site may fix it."))),
    }
}

/// The page: the tabs of the section, its title, and what it shows. `today` is `YYYY-MM-DD`.
pub fn page(section: Section, query: &[(String, String)], today: &str) -> View {
    let tabs = [Section::Dependencies, Section::Cves].map(|each| Tab { text: each.called().into(), href: each.href(), current: each == section, ..Tab::default() });
    let mut page = vec![Node::Tabs(tabs.to_vec()), Node::Title { text: section.title().into(), code: false, literal: None }];
    match section {
        Section::Cves => page.push(Node::note("The CVEs of each branch's dependencies are not collected yet.")),
        Section::Dependencies => match bazel() {
            Ok(bazel) => page.extend(modules(&bazel, &Asked::of(query), today)),
            Err(said) => page.push(*said),
        },
    }
    page
}

/// The modules: what there is, the filters, and the list of those they leave.
pub fn modules(bazel: &Bazel, asked: &Asked, today: &str) -> View {
    // A category the modules do not have is not asked for.
    let asked = &Asked { category: if categories(bazel).contains(&asked.category) { asked.category.clone() } else { String::new() }, ..asked.clone() };
    let listed = asked.listed(bazel);
    let mut view = vec![facts(bazel), filters(bazel, asked)];
    if !asked.query.is_empty() {
        let cleared = Asked { query: String::new(), ..asked.clone() };
        let said = vec![Node::Muted(format!("Matching “{}”. ", asked.query)), Node::Link(Link { href: Some(cleared.href()), text: "Show all".into(), ..Link::default() })];
        view.push(Node::Section { name: "matching".into(), of: said });
    }
    view.push(Node::Table(table(bazel, &listed, today)));
    view
}

/// What there is, as a table: how many modules, how many of them have pins that disagree, how
/// many the list of dependencies has, the files they are from, and when they were collected.
/// The counts of modules link to the list of them.
fn facts(bazel: &Bazel) -> Node {
    let row = |name: &str, view: View| vec![Cell::Head(vec![Node::Text(name.into())]), Cell::Of(view)];
    let count = |asked: Asked| match asked.listed(bazel).len() {
        0 => Node::Muted("none".into()),
        count => Node::Link(Link { href: Some(asked.href()), text: count.to_string(), ..Link::default() }),
    };
    let listed = bazel.modules.iter().filter(|module| module.listed.is_some()).count();
    let files = Node::Said { text: bazel.files.len().to_string(), title: Some(bazel.files.join(", ")), state: State::Quiet };
    let collected = if seconds_of(&bazel.collected).is_some() { format!("{} UTC", when(&bazel.collected)) } else { "at a time that is not known".into() };
    let rows = vec![
        row("Modules", vec![count(Asked::default())]),
        row("Pins disagree", vec![count(Asked { mismatched: true, ..Asked::default() })]),
        row("Listed in deps.yaml", vec![Node::Text(listed.to_string())]),
        row("MODULE.bazel files", vec![files]),
        row("Collected", vec![Node::Muted(collected)]),
    ];
    Node::Table(Table { look: TableLook::Plain, name: "facts".into(), head: vec![Head::text(""), Head::text("")], rows, ..Table::default() })
}

/// The filters above the list: the state and the category to show, and a search. Each keeps
/// its value in the page's address. Each option counts what it would list with the other
/// filters as they are; the default of each menu does not, as the list says how many it has.
fn filters(bazel: &Bazel, asked: &Asked) -> Node {
    let option = |value: &str, text: &str, with: Asked| (value.to_string(), format!("{text} ({})", with.listed(bazel).len()));
    let states = vec![(String::new(), "Any state".to_string()), option(MISMATCH, "Pins disagree", Asked { mismatched: true, ..asked.clone() })];
    let mut categories = vec![(String::new(), "Any category".to_string())];
    categories.extend(self::categories(bazel).iter().map(|category| option(category, category, Asked { category: category.clone(), ..asked.clone() })));
    let controls = vec![
        Control::Choice { label: "State".into(), options: states, chosen: if asked.mismatched { MISMATCH.into() } else { String::new() }, act: None, param: Some("state".into()) },
        Control::Choice { label: "Category".into(), options: categories, chosen: asked.category.clone(), act: None, param: Some("category".into()) },
        Control::Text { label: "Search".into(), value: asked.query.clone(), placeholder: "module or project".into(), act: None, param: Some("q".into()), icon: Some(Icon::search()) },
    ];
    Node::Filters { controls, query: String::new() }
}

/// The list of modules, a page at a time: which version each file pins, what it is, when the
/// list of dependencies says it was released and how long ago that is, and whether its pins
/// disagree.
fn table(bazel: &Bazel, listed: &[&Module], today: &str) -> Table {
    let head = ["Module", "Category", "Pinned", "Listed release", "Age", "State", "Pinned by"];
    let mut head: Vec<Head> = head.iter().map(|text| Head { name: text.to_lowercase().replace(' ', "-"), sort: true, ..Head::text(text) }).collect();
    // The list has a date for each module, not for each version, so it may be of a version
    // other than the one pinned, if the list was not updated with the pin.
    let other = "The file has no version, so the date may be of another version than the one pinned.";
    head[3].title = Some(format!("The release_date bazel/deps.yaml gives the module. {other}"));
    head[4].title = Some(format!("How long ago the listed release was. {other}"));
    head[4].number = true;
    head[6].sort = false;
    let rows = listed.iter().map(|module| row(module, today)).collect::<Vec<_>>();
    Table {
        look: TableLook::Wide,
        name: "deps".into(),
        head,
        about: rows.iter().map(|(_, about)| about.clone()).collect(),
        rows: rows.into_iter().map(|(cells, _)| cells).collect(),
        empty: Some(if bazel.modules.is_empty() { "No bazel modules were found." } else { "No bazel modules match these filters." }.into()),
        paged: Some(SIFT.into()),
        sift: Some(SIFT.into()),
        order: Some("module".into()),
        ..Table::default()
    }
}

/// A module's row, and what it is sorted by.
fn row(module: &Module, today: &str) -> (Vec<Cell>, About) {
    let listed = module.listed.clone().unwrap_or_default();
    let pinned = module.pinned();
    let versions = if pinned.is_empty() { "?".to_string() } else { pinned.join(", ") };
    // The list has one date of each module, so it is shown only of a module pinned to one
    // version, and no other that is not known.
    let released = if pinned.len() == 1 && module.versions().len() == 1 { listed.released.clone() } else { String::new() };
    let days = day_number(today).zip(day_number(&released)).map(|(today, released)| today - released).filter(|days| *days >= 0);
    let mismatch = module.mismatch();
    let state = match &mismatch {
        Some(why) => vec![Node::Said { text: "Pins disagree".into(), title: Some(why.clone()), state: State::Bad }],
        None => Vec::new(),
    };
    let by = module.pins.iter().map(|pin| if pin.dev { format!("{} (dev)", pin.file) } else { pin.file.clone() }).collect::<Vec<_>>().join(", ");
    let name = match listed.url.as_str() {
        url if url.starts_with("https://") => vec![Node::Link(Link { href: Some(url.into()), text: module.name.clone(), title: (!listed.project.is_empty()).then(|| listed.project.clone()), ..Link::default() })],
        _ => vec![Node::Text(module.name.clone())],
    };
    let cells = vec![
        Cell::Head(name),
        Cell::Of(vec![Node::Muted(listed.categories.join(", "))]),
        Cell::Of(vec![Node::Text(versions.clone())]),
        Cell::Of(vec![Node::Muted(released.clone())]),
        Cell::Of(vec![Node::Muted(days.map(age).unwrap_or_default())]),
        Cell::Of(state),
        Cell::Of(vec![Node::Muted(by)]),
    ];
    let about = About::new()
        .sort(module.name.as_str())
        .sort(listed.categories.join(", "))
        .sort(versions)
        .sort(released)
        .sort(days.map_or(f64::NAN, |days| days as f64))
        .sort(if mismatch.is_some() { MISMATCH } else { "" })
        .sort("");
    (cells, about)
}

/// How long ago something was, from the days since: in days, then months, then years.
pub fn age(days: i64) -> String {
    if days < 60 {
        format!("{days}d")
    } else if days < 730 {
        format!("{}mo", days / 30)
    } else {
        format!("{}y", days / 365)
    }
}

/// The link to this section in every page header: a box, with how many modules' pins disagree,
/// if any, which it then links to. It has a `?` if the file of modules could not be read.
/// Nothing while it is fetched, or on a site that has none.
pub fn badge() -> View {
    let link = |text: String, title: String, href: String| vec![Node::Link(Link { href: Some(href), text, title: Some(format!("Dependencies: {title}")), icon: Some(Icon::package()), ..Link::default() })];
    let bazel = match data::fetched::<Bazel>(BAZEL.0, "") {
        Fetched::Loaded(bazel) if bazel.schema == SCHEMA => bazel,
        Fetched::Loading | Fetched::Missing => return Vec::new(),
        Fetched::Loaded(_) | Fetched::Unreadable | Fetched::Failed => return link("?".into(), "the bazel modules could not be read".into(), Section::Dependencies.href()),
    };
    let mismatched = Asked { mismatched: true, ..Asked::default() };
    match mismatched.listed(&bazel).len() {
        0 => link(String::new(), format!("the pins of all {} bazel modules agree", bazel.modules.len()), Section::Dependencies.href()),
        1 => link("1".into(), "the pins of 1 bazel module disagree".into(), mismatched.href()),
        count => link(count.to_string(), format!("the pins of {count} bazel modules disagree"), mismatched.href()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Listed, Pin};
    use crusti_sdk::data::{Given, give};

    fn bazel() -> Bazel {
        let pin = |file: &str, version: &str| Pin { file: file.into(), version: Some(version.into()), ..Pin::default() };
        Bazel {
            schema: SCHEMA,
            collected: "2099-01-02T03:04:05Z".into(),
            files: vec!["MODULE.bazel".into(), "mobile/MODULE.bazel".into()],
            modules: vec![
                Module {
                    name: "abseil-cpp".into(),
                    pins: vec![pin("MODULE.bazel", "20260817.0"), pin("mobile/MODULE.bazel", "20260526.0")],
                    listed: Some(Listed { project: "Abseil".into(), url: "https://abseil.io/".into(), released: "2098-12-02".into(), categories: vec!["dataplane_core".into()] }),
                },
                Module { name: "fmt".into(), pins: vec![pin("MODULE.bazel", "12.2.1")], listed: Some(Listed { released: "2097-01-02".into(), ..Listed::default() }) },
                Module { name: "rules_python".into(), pins: vec![Pin { dev: true, ..pin("MODULE.bazel", "1.6.0") }], listed: None },
            ],
        }
    }

    fn query(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect()
    }

    fn table_of(view: &View) -> &Table {
        view.iter().rev().find_map(|node| if let Node::Table(table) = node { Some(table) } else { None }).unwrap()
    }

    #[test]
    fn ages_are_in_days_then_months_then_years() {
        assert_eq!([age(0), age(59), age(60), age(729), age(730)], ["0d", "59d", "2mo", "24mo", "2y"]);
    }

    #[test]
    fn each_module_is_a_row_with_its_pins_and_how_old_they_are() {
        let shown = modules(&bazel(), &Asked::default(), "2099-01-02");
        let table = table_of(&shown);
        assert_eq!((table.paged.as_deref(), table.sift.as_deref()), (Some(SIFT), Some(SIFT)));
        assert_eq!(table.rows.len(), 3);
        let abseil = &table.rows[0];
        assert_eq!(abseil[0], Cell::Head(vec![Node::Link(Link { href: Some("https://abseil.io/".into()), text: "abseil-cpp".into(), title: Some("Abseil".into()), ..Link::default() })]));
        assert_eq!(abseil[2], Cell::Of(vec![Node::Text("20260817.0, 20260526.0".into())]));
        // Two versions, so not when either was released.
        assert_eq!((&abseil[3], &abseil[4]), (&Cell::Of(vec![Node::Muted(String::new())]), &Cell::Of(vec![Node::Muted(String::new())])));
        assert_eq!(abseil[5], Cell::Of(vec![Node::Said { text: "Pins disagree".into(), title: Some("The files pin different versions: 20260817.0, 20260526.0.".into()), state: State::Bad }]));
        assert_eq!(table.rows[1][4], Cell::Of(vec![Node::Muted("2y".into())]));
        assert_eq!(table.rows[1][5], Cell::Of(Vec::new()));
        // A module the list does not have has no link, category or age.
        assert_eq!(table.rows[2][0], Cell::Head(vec![Node::Text("rules_python".into())]));
        assert_eq!(table.rows[2][4], Cell::Of(vec![Node::Muted(String::new())]));
        assert_eq!(table.rows[2][6], Cell::Of(vec![Node::Muted("MODULE.bazel (dev)".into())]));
    }

    #[test]
    fn the_facts_count_the_modules_and_link_to_them() {
        let shown = modules(&bazel(), &Asked::default(), "2099-01-02");
        let Node::Table(facts) = &shown[0] else { panic!("{shown:?}") };
        let named = |name: &str| Cell::Head(vec![Node::Text(name.into())]);
        assert_eq!(facts.rows.iter().map(|row| row[0].clone()).collect::<Vec<_>>(), ["Modules", "Pins disagree", "Listed in deps.yaml", "MODULE.bazel files", "Collected"].map(named));
        let said: Vec<View> = facts.rows.iter().map(|row| if let Cell::Of(view) = &row[1] { view.clone() } else { panic!("{row:?}") }).collect();
        let link = |href: &str, text: &str| vec![Node::Link(Link { href: Some(href.into()), text: text.into(), ..Link::default() })];
        assert_eq!(said[0], link("#/deps", "3"));
        assert_eq!(said[1], link("#/deps?state=mismatch", "1"));
        assert_eq!(said[2], vec![Node::Text("2".into())]);
        assert_eq!(said[3], vec![Node::Said { text: "2".into(), title: Some("MODULE.bazel, mobile/MODULE.bazel".into()), state: State::Quiet }]);
        assert_eq!(said[4], vec![Node::Muted("2099-01-02 03:04 UTC".into())]);
        let agreeing = Bazel { modules: bazel().modules.into_iter().skip(1).collect(), ..bazel() };
        let Node::Table(agree) = super::facts(&agreeing) else { panic!() };
        assert_eq!(agree.rows[1][1], Cell::Of(vec![Node::Muted("none".into())]));
    }

    #[test]
    fn the_filters_keep_what_they_list_in_the_address() {
        let asked = Asked::of(&query(&[("state", "mismatch"), ("category", "dataplane_core"), ("q", "  ABSEIL  ")]));
        assert_eq!(asked, Asked { mismatched: true, category: "dataplane_core".into(), query: "ABSEIL".into() });
        assert_eq!(asked.href(), "#/deps?state=mismatch&category=dataplane_core&q=ABSEIL");
        let shown = modules(&bazel(), &asked, "2099-01-02");
        assert_eq!(table_of(&shown).rows.len(), 1);
        let Node::Filters { controls, .. } = &shown[1] else { panic!("{shown:?}") };
        let Control::Choice { options, chosen, .. } = &controls[1] else { panic!("{controls:?}") };
        assert_eq!((options.as_slice(), chosen.as_str()), ([(String::new(), "Any category".to_string()), ("dataplane_core".into(), "dataplane_core (1)".into())].as_slice(), "dataplane_core"));
        assert!(matches!(&shown[2], Node::Section { name, .. } if name == "matching"));
        let mismatched = modules(&bazel(), &Asked::of(&query(&[("state", "mismatch")])), "2099-01-02");
        assert_eq!(table_of(&mismatched).rows.iter().map(|row| row[0].clone()).collect::<Vec<_>>(), [bazel_row_name("abseil-cpp")]);
        // The search is of the module's name and its project's.
        assert_eq!(table_of(&modules(&bazel(), &Asked { query: "python".into(), ..Asked::default() }, "2099-01-02")).rows.len(), 1);
        assert_eq!(table_of(&modules(&bazel(), &Asked { query: "abseil 2026".into(), ..Asked::default() }, "2099-01-02")).rows.len(), 0);
        // A search keeps only what can be seen, on one line, and no more than is kept.
        let odd = Asked::of(&query(&[("q", &format!(" ab\u{202E}seil\n{} ", "c".repeat(500)))]));
        assert!(odd.query.starts_with("ab seil c") && odd.query.chars().count() == SHORT, "{}", odd.query);
        // A category no module has, or a state that is not known, lists them all.
        let unknown = Asked::of(&query(&[("state", "odd"), ("category", "nothing")]));
        assert_eq!(table_of(&modules(&bazel(), &unknown, "2099-01-02")).rows.len(), 3);
    }

    #[test]
    fn a_search_comes_back_from_its_link_as_it_was() {
        for searched in ["abseil cpp", "a&b", "a+b", "a#b", "a=b?c"] {
            let asked = Asked { query: searched.into(), ..Asked::default() };
            let href = asked.href();
            assert!(!href.contains(".page"), "{href}");
            assert_eq!(Asked::of(&route::query(&href)), asked, "{href}");
        }
    }

    #[test]
    fn each_option_counts_what_it_would_list_with_the_other_filters() {
        let options = |asked: Asked| {
            let shown = modules(&bazel(), &asked, "2099-01-02");
            let Node::Filters { controls, .. } = &shown[1] else { panic!("{shown:?}") };
            let Control::Choice { options, .. } = &controls[0] else { panic!("{controls:?}") };
            options[1].1.clone()
        };
        assert_eq!(options(Asked::default()), "Pins disagree (1)");
        assert_eq!(options(Asked { category: "dataplane_core".into(), ..Asked::default() }), "Pins disagree (1)");
        assert_eq!(options(Asked { query: "fmt".into(), ..Asked::default() }), "Pins disagree (0)");
    }

    #[test]
    fn the_facts_count_all_the_modules_whatever_is_listed() {
        let asked = Asked { mismatched: true, query: "fmt".into(), ..Asked::default() };
        let shown = modules(&bazel(), &asked, "2099-01-02");
        let table = table_of(&shown);
        assert!(table.rows.is_empty());
        assert_eq!(table.empty.as_deref(), Some("No bazel modules match these filters."));
        let Node::Table(facts) = &shown[0] else { panic!("{shown:?}") };
        let link = |href: &str, text: &str| Cell::Of(vec![Node::Link(Link { href: Some(href.into()), text: text.into(), ..Link::default() })]);
        assert_eq!((&facts.rows[0][1], &facts.rows[1][1]), (&link("#/deps", "3"), &link("#/deps?state=mismatch", "1")));
        let none = Bazel { modules: Vec::new(), ..bazel() };
        assert_eq!(table_of(&modules(&none, &Asked::default(), "2099-01-02")).empty.as_deref(), Some("No bazel modules were found."));
    }

    fn bazel_row_name(name: &str) -> Cell {
        Cell::Head(vec![Node::Link(Link { href: Some("https://abseil.io/".into()), text: name.into(), title: Some("Abseil".into()), ..Link::default() })])
    }

    #[test]
    fn the_badge_counts_the_modules_whose_pins_disagree() {
        give(BAZEL.0, "", Given::Loaded(serde_json::to_string(&bazel()).unwrap()));
        let shown = badge();
        let [Node::Link(link)] = shown.as_slice() else { panic!("{shown:?}") };
        assert_eq!((link.text.as_str(), link.href.as_deref()), ("1", Some("#/deps?state=mismatch")));
        assert_eq!(link.title.as_deref(), Some("Dependencies: the pins of 1 bazel module disagree"));
        // A site that has no file has no badge; one whose file cannot be read has a `?`.
        give(BAZEL.0, "", Given::Missing);
        assert!(badge().is_empty());
        let unread = |given: Given| {
            give(BAZEL.0, "", given);
            let shown = badge();
            let [Node::Link(link)] = shown.as_slice() else { panic!("{shown:?}") };
            (link.text.clone(), link.href.clone())
        };
        let said = ("?".to_string(), Some("#/deps".to_string()));
        assert_eq!(unread(Given::Loaded("not json".into())), said);
        assert_eq!(unread(Given::Failed), said);
        assert_eq!(unread(Given::Loaded(serde_json::to_string(&Bazel { schema: SCHEMA + 1, ..bazel() }).unwrap())), said);
    }

    #[test]
    fn a_site_without_the_file_says_so() {
        give(BAZEL.0, "", Given::Missing);
        let shown = page(Section::Dependencies, &[], "2099-01-02");
        assert!(matches!(&shown[2], Node::Note { text, .. } if text.contains("crusti-deps bazel")), "{shown:?}");
        let cves = page(Section::Cves, &[], "2099-01-02");
        assert_eq!(cves[1], Node::Title { text: "Deps / CVEs".into(), code: false, literal: None });
        let Node::Tabs(tabs) = &cves[0] else { panic!("{cves:?}") };
        assert_eq!(tabs.iter().map(|tab| (tab.href.as_str(), tab.current)).collect::<Vec<_>>(), [("#/deps", false), ("#/deps?view=cves", true)]);
    }
}
