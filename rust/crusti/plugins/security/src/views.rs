//! The advisories list on the security page. The page's address sets the filters. A table shows
//! each listed advisory and what it still needs before it can be published. Whether one is ready
//! for its release, and whether its fix has landed, is what the release's verdict says
//! (`Standings`).
//!
//! All advisory text is shown as plain text.

use super::inputs::Inputs;
use super::linked::Linked;
use super::releases::{self, Releases};
use super::verdict::{self, Evidence, Is, Mark};
use super::{Advisories, Advisory, Check, Severity, State};
use crusti_sdk::route::{self, Claim};
use crusti_sdk::view::{About, Cell, Control, Dot, Head, Icon, Key, Link, LinkLook, Node, Rate, State as Going, Tab, Table, TableLook, View, Went};
use std::collections::BTreeMap;

/// The page's route.
pub const CLAIM: Claim = Claim { name: "security", rest: false };

/// What is said of a fix by what names an advisory, as only its release says that it has landed.
pub const FIX: &str = "What names it does not say whether its fix has landed.";

/// The filters for the list, read from the page's address.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    /// The state to list. None lists those still open, in triage or draft, unless `all`, or all
    /// of a file that has only those published.
    pub state: Option<State>,
    /// Whether to list every state, when no state is asked for.
    pub all: bool,
    pub severity: Option<Severity>,
    /// The resolution to list, as the list's Resolution column says it. None lists every
    /// advisory.
    pub resolution: Option<Resolution>,
    pub query: String,
}

/// Where an advisory is in its resolution, by what it holds itself: a report not yet accepted, a
/// draft accepted and being worked on, a draft that has all its details, or resolved: published
/// or closed. A draft can also be ready for its release, whatever its details, if a label passes
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    Unaccepted,
    Accepted,
    Complete,
    Ready,
    Resolved,
}

impl Resolution {
    pub const ALL: [Resolution; 5] = [Resolution::Unaccepted, Resolution::Accepted, Resolution::Complete, Resolution::Ready, Resolution::Resolved];

    /// The name in the page address.
    pub fn name(self) -> &'static str {
        match self {
            Resolution::Unaccepted => "unaccepted",
            Resolution::Accepted => "accepted",
            Resolution::Complete => "complete",
            Resolution::Ready => "ready",
            Resolution::Resolved => "resolved",
        }
    }

    /// What the menu says.
    fn label(self) -> &'static str {
        match self {
            Resolution::Unaccepted => "Not yet accepted",
            Resolution::Accepted => "Accepted",
            Resolution::Complete => "Details complete",
            Resolution::Ready => "Ready for its release",
            Resolution::Resolved => "Resolved",
        }
    }

    /// The resolution a name in the page address asks for.
    fn of(name: &str) -> Option<Resolution> {
        Resolution::ALL.into_iter().find(|of| of.name() == name)
    }

    /// The states an advisory with it can be in.
    fn states(self) -> &'static [State] {
        match self {
            Resolution::Unaccepted => &[State::Triage],
            Resolution::Accepted | Resolution::Complete => &[State::Draft],
            // One that is public early can be passed by a label.
            Resolution::Ready => &[State::Draft, State::Published],
            Resolution::Resolved => &[State::Published, State::Closed],
        }
    }

    /// Whether an advisory has it.
    fn has(self, advisory: &Advisory, standings: &Standings) -> bool {
        self.states().contains(&advisory.state)
            && match self {
                Resolution::Complete => advisory.complete(),
                Resolution::Accepted => !advisory.complete(),
                Resolution::Ready => standings.of(advisory).is_some_and(|standing| standing.ready.is.done()),
                Resolution::Unaccepted | Resolution::Resolved => true,
            }
    }
}

/// How an advisory stands in the release to come that it is in.
pub struct Standing {
    pub ready: Mark,
    /// Whether the fix is on every line that needs it.
    pub landed: Mark,
}

/// What the releases say of the advisories in them, as the verdict on each release has it
/// (`verdict::of`).
#[derive(Default)]
pub struct Standings {
    /// None if the releases are not known.
    releases: Option<std::rc::Rc<Releases>>,
    of: BTreeMap<String, Standing>,
    /// Whether it is not known of some if they are ready.
    unsure: bool,
}

impl Standings {
    pub fn read(inputs: &Inputs) -> Standings {
        let Ok(releases) = &inputs.releases else { return Standings::default() };
        let evidence = Evidence::of(inputs);
        let (mut of, mut unsure) = (BTreeMap::new(), false);
        for release in releases.releases.iter().filter(|release| release.released.is_none()) {
            let verdict = verdict::of(releases, release, &evidence);
            for (entry, row) in release.advisories.iter().zip(verdict.rows) {
                // Files that do not agree leave it open too, as one that is not right may be.
                unsure |= matches!(row.ready.is, Is::Unknown | Is::Stale) || (row.ready.is == Is::Inconsistent && !verdict.files.is_empty());
                of.insert(entry.ghsa.clone(), Standing { ready: row.ready, landed: row.landed });
            }
        }
        Standings { releases: Some(releases.clone()), of, unsure }
    }

    fn of(&self, advisory: &Advisory) -> Option<&Standing> {
        self.of.get(&advisory.id)
    }

    /// Why it is not known which are ready, if it is not.
    fn unknown(&self) -> Option<&'static str> {
        match &self.releases {
            None => Some("the releases are not known"),
            Some(_) if self.unsure => Some("not all that the releases are made from is known"),
            Some(_) => None,
        }
    }
}

impl Asked {
    /// Reads the filters from the page's address. Unknown values fall back to the default. If a
    /// name appears twice, the first value wins.
    pub fn of(query: &[(String, String)]) -> Asked {
        let value = |name: &str| query.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str()).unwrap_or_default();
        Asked {
            state: State::of(value("state")),
            all: value("state") == "all",
            severity: Severity::of(value("severity")),
            resolution: Resolution::of(value("resolution")),
            query: super::plain(Some(value("q")), super::SHORT),
        }
    }

    fn pairs(&self) -> Vec<(&'static str, String)> {
        vec![
            ("state", self.state.map(State::name).unwrap_or(if self.all { "all" } else { "" }).to_string()),
            ("severity", self.severity.map(Severity::name).unwrap_or_default().to_string()),
            ("resolution", self.resolution.map(Resolution::name).unwrap_or_default().to_string()),
            ("q", self.query.clone()),
        ]
    }

    /// The link to the page with these filters.
    pub fn href(&self) -> String {
        route::with_query(&CLAIM.href("").unwrap_or_default(), &self.pairs())
    }

    /// Whether advisories in this state are listed, of a file that has those unpublished or not.
    fn lists_state(&self, state: State, unpublished: bool) -> bool {
        match (self.state, self.resolution) {
            (Some(asked), _) => state == asked,
            _ if self.all => true,
            // A resolution says the states it is in, so the default of open ones gives way to it.
            (None, Some(resolution)) => resolution.states().contains(&state),
            (None, None) if unpublished => state.open(),
            (None, None) => state.released(),
        }
    }

    /// The advisories that are listed.
    pub fn listed<'a>(&self, of: &'a Advisories, standings: &Standings) -> Vec<&'a Advisory> {
        let lists = |advisory: &&Advisory| {
            self.lists_state(advisory.state, of.unpublished)
                && self.severity.is_none_or(|severity| advisory.severity == Some(severity))
                && self.resolution.is_none_or(|resolution| resolution.has(advisory, standings))
                && advisory.found_by(&self.query)
        };
        of.advisories.iter().filter(lists).collect()
    }

    /// What of these a file leaves out, if anything: there may then be more of them than it has.
    fn unknown(&self, of: &Advisories, standings: &Standings) -> Option<&'static str> {
        if !of.unpublished && State::ALL.into_iter().any(|state| self.lists_state(state, false) && !state.released()) {
            Some("only published advisories are collected here")
        } else if of.skipped > 0 {
            Some("some advisories could not be read")
        } else if of.nothing() {
            Some("no advisories were collected")
        } else if self.resolution == Some(Resolution::Ready) {
            standings.unknown()
        } else {
            None
        }
    }

    /// How many a file has of these: `3+` if there may be more, and `?` if that is all that is
    /// known.
    fn count(&self, of: &Advisories, standings: &Standings) -> String {
        counted(self.listed(of, standings).len(), self.unknown(of, standings).is_none())
    }
}

/// A count in figures: `3+` or `?` if it is not known to be all of them.
fn counted(count: usize, all: bool) -> String {
    match count {
        count if all => count.to_string(),
        0 => "?".into(),
        count => format!("{count}+"),
    }
}

