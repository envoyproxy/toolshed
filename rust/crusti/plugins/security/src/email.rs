//! A release's embargo email: the advance notice that lists its advisories. The release page
//! shows it in a dialog to copy, and offers it as an `.eml` file to open in a mail client. The
//! releases file can set the recipients and the templates.

use crate::releases::{Release, Releases};
use crate::inputs::{self, Inputs};
use crate::patchset::{NOT_READY, ask};
use crate::verdict::{self, Evidence, Is};
use crate::{Advisories, Advisory};
use crusti_sdk::file::{File, Saved};
use crusti_sdk::slot::Message;
use crusti_sdk::view::{Action, Node, View};
use serde::{Deserialize, Serialize};

/// The message that builds the `.eml` file.
pub const BUILD: &str = "security/email";

/// The email's recipients and templates, as the releases file sets them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// The addresses it goes to.
    pub to: Vec<String>,
    /// The subject. It can use `{release}`, `{target}`, `{embargo}` and `{count}`.
    pub subject: String,
    /// The body. It can use the same values as the subject, and `{advisories}`: the list of the
    /// release's advisories.
    pub body: String,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            to: Vec::new(),
            subject: "Security release {release}, planned for {target}".into(),
            body: "This is advance notice of the security release {release}, planned for {target}.\n\nThe details below are under embargo until the release. Do not share them.\n\nThe release fixes {count}:\n\n{advisories}\n".into(),
        }
    }
}

/// A value of the email, or that it is missing, as a gap that whoever reads it sees.
fn or_gap(value: &str, what: &str) -> String {
    if value.trim().is_empty() { format!("[{what} missing]") } else { value.into() }
}

/// One advisory's entry in the list: its id and CVE, summary, severity and score, and the
/// affected and fixed versions.
fn entry(advisory: &Advisory) -> String {
    let summary = or_gap(&advisory.summary, "summary");
    let mut text = match &advisory.cve {
        Some(cve) => format!("- {} ({cve}): {summary}", advisory.id),
        None => format!("- {}: {summary}", advisory.id),
    };
    let score = advisory.cvss.iter().find_map(|(version, score)| score.score.map(|number| format!(", CVSS {version} {number:.1}")));
    text.push_str(&format!("\n  Severity: {}{}", or_gap(advisory.severity.map_or("", |severity| severity.name()), "severity"), score.unwrap_or_default()));
    if advisory.affected.is_empty() {
        text.push_str("\n  Versions: [versions missing]");
    }
    for affected in &advisory.affected {
        text.push_str(&format!("\n  Versions: {} {}, fixed in {}", or_gap(&affected.package, "package"), or_gap(&affected.vulnerable, "affected versions"), or_gap(&affected.patched, "fixed version")));
    }
    text
}

/// The subject and body of the release's email.
pub fn text(releases: &Releases, release: &Release, advisories: Option<&Advisories>) -> (String, String) {
    let settings = releases.email.clone().unwrap_or_default();
    let find = |ghsa: &str| advisories?.advisories.iter().find(|advisory| advisory.id == ghsa);
    let list: Vec<String> = release
        .advisories
        .iter()
        .map(|written| find(&written.ghsa).map(entry).unwrap_or_else(|| format!("- {}: [details missing]", written.ghsa)))
        .collect();
    let count = match list.len() {
        1 => "1 vulnerability".to_string(),
        count => format!("{count} vulnerabilities"),
    };
    let target = release.target.clone().unwrap_or_else(|| "a date to be decided".into());
    let embargo = release.embargo(releases).map(|(from, _)| from).unwrap_or_default();
    let embargo = or_gap(&embargo, "embargo date");
    let values = [("release", release.name.as_str()), ("target", target.as_str()), ("embargo", embargo.as_str()), ("count", count.as_str())];
    let fill = |template: &str| values.iter().fold(template.to_string(), |text, (key, value)| text.replace(&format!("{{{key}}}"), value));
    (fill(&settings.subject), fill(&settings.body).replace("{advisories}", &list.join("\n\n")))
}

