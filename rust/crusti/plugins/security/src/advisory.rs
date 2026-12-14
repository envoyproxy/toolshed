//! The page for one advisory: its labels, what the forge reports about it, what it still needs
//! before it can be published, and the issues and pull requests that name it.

use super::inputs::{Input, Inputs};
use super::linked::{self, Linked};
use super::views;
use super::{ADVISORY, Advisories, Advisory, Check, State};
use crusti_sdk::labels::Labels;
use crusti_sdk::route;
use crusti_sdk::view::{Cell, Head, Link, Node, State as Going, Table, TableLook, Tone, View};

/// The link to an advisory's page.
pub fn href(ghsa: &str) -> String {
    route::with_query(&views::CLAIM.href("").unwrap_or_default(), &[("advisory", ghsa.into())])
}

/// Builds the page of an advisory and its title.
pub fn page(id: &str, inputs: &Inputs) -> (String, View) {
    let title = format!("Security / Advisory / {id}");
    let advisory = inputs.advisories.as_ref().ok().and_then(|advisories| advisories.advisories.iter().find(|advisory| advisory.id == id));
    let mut page = inputs.warnings();
    // The summary first, then the labels, then the forge's details.
    if let Some(summary) = advisory.map(|advisory| advisory.summary.clone()).filter(|summary| !summary.is_empty()) {
        page.push(Node::Section { name: "subtitle".into(), of: vec![Node::Headline(vec![Node::Text(summary)])] });
    }
    page.extend(labels_line(&inputs.labels, id));
    match (advisory, &inputs.advisories) {
        (Some(advisory), _) => page.extend(about(advisory, &inputs.linked)),
        (None, Ok(advisories)) => page.push(Node::problem(absent(id, advisories))),
        (None, Err(why)) => page.push((**why).clone()),
    }
    // The issues and pull requests that name the advisory, or why they are not known.
    page.push(Node::Heading { text: "Issues and pull requests".into(), tone: Tone::Plain, state: None, why: None, href: None });
    match inputs.linked.as_ref().map(|linked| linked::of(linked, id, advisory.and_then(|advisory| advisory.cve.as_deref()))) {
        Ok(Some(table)) => page.push(Node::Table(table)),
        Ok(None) if advisory.is_some() => page.extend(linked::none()),
        // Without the advisory its CVE is not known, which is all that one of them may name.
        Ok(None) => page.push(Node::note("No issue or pull request names this advisory by its id. Its CVE is not known here, so one may name that.")),
        Err(why) => page.push((**why).clone()),
    }
    page.push(Node::Line(vec![Node::Muted(format!("Collected: {}.", inputs.collected()))]));
    (title, page)
}

/// Why an advisory is not among those collected, as far as that is known.
fn absent(id: &str, advisories: &Advisories) -> String {
    if advisories.unpublished && advisories.unreadable.iter().any(|unread| unread == id) {
        return "This advisory could not be read when the advisories were collected, so nothing is known of it here.".into();
    }
    let mut said = "This advisory is not in the collected advisories.".to_string();
    if !advisories.unpublished {
        said += " Only published ones are collected here.";
    }
    if advisories.nothing() {
        said += " None were: there may be none, or the token they were fetched with may not see them.";
    }
    if advisories.skipped > 0 {
        said += &format!(" {} could not be read, and it may be one of them.", advisories.skipped);
    }
    said
}

/// The labels the advisory has, each with what it means, who put it there and when, on hover.
/// Under a heading, as the other sections of the page are.
fn labels_line(labels: &Input<Labels>, id: &str) -> View {
    let heading = Node::Heading { text: "Labels".into(), tone: Tone::Plain, state: None, why: None, href: None };
    let labels = match labels {
        Ok(labels) => labels,
        Err(why) => return vec![heading, (**why).clone()],
    };
    match tags(labels, id) {
        tags if tags.is_empty() => vec![heading, Node::Line(vec![Node::Muted("None".into())])],
        tags => vec![heading, Node::Line(tags)],
    }
}