/// The advisories page.
pub fn page(inputs: &Inputs, asked: &Asked) -> View {
    let mut page = inputs.warnings(true);
    let Ok(advisories) = &inputs.advisories else {
        page.extend(inputs.unknown(&[]));
        return page;
    };
    // A site of only what is published has no other files, so one note says all of that.
    let absent = if advisories.unpublished { Vec::new() } else { inputs.absent() };
    page.extend(inputs.unknown(&absent));
    // What the counts and the list leave out is said before them.
    if advisories.skipped > 0 {
        page.push(Node::problem(skipped(advisories)));
    }
    if !advisories.unpublished {
        let rest = if absent.is_empty() { String::new() } else { format!(" It has no {} either.", absent.join(", or ")) };
        page.push(Node::note(format!("Only published advisories are on this site, so any that are in triage or draft are missing from this page.{rest}")));
    }
    if advisories.nothing() {
        page.push(Node::note("No advisories were collected. There may be none, or the token they were fetched with may not see them."));
    }
    let standings = Standings::read(inputs);
    page.extend([facts(inputs, advisories, &standings), filters(inputs, advisories, &standings, asked)]);
    let listed = asked.listed(advisories, &standings);
    if !asked.query.is_empty() {
        let cleared = Asked { query: String::new(), ..asked.clone() };
        let link = |asked: &Asked, text: String| Node::Link(Link { href: Some(asked.href()), text, ..Link::default() });
        let mut said = vec![Node::Muted(format!("Matching “{}”. ", asked.query)), link(&cleared, "Show all".into())];
        // What is searched for may only be in another state.
        let any = Asked { state: None, all: true, ..asked.clone() };
        let hidden = any.listed(advisories, &standings).len() - listed.len();
        if listed.is_empty() && hidden > 0 {
            said.push(Node::Muted(". None is in the state that is listed. ".into()));
            said.push(link(&any, format!("Show {hidden} in other states")));
        }
        page.push(Node::Section { name: "matching".into(), of: said });
    }
    page.push(Node::Table(table(&listed, inputs, &standings, advisories, asked)));
    page
}

/// That some advisories could not be read, with the ids of those that are known. They are told
/// only from a file that says it has what is unpublished.
fn skipped(advisories: &Advisories) -> String {
    let ids: Vec<&str> = advisories.unreadable.iter().map(String::as_str).filter(|id| advisories.unpublished && super::is_ghsa(id)).collect();
    let (count, named) = (advisories.skipped, if ids.is_empty() { String::new() } else { format!(": {}", ids.join(", ")) });
    format!("{count} {} could not be read, so {} not counted or listed below{named}.", if count == 1 { "advisory" } else { "advisories" }, if count == 1 { "it is" } else { "they are" })
}

/// The parts of the security pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Advisories,
    Releases,
    Branches,
    Calendar,
}

/// The tabs that switch between advisories, releases, branches and the calendar. None are needed
/// on a site that is to have only advisories (`Inputs::releasing`).
pub fn sections(current: Section, releasing: bool) -> View {
    if !releasing && current == Section::Advisories {
        return Vec::new();
    }
    vec![Node::Tabs(vec![
        Tab { text: "Advisories".into(), href: Asked::default().href(), current: current == Section::Advisories, ..Tab::default() },
        Tab { text: "Releases".into(), href: releases::href(), current: current == Section::Releases, ..Tab::default() },
        Tab { text: "Patches".into(), href: super::branches::href(), current: current == Section::Branches, ..Tab::default() },
        Tab { text: "Calendar".into(), href: super::calendar::href(None), current: current == Section::Calendar, ..Tab::default() },
    ])]
}

/// A shield, drawn in the colour of the text around it.
pub fn shield() -> Icon {
    Icon {
        view_box: "0 0 16 16".into(),
        width: 14,
        height: 14,
        paths: vec!["M8 1 14 3.5V8c0 3.3-2.6 6-6 7-3.4-1-6-3.7-6-7V3.5Z M8 2.6 3.5 4.5V8c0 2.5 1.9 4.7 4.5 5.5 2.6-.8 4.5-3 4.5-5.5V4.5Z".into()],
    }
}

/// The icon for links to a commit on the forge: the `git-commit` icon from GitHub's Octicons.
/// Copyright (c) GitHub Inc., MIT licensed.
pub fn commit_icon() -> Icon {
    Icon {
        view_box: "0 0 16 16".into(),
        width: 14,
        height: 14,
        paths: vec!["M11.93 8.5a4.002 4.002 0 0 1-7.86 0H.75a.75.75 0 0 1 0-1.5h3.32a4.002 4.002 0 0 1 7.86 0h3.32a.75.75 0 0 1 0 1.5Zm-1.43-.75a2.5 2.5 0 1 0-5 0 2.5 2.5 0 0 0 5 0Z".into()],
    }
}

/// The icon for a branch: the `git-branch` icon from GitHub's Octicons.
/// Copyright (c) GitHub Inc., MIT licensed.
pub fn branch_icon() -> Icon {
    Icon {
        view_box: "0 0 16 16".into(),
        width: 14,
        height: 14,
        paths: vec!["M9.5 3.25a2.25 2.25 0 1 1 3 2.122V6A2.5 2.5 0 0 1 10 8.5H6a1 1 0 0 0-1 1v1.128a2.251 2.251 0 1 1-1.5 0V5.372a2.25 2.25 0 1 1 1.5 0v1.836A2.493 2.493 0 0 1 6 7h4a1 1 0 0 0 1-1v-.628A2.25 2.25 0 0 1 9.5 3.25Zm-6 0a.75.75 0 1 0 1.5 0 .75.75 0 0 0-1.5 0Zm8.25-.75a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5ZM4.25 12a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Z".into()],
    }
}

/// The icon for the search box: the `search` icon from GitHub's Octicons.
/// Copyright (c) GitHub Inc., MIT licensed.
fn search_icon() -> Icon {
    Icon {
        view_box: "0 0 16 16".into(),
        width: 14,
        height: 14,
        paths: vec!["M10.68 11.74a6 6 0 0 1-7.922-8.982 6 6 0 0 1 8.982 7.922l3.04 3.04a.749.749 0 0 1-.326 1.275.749.749 0 0 1-.734-.215ZM11.5 7a4.499 4.499 0 1 0-8.997 0A4.499 4.499 0 0 0 11.5 7Z".into()],
    }
}

/// An icon from GitHub's Octicons, by its path.
/// Copyright (c) GitHub Inc., MIT licensed.
fn octicon(path: &str) -> Icon {
    Icon { view_box: "0 0 16 16".into(), width: 14, height: 14, paths: vec![path.into()] }
}

/// An envelope, Octicons' mail.
pub fn mail_icon() -> Icon {
    octicon("M1.75 2h12.5c.966 0 1.75.784 1.75 1.75v8.5A1.75 1.75 0 0 1 14.25 14H1.75A1.75 1.75 0 0 1 0 12.25v-8.5C0 2.784.784 2 1.75 2ZM1.5 12.251c0 .138.112.25.25.25h12.5a.25.25 0 0 0 .25-.25V5.809L8.38 9.397a.75.75 0 0 1-.76 0L1.5 5.809v6.442Zm13-8.181v-.32a.25.25 0 0 0-.25-.25H1.75a.25.25 0 0 0-.25.25v.32L8 7.88Z")
}

/// A box, Octicons' package.
pub fn package_icon() -> Icon {
    octicon("m8.878.392 5.25 3.045c.54.314.872.89.872 1.514v6.098a1.75 1.75 0 0 1-.872 1.514l-5.25 3.045a1.75 1.75 0 0 1-1.756 0l-5.25-3.045A1.75 1.75 0 0 1 1 11.049V4.951c0-.624.332-1.201.872-1.514L7.122.392a1.75 1.75 0 0 1 1.756 0ZM7.875 1.69l-4.63 2.685L8 7.133l4.755-2.758-4.63-2.685a.248.248 0 0 0-.25 0ZM2.5 5.677v5.372c0 .09.047.171.125.216l4.625 2.683V8.432Zm6.25 8.271 4.625-2.683a.25.25 0 0 0 .125-.216V5.677L8.75 8.432Z")
}

/// The icon for the comments column: the `comment` icon from GitHub's Octicons.
/// Copyright (c) GitHub Inc., MIT licensed.
fn comment_icon() -> Icon {
    Icon {
        view_box: "0 0 16 16".into(),
        width: 14,
        height: 14,
        paths: vec!["M1 2.75C1 1.784 1.784 1 2.75 1h10.5c.966 0 1.75.784 1.75 1.75v7.5A1.75 1.75 0 0 1 13.25 12H9.06l-2.573 2.573A1.458 1.458 0 0 1 4 13.543V12H2.75A1.75 1.75 0 0 1 1 10.25Zm1.75-.25a.25.25 0 0 0-.25.25v7.5c0 .138.112.25.25.25h2a.75.75 0 0 1 .75.75v2.19l2.72-2.72a.749.749 0 0 1 .53-.22h4.5a.25.25 0 0 0 .25-.25v-7.5a.25.25 0 0 0-.25-.25Z".into()],
    }
}