/// Whether a recipient, `<address>` or `<name> <<address>>`, can go in the email's header: it
/// has no line end or other control character, which could start a header of its own, and its
/// address is ASCII.
pub fn is_recipient(to: &str) -> bool {
    let address = to.rsplit_once('<').map_or(to, |(_, address)| address.trim_end().trim_end_matches('>'));
    !address.trim().is_empty() && address.is_ascii() && !to.chars().any(char::is_control)
}

/// Text as it can be in a header: as it is if it is ASCII, else as RFC 2047 encoded words, each
/// on a line of its own, so no line is longer than 76 characters.
fn encoded(text: &str) -> String {
    if text.is_ascii() {
        return text.into();
    }
    let mut words = vec![String::new()];
    for c in text.chars() {
        if words.last().is_some_and(|word| word.len() + c.len_utf8() > 39) {
            words.push(String::new());
        }
        words.last_mut().expect("there is one").push(c);
    }
    words.iter().map(|word| format!("=?UTF-8?B?{}?=", crusti_sdk::file::encode(word.as_bytes()))).collect::<Vec<_>>().join("\r\n ")
}

/// A recipient as it is in the header. Only its name can be encoded.
fn addressed(to: &str) -> String {
    match to.rsplit_once('<') {
        Some((name, address)) if !name.is_ascii() => format!("{} <{address}", encoded(name.trim().trim_matches('"'))),
        _ => to.into(),
    }
}

/// Why there is nothing to make the email from, if so: nothing is known of any advisory of the
/// release.
fn nothing(release: &Release, evidence: &Evidence) -> Option<String> {
    if release.advisories.is_empty() {
        return Some("This release has no advisories.".into());
    }
    let Some(advisories) = evidence.advisories.file.as_deref() else { return Some(evidence.advisories.mark.sentence()) };
    let known = release.advisories.iter().any(|written| advisories.advisories.iter().any(|advisory| advisory.id == written.ghsa));
    (!known).then(|| format!("{} has none of this release's advisories.", inputs::File::Advisories.path()))
}

/// The recipients that can go in the email's header.
fn recipients(releases: &Releases) -> Vec<String> {
    releases.email.iter().flat_map(|email| &email.to).filter(|to| is_recipient(to)).cloned().collect()
}

/// Whether the release is as it should be, and the email says nothing wrong and lacks nothing. Each
/// advisory must be as `verdict::standing` says, and no label overrides that here.
fn complete(releases: &Releases, release: &Release, evidence: &Evidence) -> bool {
    let settings = releases.email.clone().unwrap_or_default();
    let embargo = release.embargo(releases).is_some() || ![&settings.subject, &settings.body].iter().any(|text| text.contains("{embargo}"));
    let whole = |advisory: &Advisory| {
        let versions = advisory.affected.iter().all(|affected| [&affected.package, &affected.vulnerable, &affected.patched].iter().all(|text| !text.trim().is_empty()));
        verdict::standing(advisory).is <= Is::Done && !advisory.summary.trim().is_empty() && advisory.severity.is_some() && !advisory.affected.is_empty() && versions
    };
    let its = release.released.is_none()
        && embargo
        && recipients(releases).len() == settings.to.len()
        && [&evidence.releases, &evidence.every].iter().all(|mark| mark.is <= Is::Done)
        && release.advisories.iter().all(|written| evidence.advisory(&written.ghsa).is_ok_and(whole));
    verdict::finished(releases, release, evidence, its)
}

