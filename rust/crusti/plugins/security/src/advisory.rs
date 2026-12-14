//! The page for one advisory: its labels, what the forge reports about it, what it still needs
//! before it can be published, and the issues and pull requests that name it. If the advisory is
//! in a security release, the page also shows the fix's progress: the pull request that fixes it
//! on each line, and where each fix is on the branches.

use super::branches;
use super::inputs::{File, Input, Inputs};
use super::linked::{self, Linked};
use super::releases::{self, Entry, Lifecycle, MAIN, Release, Releases};
use super::verdict::{self, Complete, Evidence, Is, Mark, Verdict};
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
    let evidence = Evidence::of(inputs);
    let lifecycle = inputs.releases.as_ref().ok().map(|releases| (&**releases, releases.lifecycle(id)));
    // Its release's verdict if it is in one, else what is known of it alone.
    let (verdict, complete) = match lifecycle {
        Some((releases, Lifecycle::Included(release, at, _))) => {
            let verdict = verdict::of(releases, release, &evidence);
            let complete = verdict.rows[at].advisory.clone();
            (Some(verdict), complete)
        }
        _ => (None, verdict::complete(lifecycle.map(|(releases, _)| releases), &evidence, id, None)),
    };
    // What is on the branches is asked only for one in a release that is made from some.
    let tracked = matches!(lifecycle, Some((_, Lifecycle::Included(release, ..))) if release.tracked());
    let mut page = inputs.warnings(tracked);
    // The summary first, then its progress, then the labels, then the forge's details.
    if let Some(summary) = advisory.map(|advisory| advisory.summary.clone()).filter(|summary| !summary.is_empty()) {
        page.push(Node::Section { name: "subtitle".into(), of: vec![Node::Headline(vec![Node::Text(summary)])] });
    }
    match lifecycle {
        None => page.extend(inputs.said(File::Releases)),
        Some(_) if evidence.loading => page.push(crate::plugin::waiting()),
        Some((releases, lifecycle)) => {
            if matches!(lifecycle, Lifecycle::Included(release, ..) if release.tracked()) {
                page.extend([File::Branches, File::Patches].into_iter().filter_map(|file| inputs.note(file).cloned()));
            }
            page.push(Node::Table(grid(releases, lifecycle, id, verdict.as_ref(), &complete)));
            if let Some(note) = lifecycle.note() {
                page.push(Node::Line(vec![Node::Muted("Note: ".into()), Node::Text(note.to_string())]));
            }
        }
    }
    // The labels that sign it off, under the squares they turn green.
    page.extend(labels_line(&inputs.labels, id));
    match (advisory, &inputs.advisories) {
        (Some(advisory), _) => {
            let entry = match lifecycle {
                Some((_, Lifecycle::Included(_, _, entry))) => Some(entry),
                _ => None,
            };
            page.extend(about(advisory, entry, &complete, &inputs.linked));
        }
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
    if let (Some((releases, Lifecycle::Included(release, at, entry))), Some(verdict), false) = (lifecycle, &verdict, evidence.loading) {
        page.extend(fixed(releases, release, at, entry, verdict, &evidence));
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

/// The progress table. For an entry in a release, it shows the entry's row from the release
/// page. Otherwise it shows only the squares for the advisory's own checks.
fn grid(releases: &Releases, lifecycle: Lifecycle, id: &str, verdict: Option<&Verdict>, complete: &Complete) -> Table {
    let release_link = |release: &Release, text: String| Node::Link(Link { href: Some(releases::href_of(&release.slug)), text, ..Link::default() });
    let alone = Release::default();
    let (release, label, marks) = match (lifecycle, verdict) {
        (Lifecycle::Included(release, at, _), Some(verdict)) => (release, vec![release_link(release, format!("{} #{}", release.name, at + 1))], releases::marks(&verdict.rows[at])),
        (Lifecycle::Dropped(release, _), _) => (&alone, vec![Node::Said { text: "dropped".into(), title: None, state: Going::Bad }, Node::Muted(" from ".into()), release_link(release, release.name.clone())], releases::marks_of(complete)),
        (Lifecycle::NotIncluded(_), _) => (&alone, vec![Node::Said { text: "not included".into(), title: Some("Left out of every release".into()), state: Going::Quiet }], releases::marks_of(complete)),
        _ => (&alone, vec![Node::Said { text: "pending".into(), title: Some("Not yet assigned to a release".into()), state: Going::Warn }], releases::marks_of(complete)),
    };
    // Outside a release, only the advisory's own checks are among the columns shown.
    let keys = releases::keys(release);
    let chosen: Vec<_> = releases::chosen(releases, &keys).into_iter().filter(|(at, _)| *at < marks.len()).collect();
    let marks = [marks];
    let mut head = vec![Head::text("")];
    head.extend(releases::heads(releases, release, &chosen, &marks));
    let mut row = vec![Cell::Head(label)];
    row.extend(chosen.iter().map(|(at, _)| releases::square(marks[0][*at], &format!("{id}: {}", releases::called(&keys[*at])), None)));
    Table { look: TableLook::Wide, name: "progress".into(), head, rows: vec![row], ..Table::default() }
}

/// The row of how many pull requests name an advisory.
const PULLS: &str = "Linked pull requests";

/// The forge's details for an advisory. Each key is coloured as its square is.
fn about(advisory: &Advisory, entry: Option<&Entry>, complete: &Complete, linked: &Input<Linked>) -> View {
    let (included, requested) = (entry.is_some(), entry.and_then(|entry| entry.cve_requested.as_deref()));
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
        ("CVE", plain(advisory.cve.clone().or(requested.map(|when| format!("requested {when}"))).unwrap_or_default())),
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
    let checks = [("CVE", Check::Cve), ("Severity", Check::Severity), ("Score", Check::Score), ("Description", Check::Description), ("Weaknesses", Check::Weakness), ("Versions", Check::Versions), ("Credits", Check::Credits)];
    let rows = rows
        .into_iter()
        .map(|(name, cell)| {
            let mark = match checks.iter().find(|(row, _)| *row == name) {
                Some((_, check)) => Some(complete.check(*check)),
                None => (name == "State").then(|| state_of(advisory, included, complete)),
            };
            let said = match mark.and_then(|mark| Some((mark.is.going()?, mark.sentence()))) {
                Some((state, why)) => Node::Said { text: name.into(), title: Some(capital(&why)), state },
                // What they did is not known from their state.
                None if name == PULLS => Node::Said { text: name.into(), title: Some(views::FIX.into()), state: Going::Quiet },
                // Keys with no check stay plain.
                None => Node::Muted(name.into()),
            };
            vec![Cell::Head(vec![said]), cell]
        })
        .collect();
    page.push(Node::Table(Table { look: TableLook::Plain, name: "advisory".into(), head: vec![Head::text(""), Head::text("")], rows, ..Table::default() }));
    page
}

/// A sentence with a capital to start it.
fn capital(of: &str) -> String {
    let mut rest = of.chars();
    rest.next().map(|first| first.to_uppercase().chain(rest).collect()).unwrap_or_default()
}

/// What its state on the forge says: for one in a release, whether it is what the release needs,
/// else how far it is from being published.
fn state_of(advisory: &Advisory, included: bool, complete: &Complete) -> Mark {
    match advisory.state {
        _ if included => complete.standing.clone(),
        State::Triage => Mark::new(Is::NotDone, "Reported, not yet accepted"),
        State::Draft => Mark::new(Is::InProgress, "In draft, not yet published"),
        State::Published => Mark::new(Is::Done, "Published"),
        State::Closed | State::Withdrawn => Mark::new(Is::NotNeeded, ""),
    }
}

/// The fix's progress in its release.
fn fixed(releases: &Releases, release: &Release, at: usize, entry: &Entry, verdict: &Verdict, evidence: &Evidence) -> View {
    let mut page = vec![Node::Heading { text: format!("In {}", release.name), tone: Tone::Plain, state: None, why: None, href: None }];
    let link = Link { href: Some(releases::href_of(&release.slug)), text: release.name.clone(), ..Link::default() };
    page.push(Node::Line(vec![Node::Muted(format!("Entry {} in ", at + 1)), Node::Link(link), Node::Muted(format!(", {}.", release.when().to_lowercase()))]));
    if let Some(impact) = &entry.impact {
        page.push(Node::Line(vec![Node::Muted("Affected when: ".into()), Node::Text(impact.clone())]));
    }
    // One row per line: the pull request that fixes the advisory there, and where the fix is
    // on the line's branch.
    let rows = verdict.rows[at]
        .lines
        .iter()
        .map(|on| {
            let line = on.line.as_str();
            let number = Release::pull_on(entry, line);
            let pull = match number {
                Some(number) => {
                    let mut said = vec![Node::Link(releases.pull(number))];
                    if let Some(known) = &evidence.branches.file {
                        said.push(branches::state_of(known, number));
                    }
                    said
                }
                None if !release.wants(entry, line) => vec![Node::Muted("not affected".into())],
                None => vec![Node::Said { text: "none yet".into(), title: None, state: Going::Bad }],
            };
            let branch = verdict.stacks.iter().find(|stack| stack.line == line).and_then(|stack| stack.branch);
            let mut place: View = branch.map(|branch| Node::Link(Link { href: Some(branches::href_of(&branch.name)), text: branch.name.clone(), ..Link::default() })).into_iter().collect();
            let text = match on.at.as_slice() {
                _ if on.mark.is == Is::NotNeeded => "–".to_string(),
                [(place, _)] => format!("patch {}", place + 1),
                [] if on.mark.is == Is::Done => "done".into(),
                [] if on.mark.is == Is::NotDone => "missing".into(),
                [] => "not known".into(),
                several => format!("patches {}", several.iter().map(|(place, _)| (place + 1).to_string()).collect::<Vec<_>>().join(", ")),
            };
            if !place.is_empty() {
                place.push(Node::Text(" ".into()));
            }
            place.push(Node::Said { text, title: Some(on.mark.sentence()), state: on.mark.is.going().unwrap_or_default() });
            vec![Cell::Head(vec![Node::Text(if line == MAIN { "main (fix)".into() } else { line.to_string() })]), Cell::Of(pull), Cell::Of(place)]
        })
        .collect();
    page.push(Node::Table(Table { look: TableLook::Wide, name: "lines".into(), head: ["Line", "Pull request", "Branch"].into_iter().map(Head::text).collect(), rows, ..Table::default() }));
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
        assert_eq!((key("CVE"), key("Severity"), key("State").1), (("It has no CVE.".into(), Going::Bad), ("Done.".into(), Going::Good), Going::Warn));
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
    fn an_advisory_has_a_page_with_its_release() {
        use crate::branches::{Branches, tests as made};
        use std::rc::Rc;
        const TIME: &str = "2099-02-02T10:20:30Z";
        let releases = Releases { generated: TIME.into(), ..made::releases() };
        let known = Branches::of_forge(&releases, made::fetched(), TIME).unwrap();
        let id = "GHSA-aaaa-aaaa-aaaa";
        let advisory = Advisory { id: id.into(), ..Advisory::of_forge(&crate::tests::given(), FORGE, "acme/widget").unwrap() };
        let advisories = Advisories { unpublished: true, generated: TIME.into(), advisories: vec![advisory], ..Advisories::default() };
        let mut all = inputs(advisories, Linked { generated: TIME.into(), ..Linked::default() });
        let patches = crate::patchset::Patches { generated: TIME.into(), releases: releases.digest(), ..Default::default() };
        (all.releases, all.branches, all.patches) = (Ok(Rc::new(releases)), Ok(Rc::new(known)), Ok(Rc::new(patches)));
        let (title, shown) = page(id, &all);
        assert_eq!(title, "Security / Advisory / GHSA-aaaa-aaaa-aaaa");
        // The summary comes first, then the progress squares, linked to the release.
        assert!(matches!(&shown[0], Node::Section { name, .. } if name == "subtitle"), "{:?}", shown[0]);
        let Node::Table(grid) = &shown[1] else { panic!("{:?}", shown[1]) };
        assert!(format!("{:?}", grid.rows).contains("Next #1"), "{:?}", grid.rows);
        // Each advisory check has its own square.
        assert!(grid.head.iter().any(|head| head.text == "versions") && grid.head.iter().any(|head| head.text == "CVE" && head.name == "branch"));
        let said = format!("{shown:?}");
        // Its state is as the release needs it.
        assert!(said.contains("title: Some(\"Is accepted.\")") && !said.contains("not yet published"), "{said}");
        assert!(said.contains("In Next") && said.contains("Entry 1 in") && said.contains("fixes/main") && said.contains("text: \"patch 1\"") && said.contains("pull/11"), "{said}");
        // One that is in no release and was not collected.
        let none = format!("{:?}", page("GHSA-zzzz-zzzz-zzzz", &all).1);
        assert!(none.contains("not in the collected advisories") && none.contains("\"pending\"") && !none.contains("In Next"), "{none}");
        // While a file that its release is made from is on its way, the rest is shown, and nothing
        // is said of its progress.
        all.branches = Err(Box::new(Node::Fetching("the branches".into())));
        let shown = page(id, &all).1;
        let said = format!("{shown:?}");
        assert!(shown.contains(&crate::plugin::waiting()) && said.contains("Vulnerability information") && !said.contains("In Next") && !said.contains("\"progress\""), "{said}");
        // Without it, the page says why its progress is not known.
        let why = Node::problem("WHY branches");
        all.branches = Err(Box::new(why.clone()));
        let shown = page(id, &all).1;
        assert!(shown.contains(&why) && format!("{shown:?}").contains("\"not known\""), "{shown:?}");
        // Without the releases, it is not said to be in none.
        let why = Node::problem("WHY releases");
        all.releases = Err(Box::new(why.clone()));
        let shown = page(id, &all).1;
        assert!(shown.contains(&why) && !format!("{shown:?}").contains("\"pending\""), "{shown:?}");
        assert_eq!((capital("érable"), capital("")), ("Érable".to_string(), String::new()));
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