/// The link to this page in every page header: a shield, plus the number of advisories in
/// triage or draft, if any. From a file of only published advisories, it says that those are not
/// known. If some could not be read, it says so, with a `+` or a `?`, as they may be in triage or
/// draft. If there are none at all it has a `?` too, as they may not have been seen. What the
/// list warns of the advisories is on hover too.
pub fn badge(advisories: &Advisories, warnings: &[String]) -> Node {
    let (open, unread) = (advisories.advisories.iter().filter(|advisory| advisory.state.open()).count(), advisories.skipped);
    let title = match (open, unread) {
        _ if !advisories.unpublished => "only published ones are known here".to_string(),
        _ if advisories.nothing() => "none were collected, so there may be none, or they could not be seen".to_string(),
        (0, 0) => "none in triage or draft".to_string(),
        (open, 0) => format!("{open} in triage or draft"),
        (0, unread) => format!("{unread} could not be read, and may be in triage or draft"),
        (open, unread) => format!("{open} in triage or draft, and {unread} could not be read, and may be too"),
    };
    let mut title = format!("Security advisories: {title}");
    if !warnings.is_empty() {
        title += &format!(". {}", warnings.join(" "));
    }
    let text = match (open, unread) {
        _ if advisories.nothing() => "?".into(),
        (0, 0) => String::new(),
        _ if !advisories.unpublished => String::new(),
        _ => counted(open, unread == 0),
    };
    Node::Link(Link { href: Some(Asked::default().href()), text, title: Some(title), icon: Some(shield()), ..Link::default() })
}

/// What there is to do, as a table: how many reports wait for triage, how many drafts there
/// are, how many of those have all their details, how many advisories are ready for their
/// release, and when the data was collected. Each
/// count links to the list of them. Of only what is published there are no counts, as the note
/// above says that those are not known.
fn facts(inputs: &Inputs, advisories: &Advisories, standings: &Standings) -> Node {
    let text = |name: &str| Node::Text(name.into());
    let row = |name: Node, view: View| vec![Cell::Head(vec![name]), Cell::Of(view)];
    // That there is none is said only if it is known.
    let count = |name: Node, asked: Asked| {
        let (count, unknown) = (asked.listed(advisories, standings).len(), asked.unknown(advisories, standings));
        let said = match (count, unknown) {
            (0, None) => Node::Muted("none".into()),
            (0, Some(why)) => Node::Muted(format!("not known: {why}")),
            _ => Node::Link(Link { href: Some(asked.href()), text: asked.count(advisories, standings), title: unknown.map(|why| format!("There may be more: {why}")), ..Link::default() }),
        };
        row(name, vec![said])
    };
    let mut rows = Vec::new();
    if advisories.unpublished {
        let complete = Node::Said { text: "Draft, details complete".into(), title: Some("A draft with all the details it needs to be published. Its fix may not have landed".into()), state: Going::Quiet };
        let ready = Node::Said { text: "Ready for its release".into(), title: Some("Everything its release needs of it is done, and its fix is on every branch that needs it".into()), state: Going::Quiet };
        rows.push(count(text("Waiting for triage"), Asked { state: Some(State::Triage), ..Asked::default() }));
        rows.push(count(text("In draft"), Asked { state: Some(State::Draft), ..Asked::default() }));
        rows.push(count(complete, Asked { resolution: Some(Resolution::Complete), ..Asked::default() }));
        rows.push(count(ready, Asked { resolution: Some(Resolution::Ready), ..Asked::default() }));
    }
    rows.push(row(text("Collected"), vec![Node::Muted(inputs.collected())]));
    Node::Table(Table { look: TableLook::Plain, name: "facts".into(), head: vec![Head::text(""), Head::text("")], rows, ..Table::default() })
}

/// The filters above the list: the state, severity and resolution to show, and a search. Each
/// keeps its value in the page's address.
fn filters(inputs: &Inputs, advisories: &Advisories, standings: &Standings, asked: &Asked) -> Node {
    // Each option counts what it would list with the other filters as they are; the default
    // of each menu does not, as the list below says how many it has.
    let option = |value: &str, text: String, with: Asked| (value.to_string(), format!("{text} ({})", with.count(advisories, standings)));
    // What the default lists, which a resolution, or a file of those published, changes.
    let open = match asked.resolution {
        Some(_) => "As the resolution",
        None if advisories.unpublished => "Open",
        None => "Published or withdrawn",
    };
    let mut states = vec![(String::new(), open.to_string()), option("all", "Any state".into(), Asked { state: None, all: true, ..asked.clone() })];
    states.extend(State::ALL.into_iter().map(|state| option(state.name(), format!("{}{}", state.name()[..1].to_uppercase(), &state.name()[1..]), Asked { state: Some(state), all: false, ..asked.clone() })));
    let mut severities = vec![(String::new(), "Any severity".to_string())];
    severities.extend(Severity::ALL.into_iter().map(|severity| option(severity.name(), label(severity).into(), Asked { severity: Some(severity), ..asked.clone() })));
    let mut resolutions = vec![(String::new(), "Any resolution".to_string())];
    resolutions.extend(Resolution::ALL.into_iter().filter(|resolution| *resolution != Resolution::Ready || inputs.releasing()).map(|resolution| option(resolution.name(), resolution.label().into(), Asked { resolution: Some(resolution), ..asked.clone() })));
    let controls = vec![
        Control::Choice { label: "State".into(), options: states, chosen: asked.state.map(State::name).unwrap_or(if asked.all { "all" } else { "" }).into(), act: None, param: Some("state".into()) },
        Control::Choice { label: "Severity".into(), options: severities, chosen: asked.severity.map(Severity::name).unwrap_or_default().into(), act: None, param: Some("severity".into()) },
        Control::Choice { label: "Resolution".into(), options: resolutions, chosen: asked.resolution.map(Resolution::name).unwrap_or_default().into(), act: None, param: Some("resolution".into()) },
        Control::Text { label: "Search".into(), value: asked.query.clone(), placeholder: "id, CVE or summary".into(), act: None, param: Some("q".into()), icon: Some(search_icon()) },
    ];
    Node::Filters { controls, query: String::new() }
}

fn label(severity: Severity) -> &'static str {
    match severity {
        Severity::Critical => "Critical",
        Severity::High => "High",
        Severity::Medium => "Medium",
        Severity::Low => "Low",
    }
}

/// The column for the releases an advisory is in, which a site with no releases does not have.
const RELEASE: &str = "Release";

/// The table of listed advisories. Their ages count to when they were collected.
fn table(listed: &[&Advisory], inputs: &Inputs, standings: &Standings, advisories: &Advisories, asked: &Asked) -> Table {
    // Each column is named, so the stylesheet can keep short values on one line. The severity,
    // the comments and the ages sort.
    let head = ["Advisory", "State", "Severity", "Versions", RELEASE, "Linked", "Resolution", "Comments", "Updated", "Age"]
        .into_iter()
        .filter(|text| *text != RELEASE || inputs.releasing())
        .map(|text| Head {
            text: text.into(),
            number: text == "Comments",
            name: text.to_ascii_lowercase().replace(' ', "-"),
            icon: (text == "Comments").then(comment_icon),
            sort: matches!(text, "Severity" | "Comments" | "Age" | "Updated"),
            ..Head::default()
        })
        .collect();
    Table {
        look: TableLook::Wide,
        name: "advisories".into(),
        head,
        rows: listed.iter().map(|advisory| row(advisory, inputs, standings, &advisories.generated)).collect(),
        empty: Some(match asked.unknown(advisories, standings) {
            Some(why) => format!("None is known that matches these filters: {why}."),
            None => "No advisories match these filters.".into(),
        }),
        faded: listed.iter().enumerate().filter(|(_, advisory)| !advisory.state.open()).map(|(at, _)| at).collect(),
        paged: Some("security/advisories".into()),
        sift: Some("security/advisories".into()),
        about: listed.iter().map(|advisory| about(advisory, inputs.releasing())).collect(),
        order: Some("-updated".into()),
        ..Table::default()
    }
}

/// An advisory's title, with its labels on the line under it, if it has any.
fn named(advisory: &Advisory, inputs: &Inputs) -> View {
    let mut named = name(advisory);
    if let Ok(labels) = &inputs.labels {
        let tags = crate::advisory::tags(labels, &advisory.id);
        if !tags.is_empty() {
            named.push(Node::Line(tags));
        }
    }
    named
}