/// The email as an `.eml` file: headers, then the body, with CRLF line ends.
fn eml(to: &[String], subject: &str, body: &str) -> String {
    let mut headers = Vec::new();
    if !to.is_empty() {
        headers.push(format!("To: {}", to.iter().map(|to| addressed(to)).collect::<Vec<_>>().join(",\r\n ")));
    }
    // Header values must be one line.
    headers.push(format!("Subject: {}", encoded(&subject.replace(['\r', '\n'], " "))));
    headers.extend(["MIME-Version: 1.0".to_string(), "Content-Type: text/plain; charset=utf-8".to_string(), "Content-Transfer-Encoding: 8bit".to_string(), "X-Unsent: 1".to_string()]);
    format!("{}\r\n\r\n{}", headers.join("\r\n"), body.replace("\r\n", "\n").replace('\n', "\r\n"))
}

#[derive(Deserialize)]
struct Asked {
    release: String,
}

/// Builds the `.eml` file for a press of the dialog's download button. If it is not complete, its
/// name says so. None while the files load.
pub fn build(message: &Message) -> Option<Saved> {
    let asked = Asked::deserialize(&message.args).ok()?;
    let inputs = Inputs::at(&message.now);
    if [inputs::File::Releases, inputs::File::Advisories].into_iter().any(|file| inputs.loading(file)) {
        return None;
    }
    let Ok(releases) = &inputs.releases else { return Some(Saved::Error(inputs.relied(inputs::File::Releases).sentence())) };
    let evidence = Evidence::of(&inputs);
    let Some(release) = releases.find(&asked.release) else { return Some(Saved::Error(format!("No release has the slug {}.", asked.release))) };
    if let Some(why) = nothing(release, &evidence) {
        return Some(Saved::Error(why));
    }
    let not_ready = if complete(releases, release, &evidence) { "" } else { NOT_READY };
    let (subject, body) = text(releases, release, evidence.advisories.file.as_deref());
    Some(File::text(format!("{}-embargo{not_ready}.eml", release.slug), "message/rfc822", eml(&recipients(releases), &subject, &body)).into())
}