/// A tag for each label the advisory has, in the label's colour, saying what it is for and
/// who gave it when.
pub fn tags(labels: &Labels, id: &str) -> View {
    labels
        .of(ADVISORY, id)
        .into_iter()
        .map(|given| {
            let label = labels.labels.iter().find(|label| label.name == given.label);
            let about = label.map(|label| label.about.clone()).unwrap_or_default();
            let who = match (&given.by, &given.at) {
                (Some(by), Some(at)) => format!(" Given by {by} on {at}."),
                (Some(by), None) => format!(" Given by {by}."),
                (None, Some(at)) => format!(" Given on {at}."),
                (None, None) => String::new(),
            };
            Node::Tag { text: given.label.clone(), title: format!("{about}{who}").trim().to_string(), color: label.and_then(|label| label.color.clone()) }
        })
        .collect()
}

/// The row of how many pull requests name an advisory.
const PULLS: &str = "Linked pull requests";

/// The forge's details for an advisory.
fn about(advisory: &Advisory, linked: &Input<Linked>) -> View {
    let mut page = vec![Node::Heading { text: "Vulnerability information".into(), tone: Tone::Plain, state: None, why: None, href: None }];
    // Use the forge's own name for the link if the forge is known.
    let forge = crusti_sdk::forge::forge();
    let text = match forge.link(&advisory.url) {
        Some(_) => format!("{} security advisory", forge.name()),
        None => "Security advisory on the forge".into(),
    };
    let forge = Link { href: Some(advisory.url.clone()).filter(|url| !url.is_empty()), text, icon: Some(views::shield()), ..Link::default() };
    page.push(Node::Line(vec![Node::Link(forge)]));
    // One field per row, as plain text. A missing value shows as a dash.
    let plain = |text: String| if text.is_empty() { Cell::Muted("–".into()) } else { Cell::Of(vec![Node::Text(text)]) };
    let lines = |lines: Vec<String>| if lines.is_empty() { Cell::Muted("–".into()) } else { Cell::Of(lines.into_iter().map(|line| Node::Line(vec![Node::Text(line)])).collect()) };
    let mut rows = vec![
        ("CVE", plain(advisory.cve.clone().unwrap_or_default())),
        ("State", plain(advisory.state.name().to_string())),
        ("Severity", plain(advisory.severity.map(|severity| severity.name().to_string()).unwrap_or_default())),
        ("Score", lines(advisory.cvss.iter().filter_map(|(version, score)| score.score.map(|number| if score.vector.is_empty() { format!("{number:.1}, CVSS {version}") } else { format!("{number:.1}, {}", score.vector) })).collect())),
        ("Description", plain(if advisory.described { "Written, on the forge" } else { "None" }.to_string())),
        ("Weaknesses", lines(advisory.weaknesses.iter().map(|weakness| format!("{} {}", weakness.id, weakness.name).trim().to_string()).collect())),
        ("Versions", lines(advisory.affected.iter().map(|affected| format!("{} ({}): {} → {}", if affected.package.is_empty() { "?" } else { &affected.package }, if affected.ecosystem.is_empty() { "?" } else { &affected.ecosystem }, if affected.vulnerable.is_empty() { "?" } else { &affected.vulnerable }, if affected.patched.is_empty() { "?" } else { &affected.patched })).collect())),
        ("Credits", Cell::Of(crate::views::credits(advisory))),
    ];
    rows.push((PULLS, plain(linked.as_ref().map_or("not known".into(), |linked| linked.pulls(advisory)))));
    if let Some(comments) = advisory.comments {
        rows.push(("Comments", plain(comments.to_string())));
    }
    rows.push(("Created", plain(advisory.created.get(..10).unwrap_or_default().to_string())));
    rows.push(("Updated", plain(advisory.updated.get(..10).unwrap_or_default().to_string())));
    let missing = advisory.missing();
    let checks = [("CVE", Check::Cve), ("Severity", Check::Severity), ("Score", Check::Score), ("Description", Check::Description), ("Weaknesses", Check::Weakness), ("Versions", Check::Versions), ("Credits", Check::Credits)];
    let rows = rows
        .into_iter()
        .map(|(name, cell)| {
            // Colour each key by its check: good if it passes, a warning if it is in progress,
            // bad if it fails. Keys without a check stay plain.
            let hued = |text: &str, state: Going| vec![Node::Said { text: name.into(), title: Some(text.to_string()), state }];
            let key = match checks.iter().find(|(row, _)| *row == name).map(|(_, check)| *check) {
                Some(check) if advisory.partly(check) => hued(&format!("In progress: {}", check.missing()), Going::Warn),
                Some(check) if missing.contains(&check) => hued(check.missing(), Going::Bad),
                Some(_) => hued("Done", Going::Good),
                None if name == "State" => match advisory.state {
                    State::Triage => hued("Reported, not yet accepted", Going::Bad),
                    State::Draft => hued("In draft, not yet published", Going::Warn),
                    State::Published => hued("Published", Going::Good),
                    State::Closed | State::Withdrawn => vec![Node::Muted(name.into())],
                },
                // What they did is not known from their state.
                None if name == PULLS => hued(views::FIX, Going::Quiet),
                None => vec![Node::Muted(name.into())],
            };
            vec![Cell::Head(key), cell]
        })
        .collect();
    page.push(Node::Table(Table { look: TableLook::Plain, name: "advisory".into(), head: vec![Head::text(""), Head::text("")], rows, ..Table::default() }));
    page
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inputs::tests::inputs;
    use crate::tests::FORGE;

    #[test]
    fn an_advisory_has_a_page() {
        let mut given = crate::tests::given();
        given["cve_id"] = serde_json::json!(null);
        let advisories = Advisories { unpublished: true, generated: "2099-02-02T10:20:30Z".into(), advisories: vec![Advisory::of_forge(&given, FORGE, "acme/widget").unwrap()], ..Advisories::default() };
        let id = "GHSA-abcd-1234-wxyz";
        let of = |id: &str, advisories: &Advisories, linked: Linked| page(id, &inputs(advisories.clone(), Linked { generated: advisories.generated.clone(), ..linked }));
        let (title, shown) = of(id, &advisories, Linked::default());
        assert_eq!(title, "Security / Advisory / GHSA-abcd-1234-wxyz");
        assert!(matches!(&shown[0], Node::Section { name, .. } if name == "subtitle"), "{:?}", shown[0]);
        // Each field is there, its key coloured by whether it is what the advisory needs.
        let row = |shown: &View, name: &str| {
            let Some(Node::Table(table)) = shown.iter().find(|node| matches!(node, Node::Table(table) if table.name == "advisory")) else { panic!("{shown:?}") };
            table.rows.iter().map(|row| format!("{row:?}")).find(|row| row.contains(name)).unwrap()
        };
        let key = |name: &str| {
            let Some(Node::Table(table)) = shown.iter().find(|node| matches!(node, Node::Table(table) if table.name == "advisory")) else { panic!("{shown:?}") };
            let of = |row: &&Vec<Cell>| matches!(&row[0], Cell::Head(key) if matches!(&key[..], [Node::Said { text, .. }] if text == name));
            let Some(Cell::Head(key)) = table.rows.iter().find(of).map(|row| &row[0]) else { panic!("{name}: {:?}", table.rows) };
            let [Node::Said { title, state, .. }] = &key[..] else { panic!("{key:?}") };
            (title.clone().unwrap_or_default(), *state)
        };
        assert!(row(&shown, "Linked pull requests").contains("\"none\""));
        assert!(format!("{shown:?}").contains("Collected: advisories 2099-02-02 10:20 UTC, issues and pull requests "), "{shown:?}");
        // What names it is told as it is, with no colour, as what it did is not known.
        let links = Linked { links: [(id.to_string(), vec![linked::Item { number: 10, pull: true, state: linked::State::Merged, ..linked::Item::default() }])].into(), ..Linked::default() };
        let pulls = row(&of(id, &advisories, links).1, "Linked pull requests");
        assert!(pulls.contains("\"1 merged\"") && pulls.contains(views::FIX) && pulls.matches("state: ").count() == 1 && pulls.contains("state: Quiet"), "{pulls}");
        assert_eq!((key("CVE"), key("Severity"), key("State").1), (("It has no CVE.".into(), Going::Bad), ("Done".into(), Going::Good), Going::Warn));
        // One that was not collected, one that could not be read, and none that could.
        let said = |advisories: &Advisories, id: &str| format!("{:?}", of(id, advisories, Linked::default()).1);
        let other = "GHSA-zzzz-zzzz-zzzz";
        assert!(said(&advisories, other).contains("This advisory is not in the collected advisories.\""));
        // What names the CVE of one that is not here is not known.
        assert!(said(&advisories, id).contains("No issue or pull request names this advisory.") && said(&advisories, other).contains("Its CVE is not known here"));
        assert!(said(&Advisories { advisories: Vec::new(), ..advisories.clone() }, other).contains("the token they were fetched with may not see them"));
        let partly = Advisories { skipped: 2, unreadable: vec!["GHSA-yyyy-yyyy-yyyy".into()], ..advisories.clone() };
        assert!(said(&partly, "GHSA-yyyy-yyyy-yyyy").contains("This advisory could not be read"));
        assert!(said(&partly, other).contains("2 could not be read, and it may be one of them"));
        let public = said(&Advisories { unpublished: false, ..partly.clone() }, "GHSA-yyyy-yyyy-yyyy");
        assert!(public.contains("Only published ones are collected here") && !public.contains("This advisory could not be read"), "{public}");
        // What cannot be read is said to be unknown, in each place that it is of.
        let why = |what: &str| Box::new(Node::problem(format!("WHY {what}")));
        let mut unread = inputs(advisories.clone(), Linked::default());
        (unread.linked, unread.labels) = (Err(why("linked")), Err(why("labels")));
        let (_, shown) = page(id, &unread);
        assert!(shown.contains(&why("linked")) && shown.contains(&why("labels")) && row(&shown, "Linked pull requests").contains("\"not known\""), "{shown:?}");
        unread.advisories = Err(why("advisories"));
        assert!(page(id, &unread).1.contains(&why("advisories")));
        assert_eq!(href("GHSA-a"), "#/security?advisory=GHSA-a");
    }

    #[test]
    fn an_advisory_shows_its_labels() {
        let labels: crusti_sdk::labels::Labels = serde_json::from_value(serde_json::json!({
            "labels": [{"name": "review:ok", "about": "Read through.", "on": ["security/advisory"], "color": "2da44e"}],
            "given": [{"kind": "security/advisory", "id": "GHSA-a", "label": "review:ok", "by": "reviewer1", "at": "2099-01-02"}],
        }))
        .unwrap();
        let labels = Ok(std::rc::Rc::new(labels));
        assert_eq!(labels_line(&labels, "GHSA-a")[1], Node::Line(vec![Node::Tag { text: "review:ok".into(), title: "Read through. Given by reviewer1 on 2099-01-02.".into(), color: Some("2da44e".into()) }]));
        assert_eq!(labels_line(&labels, "GHSA-b")[1], Node::Line(vec![Node::Muted("None".into())]));
        // That it has none is said only if they are known.
        let why = Node::note("WHY");
        assert_eq!(labels_line(&Err(Box::new(why.clone())), "GHSA-a")[1], why);
    }
}