fn row(advisory: &Advisory, inputs: &Inputs, standings: &Standings, now: &str) -> Vec<Cell> {
    let mut cells = vec![Cell::Head(named(advisory, inputs)), Cell::Of(state(advisory)), Cell::Of(severity(advisory)), Cell::Of(versions(advisory))];
    if inputs.releasing() {
        cells.push(Cell::Of(in_releases(advisory, standings)));
    }
    cells.extend([
        Cell::Of(inputs.linked.as_ref().map_or_else(|_| vec![Node::Muted("not known".into())], |linked| links(linked, advisory))),
        Cell::Of(resolution(advisory)),
        comments(advisory),
        Cell::Of(vec![updated(advisory, now)]),
        age(advisory, standings.of(advisory).is_some_and(|standing| matches!(standing.landed.is, Is::Done | Is::Look)), now),
    ]);
    cells
}

/// What a row sorts by: its severity, then its highest score within it; its comments; when it
/// was updated, as text, as the times are RFC 3339; and its age, in seconds before 1970, so that
/// the youngest is the least.
fn about(advisory: &Advisory, releasing: bool) -> About {
    let about = About::new().sort(Key::None).sort(Key::None).sort(severity_key(advisory));
    let about = (0..if releasing { 4 } else { 3 }).fold(about, |about, _| about.sort(Key::None));
    let comments = advisory.comments.map_or(Key::None, |comments| Key::Number(comments as f64));
    // One with no time goes last, whichever way they sort.
    let time = |time: &String| Some(time.clone()).filter(|time| !time.is_empty());
    let age = crusti_sdk::model::seconds_of(&advisory.created).map_or(Key::None, |made| Key::Number(-(made as f64)));
    about.sort(comments).sort(time(&advisory.updated)).sort(age)
}

/// How severe an advisory is, as a number that sorts: low to critical, each by its score.
fn severity_key(advisory: &Advisory) -> Key {
    let Some(severity) = advisory.severity else { return Key::None };
    let rank = Severity::ALL.len() - Severity::ALL.iter().position(|of| *of == severity).unwrap_or(Severity::ALL.len());
    let score = advisory.cvss.iter().filter_map(|(_, score)| score.score).fold(0.0, f64::max);
    Key::Number(rank as f64 * 100.0 + score)
}

/// What an advisory is called: the end of its id with a shield, linked to it on the forge, then
/// its summary, linked to its page here. The ids so line up down the column. Hovering shows the
/// whole summary and id. One with no summary is called by its whole id.
pub(crate) fn name(advisory: &Advisory) -> View {
    let (id, summary) = (&advisory.id, advisory.summary.trim());
    let page = |text: &str, title: Option<String>| Node::Link(Link { href: Some(crate::advisory::href(id)), text: text.into(), title, ..Link::default() });
    if summary.is_empty() {
        return vec![page(id, None)];
    }
    let tail = id.rsplit('-').next().unwrap_or_default().to_string();
    let forge = Some(advisory.url.clone()).filter(|url| !url.is_empty());
    vec![
        Node::Link(Link { href: forge, text: tail, title: Some(format!("{id} on the forge")), icon: Some(shield()), look: LinkLook::Id, ..Link::default() }),
        Node::Text(" ".into()),
        page(summary, Some(format!("{summary} ({id})"))),
    ]
}

/// The versions an advisory is about, for each package: those affected, then the one with the
/// fix, each on its own line and named, the package too when there is more than one. What the
/// versions check needs and is missing is a red "?".
fn versions(advisory: &Advisory) -> View {
    if advisory.affected.is_empty() {
        return vec![Node::Said { text: "?".into(), title: Some("No package or versions".into()), state: Going::Bad }];
    }
    let named = advisory.affected.len() > 1;
    let missing = |title: &str| Node::Said { text: "?".into(), title: Some(title.into()), state: Going::Bad };
    let mut lines = Vec::new();
    for affected in &advisory.affected {
        if named {
            lines.push(Node::Line(vec![Node::Text(or_unknown(&affected.package).to_string())]));
        }
        for (name, _) in [("package", &affected.package), ("ecosystem", &affected.ecosystem)].into_iter().filter(|(_, value)| value.is_empty()) {
            lines.push(Node::Line(vec![Node::Muted(format!("{name} ")), missing(&format!("No {name}"))]));
        }
        let vulnerable = match affected.vulnerable.as_str() {
            "" => missing("Affected versions missing"),
            range => Node::Text(range.into()),
        };
        let patched = match affected.patched.as_str() {
            "" => missing("Patched version missing"),
            fixed => Node::Said { text: fixed.into(), title: Some("Patched".into()), state: Going::Good },
        };
        lines.push(Node::Line(vec![Node::Muted("affected ".into()), vulnerable]));
        lines.push(Node::Line(vec![Node::Muted("patched ".into()), patched]));
    }
    lines
}

/// The releases an advisory is in, each linked on its own line, and under one still to come
/// whether it is ready for that. Then those it is a candidate for or was dropped from, fainter,
/// with which on the line under. A report in triage is not yet for any release.
fn in_releases(advisory: &Advisory, standings: &Standings) -> View {
    let Some(releases) = &standings.releases else { return vec![Node::Muted("not known".into())] };
    let id = &advisory.id;
    let mut lines = Vec::new();
    for release in &releases.releases {
        let how = if release.advisories.iter().any(|entry| entry.ghsa == *id) {
            None
        } else if release.candidates.iter().any(|entry| entry.ghsa == *id) {
            Some("candidate")
        } else if release.dropped.iter().any(|entry| entry.ghsa == *id) {
            Some("dropped")
        } else {
            continue;
        };
        let look = if how.is_some() { LinkLook::Quiet } else { LinkLook::Plain };
        lines.push(Node::Line(vec![Node::Link(Link { href: Some(releases::href_of(&release.slug)), text: release.name.clone(), look, ..Link::default() })]));
        lines.extend(how.map(|how| Node::Line(vec![Node::Muted(how.into())])));
        if let Some(standing) = standings.of(advisory).filter(|_| how.is_none() && release.released.is_none()) {
            let text = match standing.ready.is {
                Is::Done | Is::Look | Is::NotNeeded => "ready",
                Is::Unknown | Is::Stale => "not known if ready",
                _ => "not ready",
            };
            lines.push(Node::Line(vec![Node::Said { text: text.into(), title: Some(standing.ready.sentence()), state: standing.ready.is.going().unwrap_or_default() }]));
        }
    }
    match advisory.state {
        _ if !lines.is_empty() => lines,
        State::Triage => vec![Node::Said { text: "n/a".into(), title: Some("A report goes in a release once it is accepted".into()), state: Going::Quiet }],
        _ => vec![Node::Muted("none".into())],
    }
}

/// The most issues and pull requests shown in a row; the rest are on the advisory's page.
const LINKS: usize = 3;

/// The issues and pull requests that name an advisory of a repository, newest first, each with
/// its state.
fn links(linked: &Linked, advisory: &Advisory) -> View {
    let items = linked.about(&advisory.id, advisory.cve.as_deref());
    if items.is_empty() {
        return vec![Node::Muted("none".into())];
    }
    let mut lines: View = items
        .iter()
        .take(LINKS)
        .map(|item| {
            let (text, going) = item.said();
            let link = linked.link(item);
            let link = Link { title: link.title.as_ref().map(|called| format!("{called}: {}", item.title)), ..link };
            Node::Line(vec![Node::Link(link), Node::Text(" ".into()), Node::Said { text: text.into(), title: None, state: going }])
        })
        .collect();
    if items.len() > LINKS {
        lines.push(Node::Line(vec![Node::Link(Link { href: Some(crate::advisory::href(&advisory.id)), text: format!("{} more", items.len() - LINKS), ..Link::default() })]));
    }
    lines
}

/// The comment count, or a dash when the file does not have it (published advisories).
fn comments(advisory: &Advisory) -> Cell {
    match advisory.comments {
        Some(comments) => Cell::Count { text: comments.to_string(), shade: None, value: comments as f64, most: 0.0 },
        None => Cell::Muted("–".into()),
    }
}

/// How long ago a time was, in days, from `now`, if both are times.
fn days(time: &str, now: &str) -> Option<i64> {
    let (time, now) = (crusti_sdk::model::seconds_of(time)?, crusti_sdk::model::seconds_of(now)?);
    Some((now - time).max(0) / 86_400)
}

/// A number of days in words: days for a fortnight, then weeks, then months, then years.
fn in_words(days: i64) -> String {
    let said = |count: i64, unit: &str| format!("{count} {unit}{}", if count == 1 { "" } else { "s" });
    match days {
        0 => "today".to_string(),
        1..14 => said(days, "day"),
        14..61 => said(days / 7, "week"),
        61..730 => said(days / 30, "month"),
        _ => said(days / 365, "year"),
    }
}

/// How long a report waits for triage before it is late, and starts to be.
const TRIAGE: (i64, i64) = (7, 14);
/// How long an advisory is in draft before it is late, and starts to be.
const DRAFT: (i64, i64) = (90, 180);