/// The dialog's body: the recipients, the subject and body, and the `.eml` download. An email that
/// is not complete is shown once the reader asks for it (`anyway`). If there is nothing to make it
/// from, only why is said.
pub fn dialog(releases: &Releases, release: &Release, evidence: &Evidence, anyway: bool) -> View {
    if let Some(why) = nothing(release, evidence) {
        return vec![Node::note(why)];
    }
    if !anyway && !complete(releases, release, evidence) {
        return ask("Generate email anyway");
    }
    let (subject, body) = text(releases, release, evidence.advisories.file.as_deref());
    let to = recipients(releases);
    let mut view = Vec::new();
    if !to.is_empty() {
        view.push(Node::Line(vec![Node::Muted("To: ".into()), Node::Text(to.join(", "))]));
    }
    view.push(Node::Line(vec![Node::Muted("Subject: ".into()), Node::Text(subject)]));
    view.push(Node::Message(body));
    view.push(Node::Download { text: "Download as .eml".into(), title: Some("Opens in a mail client as a draft".into()), act: Action { name: BUILD.into(), args: serde_json::json!({"release": release.slug}) } });
    view
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::State;
    use crate::releases::Entry;
    use crusti_sdk::data::{Given, give};

    const NOW: &str = "2099-01-05T18:00:00Z";

    #[test]
    fn the_email_lists_the_advisories_with_their_versions() {
        let mut given = crate::tests::given();
        given["cve_id"] = serde_json::json!("CVE-2099-0001");
        let advisory = Advisory::of_forge(&given, crate::tests::FORGE, "acme/widget").unwrap();
        let advisories = Advisories { advisories: vec![advisory.clone()], ..Advisories::default() };
        let release = Release {
            name: "2099 January".into(),
            slug: "2099-01".into(),
            target: Some("2099-01-20".into()),
            embargo_days: Some(14),
            advisories: vec![Entry { ghsa: advisory.id.clone(), ..Entry::default() }, Entry { ghsa: "GHSA-9999-9999-9999".into(), ..Entry::default() }],
            ..Release::default()
        };
        let releases = Releases { releases: vec![release.clone()], ..Releases::default() };
        let (subject, body) = text(&releases, &release, Some(&advisories));
        assert_eq!(subject, "Security release 2099 January, planned for 2099-01-20");
        assert!(body.contains("fixes 2 vulnerabilities") && body.contains(&format!("- {} (CVE-2099-0001): ", advisory.id)) && body.contains("- GHSA-9999-9999-9999"), "{body}");
        assert!(body.contains("Versions: widget < 2.3.4, fixed in 2.3.4"), "{body}");
        let file = eml(&["list@example.org".into()], "a\nb", "one\ntwo\n");
        assert!(file.starts_with("To: list@example.org\r\nSubject: a b\r\n") && file.ends_with("\r\n\r\none\r\ntwo\r\n"), "{file}");
    }

    #[test]
    fn headers_are_ascii_and_one_recipient_is_one() {
        let to = ["Zoë Müller <zoe@example.org>".to_string(), "list@example.org".into()];
        let subject = format!("Sécurité {}", "é".repeat(60));
        let file = eml(&to, &subject, "body");
        let head = file.split("\r\n\r\n").next().unwrap();
        assert!(head.is_ascii() && head.lines().all(|line| line.len() <= 76), "{head}");
        assert!(head.starts_with("To: =?UTF-8?B?Wm/DqyBNw7xsbGVy?= <zoe@example.org>,\r\n list@example.org\r\nSubject: =?UTF-8?B?"), "{head}");
        for (to, is) in [("a@example.org", true), ("Zoë <a@example.org>", true), ("a@example.org\r\nBcc: b@example.org", false), ("a\tb@example.org", false), (" ", false), ("zoë@example.org", false), ("Zoe <>", false)] {
            assert_eq!(is_recipient(to), is, "{to:?}");
        }
        // The releases file cannot have one that is not.
        let config = |to: &str| crate::releases::Config { pulls: "acme/widget".into(), email: Some(Settings { to: vec![to.into()], ..Settings::default() }), ..Default::default() };
        assert!(Releases::of_config(config("a@example.org"), crate::tests::FORGE, "now").is_ok());
        assert!(Releases::of_config(config("a@example.org\nBcc: b@example.org"), crate::tests::FORGE, "now").is_err());
    }

    /// What the dialog shows as it opens, and once it is asked for the email anyway, and the file that
    /// a press of its button gives, or why there is none.
    fn made(releases: &Releases, advisories: Option<&Advisories>) -> (View, View, Result<File, String>) {
        give(crate::releases::RELEASES.0, "", Given::Loaded(serde_json::to_string(releases).unwrap()));
        give(crate::ADVISORIES.0, "", advisories.map_or(Given::Missing, |advisories| Given::Loaded(serde_json::to_string(advisories).unwrap())));
        let shown = |anyway| dialog(releases, &releases.releases[0], &Evidence::of(&Inputs::at(NOW)), anyway);
        let file = match build(&Message { args: serde_json::json!({"release": releases.releases[0].slug}), now: NOW.replace('Z', ".123Z") }) {
            Some(Saved::File(file)) => Ok(file),
            Some(Saved::Error(why)) => Err(why),
            None => panic!("not loaded"),
        };
        (shown(false), shown(true), file)
    }

    /// Whether the email is complete. If not, the dialog has one line and a button, and then what it
    /// has for one that is. The file's name says it, and its text does not. Gives the dialog too.
    fn finished(releases: &Releases, advisories: Option<&Advisories>) -> (bool, String) {
        let (first, then, file) = made(releases, advisories);
        let (file, whole) = (file.unwrap(), first == then);
        let shown = format!("{then:?}");
        assert!(shown.matches("Download {").count() == 1 && shown.contains("text: \"Download as .eml\"") && !shown.contains("Problem"), "{shown}");
        if !whole {
            assert_eq!(first, ask("Generate email anyway"));
        }
        assert_eq!(file.name, if whole { "2099-01-embargo.eml" } else { "2099-01-embargo-not-ready.eml" });
        assert!(!format!("{:?}", file.text).to_lowercase().contains("not ready"));
        (whole, shown)
    }

    /// What the dialog says if there is nothing to make an email from: one line, and no button.
    fn refused(releases: &Releases, advisories: Option<&Advisories>) -> String {
        let (first, then, file) = made(releases, advisories);
        let why = file.unwrap_err();
        assert!(first == then && first == [Node::note(why.clone())], "{first:?} {then:?}");
        why
    }

    #[test]
    fn a_press_waits_for_the_files() {
        let release = Release { name: "2099 January".into(), slug: "2099-01".into(), ..Release::default() };
        let releases = Releases { schema: crate::releases::SCHEMA, unpublished: true, generated: NOW.into(), releases: vec![release], ..Releases::default() };
        let press = Message { args: serde_json::json!({"release": "2099-01"}), now: NOW.into() };
        for kind in [crate::releases::RELEASES.0, crate::ADVISORIES.0] {
            give(crate::releases::RELEASES.0, "", Given::Loaded(serde_json::to_string(&releases).unwrap()));
            give(crate::ADVISORIES.0, "", Given::Missing);
            assert!(matches!(build(&press), Some(Saved::Error(_))));
            give(kind, "", Given::Loading);
            assert!(build(&press).is_none(), "{kind}");
        }
    }

    #[test]
    fn an_email_that_is_not_complete_is_made_if_it_is_asked_for() {
        let advisory = Advisory::of_forge(&crate::tests::given(), crate::tests::FORGE, "acme/widget").unwrap();
        let of = |advisory: &Advisory| Advisories { schema: crate::SCHEMA, unpublished: true, generated: NOW.into(), advisories: vec![advisory.clone()], ..Advisories::default() };
        let release = Release { name: "2099 January".into(), slug: "2099-01".into(), advisories: vec![Entry { ghsa: advisory.id.clone(), fix: Some(1), reviewed: true, landed: Some("2099-01-04".into()), ..Entry::default() }], ..Release::default() };
        // All that the release has to have is the email's own.
        let checks: Vec<crate::releases::Column> = serde_json::from_value(serde_json::json!([{"check": "cve"}])).unwrap();
        let mut advisory = Advisory { cve: Some("CVE-2099-0001".into()), ..advisory };
        advisory.state = State::Draft;
        let releases = |release: Release| Releases { schema: crate::releases::SCHEMA, generated: NOW.into(), checks: checks.clone(), releases: vec![release], ..Releases::default() };
        let whole = |releases: &Releases, advisories: &Advisories| finished(releases, Some(advisories)).0;
        assert!(whole(&releases(release.clone()), &of(&advisory)));
        for state in [State::Triage, State::Published, State::Closed, State::Withdrawn] {
            assert!(!whole(&releases(release.clone()), &of(&Advisory { state, ..advisory.clone() })), "{state:?}");
        }
        // A CVE that is requested is still to come, which the notice does not wait for. One that is
        // not even requested has failed.
        let requested = Release { advisories: vec![Entry { cve_requested: Some("2099-01-04".into()), ..release.advisories[0].clone() }], ..release.clone() };
        assert!(whole(&releases(requested), &of(&Advisory { cve: None, ..advisory.clone() })));
        assert!(!whole(&releases(release.clone()), &of(&Advisory { cve: None, ..advisory.clone() })));
        // Nor is one from advisories or releases that are old, or only the published ones.
        let old = "2099-01-03T10:00:00Z".to_string();
        assert!(!whole(&releases(release.clone()), &Advisories { generated: old.clone(), ..of(&advisory) }));
        assert!(!whole(&Releases { generated: old, ..releases(release.clone()) }, &of(&advisory)));
        assert!(!whole(&releases(release.clone()), &Advisories { unpublished: false, ..of(&advisory) }));
        // What the release's page asks for is asked for here too: that a review found no issues.
        let labels = |label: &str| give(crusti_sdk::core::LABELS, "", Given::Loaded(serde_json::json!({"schema": crusti_sdk::labels::SCHEMA, "generated": NOW, "given": [{"kind": crate::ADVISORY, "id": advisory.id, "label": label}]}).to_string()));
        labels("issues");
        let reviewed = Releases { review_issues: vec!["issues".into()], ..releases(release.clone()) };
        assert!(!whole(&reviewed, &of(&advisory)));
        labels("other");
        assert!(whole(&reviewed, &of(&advisory)));
        // A label that passes a public advisory elsewhere does not here.
        labels("pass");
        let passing = Releases { overrides: vec!["pass".into()], ..releases(release.clone()) };
        assert!(!whole(&passing, &of(&Advisory { state: State::Published, ..advisory.clone() })));
        // Nor is one that says it is planned for a day that has passed. Today has not.
        let on = |target: &str| whole(&releases(Release { target: Some(target.into()), ..release.clone() }), &of(&advisory));
        assert!(!on("2099-01-04") && on("2099-01-05"));
        // An entry left out of the release is not in the list, and one that is out needs no notice.
        assert!(!whole(&releases(Release { problems: vec!["Entry 2 has no advisory, so it is left out.".into()], ..release.clone() }), &of(&advisory)));
        assert!(!whole(&releases(Release { released: Some("2099-01-05".into()), ..release.clone() }), &of(&advisory)));
        // There is nothing to make it from if none of its advisories is there.
        assert!(refused(&releases(release.clone()), None).contains("security/advisories.json"));
        let other = Advisory { id: "GHSA-9999-9999-9999".into(), ..advisory.clone() };
        assert_eq!(refused(&releases(release.clone()), Some(&of(&other))), "security/advisories.json has none of this release's advisories.");
        assert_eq!(refused(&releases(Release { advisories: Vec::new(), ..release.clone() }), Some(&of(&advisory))), "This release has no advisories.");
        // What is missing is a gap in its text that can be seen.
        let gaps = |releases: &Releases, advisory: &Advisory, gaps: &[&str]| {
            let (whole, shown) = finished(releases, Some(&of(advisory)));
            assert!(!whole && gaps.iter().all(|gap| shown.contains(gap)), "{gaps:?}: {shown}");
        };
        let more = Release { advisories: vec![release.advisories[0].clone(), Entry { ghsa: other.id.clone(), ..Entry::default() }], ..release.clone() };
        gaps(&releases(more), &advisory, &["- GHSA-9999-9999-9999: [details missing]"]);
        gaps(&releases(release.clone()), &Advisory { summary: String::new(), ..advisory.clone() }, &["[summary missing]"]);
        gaps(&releases(release.clone()), &Advisory { severity: None, ..advisory.clone() }, &["Severity: [severity missing]"]);
        gaps(&releases(release.clone()), &Advisory { affected: Vec::new(), ..advisory.clone() }, &["Versions: [versions missing]"]);
        let mut hollow = advisory.clone();
        hollow.affected[0].patched.clear();
        gaps(&releases(release.clone()), &hollow, &["fixed in [fixed version missing]"]);
        (hollow.affected[0].package, hollow.affected[0].vulnerable) = Default::default();
        gaps(&releases(release.clone()), &hollow, &["Versions: [package missing] [affected versions missing], fixed in [fixed version missing]"]);
        let dated = Releases { email: Some(Settings { subject: "Embargo from {embargo}".into(), ..Settings::default() }), ..releases(release.clone()) };
        gaps(&dated, &advisory, &["Embargo from [embargo date missing]"]);
        // What could start a header of its own is never in the file.
        let to = Releases { email: Some(Settings { to: vec!["a@example.org".into(), "b@example.org\r\nX-Other: c".into()], ..Settings::default() }), ..releases(release.clone()) };
        assert!(!whole(&to, &of(&advisory)));
        let file = made(&to, Some(&of(&advisory))).2.unwrap().text.unwrap();
        assert!(file.starts_with("To: a@example.org\r\nSubject") && !file.contains("X-Other"), "{file}");
    }
}