/// How old an advisory is, the cell filled by whether that is too long for its state: a report
/// in triage is late after two weeks, a draft after six months. It is green if its fix has
/// landed, as its release says (`Standing::landed`).
fn age(advisory: &Advisory, landed: bool, now: &str) -> Cell {
    let Some(old) = days(&advisory.created, now) else { return Cell::Muted("–".into()) };
    let made = advisory.created.get(..10).unwrap_or_default();
    let late = |(warn, bad): (i64, i64)| match old {
        old if old >= bad => Going::Bad,
        old if old >= warn => Going::Warn,
        _ => Going::Quiet,
    };
    let (state, title) = match advisory.state {
        State::Triage => (late(TRIAGE), format!("Reported {made}; a report is late after {} days in triage", TRIAGE.1)),
        State::Draft if landed => (Going::Good, format!("Made {made}; its fix has landed")),
        State::Draft => (late(DRAFT), format!("Made {made}; a draft is late after {} days", DRAFT.1)),
        _ => (Going::Quiet, format!("Made {made}")),
    };
    // Filled as a rate is: green when its fix has landed, amber and then red as it is late, and
    // quiet otherwise.
    let rate = match state {
        Going::Good => Rate::Full,
        Going::Warn => Rate::Fair,
        Going::Bad => Rate::Low,
        _ => Rate::None,
    };
    Cell::Rate { text: in_words(old), rate, title: Some(title) }
}

/// When an advisory was last updated, as how long ago, with the day on hover.
fn updated(advisory: &Advisory, now: &str) -> Node {
    match days(&advisory.updated, now) {
        Some(0) => Node::Said { text: "today".into(), title: advisory.updated.get(..10).map(String::from), state: Going::Quiet },
        Some(days) => Node::Said { text: format!("{} ago", in_words(days)), title: advisory.updated.get(..10).map(String::from), state: Going::Quiet },
        None => Node::Muted("–".into()),
    }
}

fn state(advisory: &Advisory) -> View {
    // Plain words, so that it is not taken for a label.
    let mut said = vec![Node::Text(advisory.state.name().into())];
    // A closed report that was not accepted.
    if advisory.state == State::Closed && advisory.accepted == Some(false) {
        said.push(Node::Line(vec![Node::Muted("report not accepted".into())]));
    }
    said
}

fn severity(advisory: &Advisory) -> View {
    let going = match advisory.severity {
        Some(Severity::Critical | Severity::High) => Going::Bad,
        Some(Severity::Medium) => Going::Warn,
        _ => Going::Quiet,
    };
    // What the checks of the severity and the score need and is missing, or does not agree, is red.
    let Some(text) = advisory.severity.map(|severity| severity.name().to_string()) else {
        return vec![Node::Said { text: "?".into(), title: Some(Check::Severity.missing().into()), state: Going::Bad }];
    };
    // One line: the severity, then each CVSS score, with its version and vector on hover.
    let said = Node::Said { text, title: None, state: going };
    // Critical is red as high is, and bold, to tell it apart.
    let mut line = vec![if advisory.severity == Some(Severity::Critical) { Node::Bold(vec![said]) } else { said }];
    let scored = advisory.done(Check::Score);
    for (version, score) in &advisory.cvss {
        let Some(number) = score.score else { continue };
        let title = if score.vector.is_empty() { format!("CVSS {version}") } else { format!("CVSS {version}: {}", score.vector) };
        let title = if scored { title } else { format!("{title}. {}", Check::Score.missing()) };
        line.push(Node::Text(" ".into()));
        line.push(Node::Said { text: format!("{number:.1}"), title: Some(title), state: if scored { Going::Quiet } else { Going::Bad } });
    }
    if advisory.cvss.iter().all(|(_, score)| score.score.is_none()) {
        line.push(Node::Text(" ".into()));
        line.push(Node::Said { text: "?".into(), title: Some(Check::Score.missing().into()), state: Going::Bad });
    }
    vec![Node::Line(line)]
}

/// The credits: each person's picture and login, their role, and whether they accepted.
/// Shown on the advisory's page.
pub(crate) fn credits(advisory: &Advisory) -> View {
    if advisory.credits.is_empty() {
        return vec![Node::Muted("–".into())];
    }
    advisory
        .credits
        .iter()
        .map(|credit| {
            let going = match credit.state.as_str() {
                "accepted" => Going::Good,
                "pending" => Going::Warn,
                _ => Going::Quiet,
            };
            let who = if credit.login.is_empty() { Node::Text("?".into()) } else { Node::Person(credit.login.clone()) };
            Node::Line(vec![Node::Mark { state: going, why: credit.state.clone() }, who, Node::Muted(format!(" {}", credit.kind.replace('_', " ")))])
        })
        .collect()
}

/// Where an advisory is in its resolution. For a draft, a square for each check of its details,
/// in the order of `Check::ALL`, each saying on hover what it is for. A report is accepted first.
fn resolution(advisory: &Advisory) -> View {
    match advisory.state {
        State::Draft => {}
        State::Triage => return vec![Node::Said { text: "not yet accepted".into(), title: Some("The report is accepted before work on it starts".into()), state: Going::Warn }],
        State::Published => return vec![Node::Said { text: "resolved".into(), title: Some("Published".into()), state: Going::Good }],
        State::Closed if advisory.accepted == Some(false) => return vec![Node::Said { text: "resolved".into(), title: Some("Closed: the report was not accepted".into()), state: Going::Quiet }],
        State::Closed => return vec![Node::Said { text: "resolved".into(), title: Some("Closed".into()), state: Going::Good }],
        _ => return vec![Node::Muted("–".into())],
    }
    let missing = advisory.missing();
    let forge = Some(advisory.url.clone()).filter(|url| !url.is_empty());
    let checks = Check::ALL.into_iter().map(|check| {
        let (went, said) = if advisory.partly(check) {
            (Went::Cancelled, format!("in progress: {}", check.missing()))
        } else if missing.contains(&check) {
            (Went::Failed, check.missing().to_string())
        } else {
            (Went::Passed, "done".to_string())
        };
        let detail = detail(advisory, check).map(|detail| format!(" ({detail})")).unwrap_or_default();
        Dot { went, href: forge.clone(), title: format!("{}: {said}{detail}", check.name()) }
    });
    vec![Node::Dots(checks.collect())]
}

/// What an advisory has for a check, in a few words, for the check's square.
fn detail(advisory: &Advisory, check: Check) -> Option<String> {
    let joined = |all: Vec<String>| Some(all.join(", ")).filter(|joined| !joined.is_empty());
    match check {
        Check::Severity => advisory.severity.map(|severity| severity.name().to_string()),
        Check::Cve => advisory.cve.clone(),
        Check::Weakness => joined(advisory.weaknesses.iter().map(|weakness| weakness.id.clone()).collect()),
        Check::Versions => joined(advisory.affected.iter().map(|affected| format!("{} → {}", or_unknown(&affected.vulnerable), or_unknown(&affected.patched))).collect()),
        Check::Credits => joined(advisory.credits.iter().map(|credit| format!("{} {} {}", or_unknown(&credit.login), credit.kind.replace('_', " "), credit.state)).collect()),
        Check::Score => joined(advisory.cvss.iter().filter_map(|(version, score)| score.score.map(|score| format!("CVSS {version} {score:.1}"))).collect()),
        Check::Description => None,
    }
}

fn or_unknown(text: &str) -> &str {
    if text.is_empty() { "?" } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inputs::tests::inputs;
    use crate::linked;
    use crate::tests::given;
    use serde_json::json;

    fn advisory(id: &str, state: &str, severity: &str) -> Advisory {
        let mut given = given();
        given["ghsa_id"] = json!(id);
        given["html_url"] = json!(format!("https://forge.example/acme/widget/security/advisories/{id}"));
        given["state"] = json!(state);
        given["severity"] = json!(severity);
        // A score that is of it.
        given["cvss_severities"]["cvss_v3"]["score"] = json!(match severity {
            "critical" => 9.8,
            "high" => 7.5,
            "medium" => 5.3,
            _ => 3.7,
        });
        Advisory::of_forge(&given, crate::tests::FORGE, "acme/widget").unwrap()
    }

    fn some() -> Vec<Advisory> {
        let mut unready = advisory("GHSA-2222-2222-2222", "draft", "low");
        unready.cve = None;
        vec![
            advisory("GHSA-1111-1111-1111", "triage", "critical"),
            unready,
            advisory("GHSA-5555-5555-5555", "draft", "medium"),
            advisory("GHSA-3333-3333-3333", "published", "high"),
            advisory("GHSA-4444-4444-4444", "withdrawn", "high"),
        ]
    }

    fn query(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect()
    }

    fn listed(pairs: &[(&str, &str)]) -> Vec<String> {
        let asked = Asked::of(&query(pairs));
        asked.listed(&collected(some()), &Standings::default()).into_iter().map(|advisory| advisory.id.clone()).collect()
    }

    #[test]
    fn by_default_the_open_are_listed() {
        assert_eq!(listed(&[]), ["GHSA-1111-1111-1111", "GHSA-2222-2222-2222", "GHSA-5555-5555-5555"]);
        assert_eq!(listed(&[("state", "nonsense")]), listed(&[]));
        assert_eq!(listed(&[("state", "all")]).len(), 5);
        assert_eq!(listed(&[("state", "withdrawn")]), ["GHSA-4444-4444-4444"]);
        assert_eq!(listed(&[("state", "all"), ("severity", "high")]), ["GHSA-3333-3333-3333", "GHSA-4444-4444-4444"]);
        assert_eq!(listed(&[("resolution", "accepted")]), ["GHSA-2222-2222-2222"]);
        assert_eq!(listed(&[("resolution", "complete")]), ["GHSA-5555-5555-5555"]);
        assert_eq!(listed(&[("resolution", "unready")]), listed(&[]));
        // Which are ready is for the releases to say, and there are none.
        assert!(listed(&[("resolution", "ready")]).is_empty());
        assert_eq!(listed(&[("resolution", "resolved")]).len(), listed(&[("state", "published")]).len() + listed(&[("state", "closed")]).len());
        assert_eq!(listed(&[("state", "all"), ("q", "2222")]), ["GHSA-2222-2222-2222"]);
        // If a name appears twice, the first value wins.
        assert_eq!(listed(&[("state", "published"), ("state", "all")]), ["GHSA-3333-3333-3333"]);
    }

    #[test]
    fn the_filters_are_in_the_address() {
        let asked = Asked::of(&query(&[("state", "draft"), ("severity", "low"), ("resolution", "accepted"), ("q", "a b")]));
        assert_eq!(asked.href(), "#/security?state=draft&severity=low&resolution=accepted&q=a+b");
        assert_eq!(Asked::default().href(), "#/security");
        assert_eq!(Asked::of(&query(&[("state", "all")])).href(), "#/security?state=all");
        assert_eq!(Asked::of(&query(&[("severity", "<x>")])), Asked::default());
        assert_eq!(Asked::of(&query(&[("q", &format!(" a\u{202E}b{} ", "c".repeat(500)))])).query.chars().count(), crate::SHORT);
    }

    /// A file of these advisories, with those that are unpublished.
    fn collected(advisories: Vec<Advisory>) -> Advisories {
        Advisories { unpublished: true, generated: "2099-02-02T10:20:30Z".into(), advisories, ..Advisories::default() }
    }

    /// The same when all were collected, with nothing that names them.
    fn all(advisories: Advisories) -> Inputs {
        inputs(advisories, Linked { generated: "2099-02-02T10:20:30Z".into(), ..Linked::default() })
    }

    /// What each option of a menu of the page says.
    fn options(page: &View, menu: usize) -> Vec<String> {
        let controls = page.iter().find_map(|node| if let Node::Filters { controls, .. } = node { Some(controls) } else { None }).unwrap();
        let Control::Choice { options, .. } = &controls[menu] else { panic!() };
        options.iter().map(|(_, label)| label.clone()).collect()
    }

    /// The table of a name on the page.
    fn table_of<'a>(page: &'a View, name: &str) -> &'a Table {
        page.iter().find_map(|node| if let Node::Table(table) = node { Some(table).filter(|table| table.name == name) } else { None }).unwrap()
    }

    /// What the table of what there is to do says in each row.
    fn facts_of(page: &View) -> Vec<String> {
        table_of(page, "facts").rows.iter().map(|row| format!("{row:?}")).collect()
    }

    #[test]
    fn the_page_lists_and_counts() {
        let inputs = all(collected(some()));
        let shown = page(&inputs, &Asked::default());
        assert_eq!(shown.len(), 3);
        assert_eq!(options(&shown, 0), ["Open", "Any state (5)", "Triage (1)", "Draft (2)", "Published (1)", "Closed (0)", "Withdrawn (1)"]);
        assert_eq!(options(&shown, 2), ["Any resolution", "Not yet accepted (1)", "Accepted (1)", "Details complete (1)", "Ready for its release (0)", "Resolved (1)"]);
        // The counts follow the other filters, and a resolution says which states it is of.
        assert_eq!(options(&page(&inputs, &Asked { state: Some(State::Published), ..Asked::default() }), 2), ["Any resolution", "Not yet accepted (0)", "Accepted (0)", "Details complete (0)", "Ready for its release (0)", "Resolved (1)"]);
        assert_eq!(options(&page(&inputs, &Asked { resolution: Some(Resolution::Resolved), ..Asked::default() }), 0)[0], "As the resolution");
        let facts = facts_of(&shown);
        for (row, (name, href)) in [("Waiting for triage", "state=triage"), ("In draft", "state=draft"), ("Draft, details complete", "resolution=complete")].into_iter().enumerate() {
            assert!(facts[row].contains(name) && facts[row].contains(&format!("#/security?{href}")), "{facts:?}");
        }
        assert!(facts[3].contains("Ready for its release") && facts[3].contains("\"none\""), "{facts:?}");
        assert!(facts[4].contains("Collected") && facts[4].contains("advisories 2099-02-02 10:20 UTC, issues and pull requests 2099-02-02 10:20 UTC"), "{facts:?}");
        let rows = &table_of(&shown, "advisories").rows;
        assert_eq!(rows.len(), 3);
        // Only a draft has checks: a report is accepted first.
        assert!(format!("{:?}", rows[0][6]).contains("not yet accepted"), "{:?}", rows[0][6]);
        let failed = |row: usize| {
            let Cell::Of(view) = &rows[row][6] else { panic!() };
            let [Node::Dots(dots)] = &view[..] else { panic!("{view:?}") };
            assert_eq!(dots.len(), Check::ALL.len());
            dots.iter().filter(|dot| dot.went != Went::Passed).map(|dot| dot.title.clone()).collect::<Vec<_>>()
        };
        assert_eq!(failed(1), ["CVE: It has no CVE."]);
        assert!(failed(2).is_empty());
    }

    #[test]
    fn a_report_that_was_rejected_is_not_resolved_well() {
        let going = |state: &str, accepted| {
            let view = resolution(&Advisory { accepted, ..advisory("GHSA-3333-3333-3333", state, "high") });
            let [Node::Said { text, state, .. }] = &view[..] else { panic!("{view:?}") };
            assert_eq!(text, "resolved");
            *state
        };
        assert_eq!((going("published", Some(true)), going("closed", Some(true)), going("closed", Some(false))), (Going::Good, Going::Good, Going::Quiet));
    }

    #[test]
    fn of_the_published_alone_nothing_is_said_of_the_rest() {
        let published: Vec<Advisory> = some().into_iter().filter(|advisory| advisory.state.released()).collect();
        let inputs = all(Advisories { unpublished: false, ..collected(published) });
        let shown = page(&inputs, &Asked::default());
        assert!(matches!(&shown[0], Node::Note { text, .. } if text.starts_with("Only published advisories are on this site")), "{:?}", shown[0]);
        // They are all listed at first, and the others are not said to be none.
        assert_eq!(table_of(&shown, "advisories").rows.len(), 2);
        assert!(matches!(&facts_of(&shown)[..], [only] if only.contains("Collected")), "{:?}", facts_of(&shown));
        assert!(!format!("{:?}", shown[..2].to_vec()).contains("none"), "{shown:?}");
        assert_eq!(options(&shown, 0), ["Published or withdrawn", "Any state (2+)", "Triage (?)", "Draft (?)", "Published (1)", "Closed (?)", "Withdrawn (1)"]);
        assert_eq!(options(&shown, 1)[2], "High (2)");
        assert_eq!(options(&shown, 2), ["Any resolution", "Not yet accepted (?)", "Accepted (?)", "Details complete (?)", "Ready for its release (?)", "Resolved (1+)"]);
        let empty = |asked: &Asked| table_of(&page(&inputs, asked), "advisories").empty.clone().unwrap();
        assert!(empty(&Asked { state: Some(State::Draft), ..Asked::default() }).contains("only published advisories are collected"));
        assert_eq!(empty(&Asked { state: Some(State::Published), ..Asked::default() }), "No advisories match these filters.");
    }

    #[test]
    fn of_the_published_alone_one_note_says_what_is_not_known() {
        use crate::inputs::tests::at_minute;
        use crate::{ADVISORIES, linked::LINKED};
        use crusti_sdk::core::LABELS;
        use crusti_sdk::data::{Given, give};
        at_minute("2099-02-02T10:30");
        let loaded = |unpublished: bool| Given::Loaded(format!(r#"{{"schema": 1, "generated": "2099-02-02T10:20:30Z", "unpublished": {unpublished}}}"#));
        let labels = || Given::Loaded(r#"{"schema": 1, "generated": "2099-02-02T10:20:30Z", "labels": [], "given": []}"#.into());
        let notes = |unpublished: bool, linked: Given, labels: Given| {
            give(ADVISORIES.0, "", loaded(unpublished));
            give(LINKED.0, "", linked);
            give(LABELS, "", labels);
            give(crate::releases::RELEASES.0, "", Given::Missing);
            page(&Inputs::read(), &Asked::default()).into_iter().filter_map(|node| if let Node::Note { text, .. } = node { Some(text) } else { None }).collect::<Vec<_>>()
        };
        let only = "Only published advisories are on this site, so any that are in triage or draft are missing from this page.";
        assert_eq!(notes(false, Given::Missing, Given::Missing), [format!("{only} It has no issues and pull requests, or labels, or releases either.")]);
        assert_eq!(notes(false, Given::Missing, labels()), [format!("{only} It has no issues and pull requests, or releases either.")]);
        // One that could not be read is not one that there is none of.
        assert_eq!(notes(false, Given::Missing, Given::Failed), ["The labels are missing from this page, so what they sign off is not counted: labels.json could not be fetched or read. Reload the page. If this stays, the next rebuild of the site may fix it. If not, check the job that builds the site.".to_string(), format!("{only} It has no issues and pull requests, or releases either.")]);
        // Where there is more than what is published, each that is missing has its own note. A
        // file of no labels has none, and no file may be one that was not uploaded.
        let each = notes(true, Given::Missing, Given::Missing);
        assert!(["(security/linked.json)", "(labels.json)", "(security/releases.json)"].iter().zip(&each).all(|(path, note)| note.contains("missing from this page") && note.contains(path)), "{each:?}");
        assert!(!notes(true, Given::Missing, labels()).iter().any(|note| note.contains("labels")));
    }

    #[test]
    fn what_could_not_be_read_is_said_first_and_counted() {
        let of = |advisories, skipped, unpublished| page(&all(Advisories { skipped, unpublished, unreadable: vec!["GHSA-yyyy-yyyy-yyyy".into(), "<b>".into()], ..collected(advisories) }), &Asked::default());
        let said = |page: &View| if let Node::Note { text, .. } = &page[0] { text.clone() } else { panic!("{page:?}") };
        let shown = of(some(), 2, true);
        assert_eq!(said(&shown), "2 advisories could not be read, so they are not counted or listed below: GHSA-yyyy-yyyy-yyyy.");
        assert_eq!(options(&shown, 0)[1..4], ["Any state (5+)", "Triage (1+)", "Draft (2+)"]);
        assert!(facts_of(&shown)[0].contains("text: \"1+\"") && facts_of(&shown)[0].contains("There may be more: some advisories could not be read"), "{:?}", facts_of(&shown));
        let shown = of(Vec::new(), 1, true);
        assert!(facts_of(&shown)[..3].iter().all(|said| said.contains("not known: some advisories could not be read")), "{:?}", facts_of(&shown));
        // Ids are told only from a file that says it has what is unpublished.
        assert_eq!(said(&of(Vec::new(), 1, false)), "1 advisory could not be read, so it is not counted or listed below.");
        // That there is none is said if others were collected.
        assert!(facts_of(&of(some().split_off(3), 0, true))[..3].iter().all(|said| said.contains("\"none\"")));
    }

    #[test]
    fn of_an_empty_list_it_is_not_said_that_there_are_none() {
        let shown = page(&all(collected(Vec::new())), &Asked::default());
        assert!(matches!(&shown[0], Node::Note { text, .. } if text.contains("There may be none, or the token")), "{shown:?}");
        assert!(facts_of(&shown)[..4].iter().all(|said| said.contains("not known: no advisories were collected")), "{:?}", facts_of(&shown));
        assert_eq!(options(&shown, 0)[1..3], ["Any state (?)", "Triage (?)"]);
        assert!(table_of(&shown, "advisories").empty.as_deref().unwrap().contains("no advisories were collected"));
    }

    #[test]
    fn a_search_says_what_the_state_hides() {
        let inputs = all(collected(some()));
        let said = |pairs: &[(&str, &str)]| page(&inputs, &Asked::of(&query(pairs))).iter().find_map(|node| if let Node::Section { of, .. } = node { Some(format!("{of:?}")) } else { None }).unwrap_or_default();
        let hidden = said(&[("q", "3333")]);
        assert!(hidden.contains("None is in the state that is listed") && hidden.contains("Show 1 in other states") && hidden.contains("#/security?state=all&q=3333"), "{hidden}");
        assert!(said(&[("q", "3333"), ("state", "draft")]).contains("Show 1 in other states"));
        // Not if it found some, or there is none in any state.
        for none in [said(&[("q", "2222")]), said(&[("q", "ghsa")]), said(&[("q", "nothing")]), said(&[("q", "3333"), ("state", "all")])] {
            assert!(none.contains("Show all") && !none.contains("other states"), "{none}");
        }
        assert_eq!(said(&[]), "");
    }

    #[test]
    fn without_a_file_nothing_is_counted_for_it() {
        let why = |what: &str| Box::new(Node::problem(format!("WHY {what}")));
        let mut inputs = all(collected(some()));
        (inputs.linked, inputs.labels, inputs.releases) = (Err(why("linked")), Err(why("labels")), Err(why("releases")));
        let shown = page(&inputs, &Asked::default());
        assert_eq!(shown[..3], [*why("linked"), *why("labels"), *why("releases")]);
        assert_eq!(options(&shown, 2)[4], "Ready for its release (?)");
        assert!(facts_of(&shown)[3].contains("not known: the releases are not known"), "{:?}", facts_of(&shown));
        assert!(table_of(&shown, "advisories").rows.iter().all(|row| row[4..6].iter().all(|cell| *cell == Cell::Of(vec![Node::Muted("not known".into())]))));
        inputs.advisories = Err(why("advisories"));
        assert_eq!(page(&inputs, &Asked::default()), [*why("advisories"), *why("linked"), *why("labels"), *why("releases")]);
    }

    #[test]
    fn what_a_check_fails_is_red_in_the_list() {
        let shown = |change: &dyn Fn(&mut Advisory)| {
            let mut advisory = advisory("GHSA-5555-5555-5555", "draft", "critical");
            change(&mut advisory);
            let red = format!("{:?}", row(&advisory, &all(Advisories::default()), &Standings::default(), "now")[2..4].to_vec()).matches("state: Bad").count();
            (red, advisory.missing())
        };
        // A critical severity is red itself.
        assert_eq!(shown(&|_| {}), (1, vec![]));
        assert_eq!(shown(&|advisory| advisory.cvss[0].1.score = Some(0.0)), (2, vec![Check::Score]));
        assert_eq!(shown(&|advisory| advisory.cvss[0].1.score = None), (2, vec![Check::Score]));
        assert_eq!(shown(&|advisory| advisory.cvss.clear()), (2, vec![Check::Score]));
        assert_eq!(shown(&|advisory| advisory.severity = None), (1, vec![Check::Severity, Check::Score]));
        for at in 0..4 {
            let clear = |advisory: &mut Advisory| {
                let affected = &mut advisory.affected[0];
                [&mut affected.patched, &mut affected.vulnerable, &mut affected.ecosystem, &mut affected.package][at].clear();
            };
            assert_eq!(shown(&clear), (2, vec![Check::Versions]), "{at}");
        }
        assert_eq!(shown(&|advisory| advisory.affected.clear()), (2, vec![Check::Versions]));
    }

    #[test]
    fn an_advisory_is_late_by_how_long_it_waits() {
        let rate = |state: &str, created: &str, landed: bool| match age(&Advisory { created: created.into(), ..advisory("GHSA-1111-1111-1111", state, "high") }, landed, "2099-12-31T00:00:00Z") {
            Cell::Rate { rate, .. } => rate,
            other => panic!("{other:?}"),
        };
        for (created, is) in [("2099-12-25T00:00:00Z", Rate::None), ("2099-12-24T00:00:00Z", Rate::Fair), ("2099-12-18T00:00:00Z", Rate::Fair), ("2099-12-17T00:00:00Z", Rate::Low)] {
            assert_eq!(rate("triage", created, false), is, "{created}");
        }
        for (created, is) in [("2099-10-03T00:00:00Z", Rate::None), ("2099-10-02T00:00:00Z", Rate::Fair), ("2099-07-05T00:00:00Z", Rate::Fair), ("2099-07-04T00:00:00Z", Rate::Low)] {
            assert_eq!(rate("draft", created, false), is, "{created}");
            // One whose fix has landed only waits for its release.
            assert_eq!(rate("draft", created, true), Rate::Full, "{created}");
            assert_eq!(rate("published", created, true), Rate::None);
        }
    }

    #[test]
    fn the_youngest_is_the_least_by_age() {
        let key = |created: &str| about(&Advisory { created: created.into(), ..Advisory::default() }, true).sort[9].clone();
        let (Key::Number(old), Key::Number(young)) = (key("2099-01-01T00:00:00Z"), key("2099-01-02T00:00:00Z")) else { panic!() };
        assert!(young < old);
    }

    #[test]
    fn an_advisory_with_no_date_sorts_last() {
        let undated = Advisory { created: String::new(), updated: String::new(), ..advisory("GHSA-1111-1111-1111", "published", "high") };
        assert_eq!(about(&undated, true).sort[8..], [Key::None, Key::None]);
        assert!(about(&advisory("GHSA-1111-1111-1111", "draft", "high"), true).sort[8..].iter().all(|key| *key != Key::None));
        assert_eq!(age(&undated, false, "2099-01-10T00:00:00Z"), Cell::Muted("–".into()));
    }

    #[test]
    fn advisories_sort_by_severity_then_score() {
        let key = |severity: &str| severity_key(&advisory("GHSA-aaaa-aaaa-aaaa", "draft", severity));
        let (Key::Number(critical), Key::Number(high), Key::Number(low)) = (key("critical"), key("high"), key("low")) else { panic!() };
        assert!(critical > high && high > low);
    }

    #[test]
    fn each_advisory_says_what_names_it_and_how_late_it_is() {
        let mut triage = advisory("GHSA-aaaa-aaaa-aaaa", "triage", "high");
        triage.created = "2099-01-01T00:00:00Z".into();
        let mut draft = advisory("GHSA-2020-2020-2020", "draft", "high");
        draft.created = "2098-06-01T00:00:00Z".into();
        let linked = Linked {
            forge: "https://forge.example".into(),
            repo: "acme/widget".into(),
            links: [("GHSA-aaaa-aaaa-aaaa".to_string(), vec![linked::Item { number: 10, title: "Fix".into(), pull: true, state: linked::State::Open, draft: false }])].into(),
            ..Linked::default()
        };
        let inputs = inputs(Advisories { repo: "acme/advisories".into(), ..Advisories::default() }, linked);
        let shown = |advisory: &Advisory, now: &str| row(advisory, &inputs, &Standings::default(), now);
        let first = shown(&triage, "2099-01-10T00:00:00Z");
        assert!(format!("{:?}", first[5]).contains("/acme/widget/pull/10") && format!("{:?}", first[5]).contains("text: \"#10\", title: Some(\"acme/widget#10: Fix\")"), "{first:?}");
        // The versions affected, and the one with the fix.
        let versions = format!("{:?}", first[3]);
        assert!(versions.contains("affected ") && versions.contains("patched "), "{versions}");
        // A report in triage is late after two weeks.
        let late = |cell: &Cell| match cell {
            Cell::Rate { text, rate, .. } => (text.clone(), *rate),
            other => panic!("{other:?}"),
        };
        assert_eq!(late(&first[9]), ("9 days".to_string(), Rate::Fair));
        assert_eq!(late(&shown(&triage, "2099-01-20T00:00:00Z")[9]), ("2 weeks".to_string(), Rate::Low));
        // A draft is late after six months.
        assert_eq!(late(&shown(&draft, "2099-01-10T00:00:00Z")[9]), ("7 months".to_string(), Rate::Low));
        // It is called by the end of its id and its summary, or else by its id. Nothing names it.
        let nothing = shown(&draft, "2099-01-10T00:00:00Z");
        assert!(format!("{:?}", nothing[0]).contains("text: \"2020\"") && nothing[5] == Cell::Of(vec![Node::Muted("none".into())]), "{nothing:?}");
        let unnamed = format!("{:?}", name(&Advisory { summary: String::new(), ..draft.clone() }));
        assert!(unnamed.contains("text: \"GHSA-2020-2020-2020\"") && unnamed.contains("#/security?advisory=GHSA-2020-2020-2020"), "{unnamed}");
    }

    #[test]
    fn each_advisory_says_which_releases_it_is_in() {
        let mut releases = crate::branches::tests::releases();
        let dropped = |ghsa: &str| releases::Dropped { ghsa: ghsa.into(), ..releases::Dropped::default() };
        (releases.releases[0].candidates, releases.releases[0].dropped) = (vec![dropped("GHSA-5555-5555-5555")], vec![dropped("GHSA-6666-6666-6666")]);
        let mut inputs = all(collected(some()));
        inputs.releases = Ok(releases.into());
        let standings = Standings::read(&inputs);
        let said = |id: &str, state: &str| format!("{:?}", in_releases(&advisory(id, state, "high"), &standings));
        let included = said("GHSA-aaaa-aaaa-aaaa", "draft");
        assert!(included.contains("#/security?release=next") && included.contains("look: Plain") && included.contains("text: \"not known if ready\"") && included.contains("It is not in the collected advisories"), "{included}");
        for (id, how) in [("GHSA-5555-5555-5555", "candidate"), ("GHSA-6666-6666-6666", "dropped")] {
            let said = said(id, "draft");
            assert!(said.contains("look: Quiet") && said.contains(&format!("Muted(\"{how}\")")) && !said.contains("ready"), "{said}");
        }
        // Of one that is out, nothing is said of whether it is ready.
        let old = said("GHSA-4040-4040-4040", "published");
        assert!(old.contains("#/security?release=old") && !old.contains("ready"), "{old}");
        assert!(said("GHSA-1111-1111-1111", "triage").contains("\"n/a\"") && said("GHSA-1111-1111-1111", "draft").contains("\"none\""));
        assert_eq!(in_releases(&advisory("GHSA-aaaa-aaaa-aaaa", "draft", "high"), &Standings::default()), vec![Node::Muted("not known".into())]);
        // As what is on the branches is not known, neither is whether some are ready.
        assert_eq!(options(&page(&inputs, &Asked::default()), 2)[4], "Ready for its release (?)");
    }

    #[test]
    fn the_badge_links_to_the_triage_and_draft_advisories() {
        let of = |advisories: Vec<Advisory>, unpublished: bool| Advisories { advisories, unpublished, ..Advisories::default() };
        let Node::Link(link) = badge(&of(some(), true), &[]) else { panic!() };
        assert_eq!((link.href.as_deref(), link.text.as_str(), link.title.as_deref()), (Some("#/security"), "3", Some("Security advisories: 3 in triage or draft")));
        assert!(link.icon.is_some());
        let Node::Link(link) = badge(&of(some().split_off(3), true), &[]) else { panic!() };
        assert_eq!((link.text.as_str(), link.title.as_deref()), ("", Some("Security advisories: none in triage or draft")));
        // Of none at all, it is not known that there are none.
        let Node::Link(link) = badge(&of(Vec::new(), true), &[]) else { panic!() };
        assert_eq!((link.text.as_str(), link.title.as_deref()), ("?", Some("Security advisories: none were collected, so there may be none, or they could not be seen")));
        // With some that could not be read, it is not known that there are no more.
        let Node::Link(link) = badge(&Advisories { skipped: 3, ..of(Vec::new(), true) }, &[]) else { panic!() };
        assert_eq!((link.text.as_str(), link.title.as_deref()), ("?", Some("Security advisories: 3 could not be read, and may be in triage or draft")));
        let Node::Link(link) = badge(&Advisories { skipped: 1, ..of(some(), true) }, &[]) else { panic!() };
        assert_eq!((link.text.as_str(), link.title.as_deref()), ("3+", Some("Security advisories: 3 in triage or draft, and 1 could not be read, and may be too")));
        // With only the published ones, how many are open is not known.
        let Node::Link(link) = badge(&of(vec![advisory("GHSA-3333-3333-3333", "published", "high")], false), &[]) else { panic!() };
        assert_eq!((link.text.as_str(), link.title.as_deref()), ("", Some("Security advisories: only published ones are known here")));
        let Node::Link(link) = badge(&of(some(), true), &["ONE.".into(), "TWO.".into()]) else { panic!() };
        assert_eq!(link.title.as_deref(), Some("Security advisories: 3 in triage or draft. ONE. TWO."));
    }

    #[test]
    fn whoever_is_credited_is_shown_as_they_are_on_the_forge() {
        let advisory = Advisory { credits: vec![crate::Credit { login: "someone".into(), kind: "remediation_developer".into(), state: "accepted".into() }, crate::Credit::default()], ..Advisory::default() };
        let view = format!("{:?}", credits(&advisory));
        assert!(view.contains("Person(\"someone\")") && view.contains("remediation developer") && view.contains("Text(\"?\")"), "{view}");
    }
}
