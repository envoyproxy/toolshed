//! A release's embargo email: the advance notice that lists its advisories. The release page
//! shows it in a dialog to copy, and offers it as an `.eml` file to open in a mail client. The
//! releases file can set the recipients and the templates.

use crate::releases::{Entry, Release, Releases};
use crate::inputs::{self, Inputs};
use crate::patchset::{ANYWAY, NOT_READY, Patches, ask};
use crate::verdict::{self, Evidence, Is};
use crate::{Advisories, Advisory};
use crusti_sdk::file::{File, Saved};
use crusti_sdk::slot::Message;
use crusti_sdk::view::{Action, Link, LinkLook, Node, View};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The message that builds the `.eml` file.
pub const BUILD: &str = "security/email";

/// The email's recipients and templates, as the releases file sets them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// The addresses it goes to.
    pub to: Vec<String>,
    /// The subject. It can use `{release}`, `{target}`, `{date}`, `{time}`, `{embargo}`,
    /// `{count}`, `{number}` and `{severity}`.
    pub subject: String,
    /// The body. It can use the same values as the subject, and `{advisories}`: the list of the
    /// release's advisories, `{versions}`: the versions that fix them, `{branches}`: the release's
    /// lines, and `{signers}`: its fix lead and release manager.
    pub body: String,
    /// Each advisory in `{advisories}`. It can use `{ghsa}`, `{cve}`, `{title}`, `{severity}`,
    /// `{score}`, `{vector}`, `{versions}`, and `{patch}` and `{subject}`: the file name of the
    /// patch that fixes it, and what `git am` says as it applies it. Empty for one with all of
    /// those, as a list.
    pub advisory: String,
    /// The time of day of the release, as `{time}` says it.
    pub time: String,
    /// What a line is called in `{branches}`, with `{line}`. main is always main.
    pub branch: String,
    /// The names of people, by their handle, for `{signers}`.
    pub people: BTreeMap<String, String>,
    /// Whether the release's patch set goes with it, as an attachment, made as the patch set's
    /// download makes it. The email is then complete only if the patch set is.
    pub attach: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            to: Vec::new(),
            subject: "Security release {release}, planned for {target}".into(),
            body: "This is advance notice of the security release {release}, planned for {target}.\n\nThe details below are under embargo until the release. Do not share them.\n\nThe release fixes {count}:\n\n{advisories}\n".into(),
            advisory: String::new(),
            time: String::new(),
            branch: "{line}".into(),
            people: BTreeMap::new(),
            attach: false,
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

/// A template with each `{key}` in it replaced by its value, in one pass, so nothing in a value
/// is taken for a key. A `{` that starts no key is kept as it is.
fn filled(template: &str, values: &[(&str, &str)]) -> String {
    let mut text = String::new();
    let mut rest = template;
    while let Some(at) = rest.find('{') {
        text.push_str(&rest[..at]);
        rest = &rest[at..];
        let key = rest[1..].find('}').map(|end| &rest[1..=end]);
        match key.and_then(|key| values.iter().find(|(name, _)| *name == key).map(|(_, value)| (key, value))) {
            Some((key, value)) => {
                text.push_str(value);
                rest = &rest[key.len() + 2..];
            }
            None => {
                text.push('{');
                rest = &rest[1..];
            }
        }
    }
    text.push_str(rest);
    text
}

/// A word with its first letter in upper case.
fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// The first CVSS score of an advisory that has a number: the number and its vector.
fn scored(advisory: &Advisory) -> Option<(f64, &str)> {
    advisory.cvss.iter().find_map(|(_, score)| score.score.map(|number| (number, score.vector.as_str())))
}

/// An advisory's CVE, or why there is none yet.
fn cve_of(advisory: &Advisory, written: &Entry) -> String {
    match (&advisory.cve, &written.cve_requested) {
        (Some(cve), _) => cve.clone(),
        (None, Some(_)) => "[CVE requested]".into(),
        (None, None) => "[CVE missing]".into(),
    }
}

/// The patches that fix an advisory, on the release's lines: their file names, and the subjects
/// that `git am` says as it applies them. Each once, as the lines most often have the same.
fn patched(release: &Release, set: &str, patches: Option<&Patches>, advisory: &Advisory) -> (Vec<String>, Vec<String>) {
    let (mut names, mut subjects) = (Vec::new(), Vec::new());
    let lines = patches.iter().flat_map(|patches| &patches.lines).filter(|line| line.set == set && release.lines().any(|name| name == line.line));
    for patch in lines.flat_map(|line| &line.patches).filter(|patch| patch.fixes(&advisory.id, advisory.cve.as_deref())) {
        for (all, value) in [(&mut names, patch.name.clone()), (&mut subjects, patch.subject())] {
            if !all.contains(&value) {
                all.push(value);
            }
        }
    }
    (names, subjects)
}

/// One advisory as the releases file's template for each says it (`Settings::advisory`).
fn templated(template: &str, advisory: &Advisory, written: &Entry, (names, subjects): &(Vec<String>, Vec<String>)) -> String {
    let (score, vector) = scored(advisory).map_or((or_gap("", "score"), or_gap("", "vector")), |(number, vector)| (format!("{number:.1}"), or_gap(vector, "vector")));
    let severity = or_gap(&advisory.severity.map(|severity| capital(severity.name())).unwrap_or_default(), "severity");
    let versions = if advisory.affected.is_empty() {
        "[versions missing]".to_string()
    } else {
        advisory.affected.iter().map(|affected| format!("{} {}, fixed in {}", or_gap(&affected.package, "package"), or_gap(&affected.vulnerable, "affected versions"), or_gap(&affected.patched, "fixed version"))).collect::<Vec<_>>().join("; ")
    };
    let values = [
        ("ghsa", advisory.id.as_str()),
        ("cve", &cve_of(advisory, written)),
        ("title", &or_gap(&advisory.summary, "summary")),
        ("severity", &severity),
        ("score", &score),
        ("vector", &vector),
        ("versions", &versions),
        ("patch", &or_gap(&names.join(", "), "patch")),
        ("subject", &or_gap(&subjects.join("\n"), "subject")),
    ];
    filled(template, &values)
}

/// A date, `YYYY-MM-DD`, in words, as `12th January 2027`. As it is if it is not one.
fn in_words(date: &str) -> String {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let parts: Vec<u32> = date.splitn(3, '-').filter_map(|part| part.parse().ok()).collect();
    let [year, month, day] = parts[..] else { return date.into() };
    let Some(name) = month.checked_sub(1).and_then(|at| MONTHS.get(at as usize)) else { return date.into() };
    let suffix = match (day % 10, day % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{day}{suffix} {name} {year}")
}

/// A version's numbers, to order versions by.
fn numbers(version: &str) -> Vec<u64> {
    version.trim_start_matches(['v', 'V']).split('.').map(|part| part.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)).collect()
}

/// The versions that fix the release's advisories, newest first, as a list. Each advisory's
/// fixed versions are its affected entries' `patched`, one or more each, comma separated.
fn versions(found: &[&Advisory]) -> String {
    // Versions are written with commas, spaces or both between them, and some with a `v`.
    let words = found.iter().flat_map(|advisory| &advisory.affected).flat_map(|affected| affected.patched.split([',', ' ', '\t', '\n']));
    let mut all: Vec<String> = words
        .map(|word| word.trim().trim_start_matches(['v', 'V']).trim_end_matches(['.', ';', ')']).to_string())
        .filter(|version| version.starts_with(|c: char| c.is_ascii_digit()) && version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')))
        .collect();
    all.sort_by(|a, b| numbers(b).cmp(&numbers(a)).then_with(|| a.cmp(b)));
    all.dedup();
    if all.is_empty() { "[versions missing]".into() } else { all.iter().map(|version| format!("- {version}")).collect::<Vec<_>>().join("\n") }
}

/// The release's fix lead and release manager, each as `Name (@handle)` if the email's settings
/// name them, else `@handle`, a line each.
fn signers(settings: &Settings, release: &Release) -> Vec<String> {
    let mut handles: Vec<&str> = [&release.fix_lead, &release.release_manager].into_iter().flatten().map(|handle| handle.trim().trim_start_matches('@')).filter(|handle| !handle.is_empty()).collect();
    handles.dedup();
    handles.iter().map(|handle| settings.people.get(*handle).map_or(format!("@{handle}"), |name| format!("{name} (@{handle})"))).collect()
}

/// The subject and body of the release's email.
pub fn text(releases: &Releases, release: &Release, advisories: Option<&Advisories>, patches: Option<&Patches>) -> (String, String) {
    let settings = releases.email.clone().unwrap_or_default();
    let set = release.set.clone().or_else(|| releases.sets.first().map(|set| set.name.clone())).unwrap_or_default();
    let find = |ghsa: &str| advisories?.advisories.iter().find(|advisory| advisory.id == ghsa);
    let found: Vec<&Advisory> = release.advisories.iter().filter_map(|written| find(&written.ghsa)).collect();
    let list: Vec<String> = release
        .advisories
        .iter()
        .map(|written| match find(&written.ghsa) {
            Some(advisory) if settings.advisory.is_empty() => entry(advisory),
            Some(advisory) => templated(&settings.advisory, advisory, written, &patched(release, &set, patches, advisory)),
            None => format!("- {}: [details missing]", written.ghsa),
        })
        .collect();
    let count = match list.len() {
        1 => "1 vulnerability".to_string(),
        count => format!("{count} vulnerabilities"),
    };
    let number = list.len().to_string();
    let target = release.target.clone().unwrap_or_else(|| "a date to be decided".into());
    let date = release.target.as_deref().map_or_else(|| "a date to be decided".into(), in_words);
    let time = or_gap(&settings.time, "time");
    let embargo = release.embargo(releases).map(|(from, _)| from).unwrap_or_default();
    let embargo = or_gap(&embargo, "embargo date");
    // The highest severity: the enum is in order, the highest first.
    let severity = found.iter().filter_map(|advisory| advisory.severity).min().map(|severity| capital(severity.name()));
    let severity = or_gap(&severity.unwrap_or_default(), "severity");
    let branches = release.lines().map(|line| if line == crate::releases::MAIN { line.to_string() } else { settings.branch.replace("{line}", line) }).map(|branch| format!("- {branch}")).collect::<Vec<_>>().join("\n");
    let signed = signers(&settings, release);
    let signed = if signed.is_empty() { "[signers missing]".to_string() } else { signed.join("\n") };
    let values = [
        ("release", release.name.as_str()),
        ("target", &target),
        ("date", &date),
        ("time", &time),
        ("embargo", &embargo),
        ("count", &count),
        ("number", &number),
        ("severity", &severity),
        ("versions", &versions(&found)),
        ("branches", &branches),
        ("signers", &signed),
    ];
    let advisories = list.join("\n\n");
    let body = [values.as_slice(), &[("advisories", advisories.as_str())]].concat();
    (filled(&settings.subject, &values), filled(&settings.body, &body))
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
    let uses = |key: &str| [&settings.subject, &settings.body].iter().any(|text| text.contains(&format!("{{{key}}}")));
    let embargo = release.embargo(releases).is_some() || !uses("embargo");
    // What the templates use that the settings or the release must say.
    let said = (!uses("time") || !settings.time.trim().is_empty()) && (!uses("signers") || !signers(&settings, release).is_empty());
    let (score, vector) = (settings.advisory.contains("{score}"), settings.advisory.contains("{vector}"));
    let patches = ["{patch}", "{subject}"].iter().any(|key| settings.advisory.contains(key));
    let set = release.set.clone().or_else(|| releases.sets.first().map(|set| set.name.clone())).unwrap_or_default();
    let whole = |advisory: &Advisory| {
        let versions = advisory.affected.iter().all(|affected| [&affected.package, &affected.vulnerable, &affected.patched].iter().all(|text| !text.trim().is_empty()));
        let scored = !(score || vector) || scored(advisory).is_some_and(|(_, said)| !vector || !said.trim().is_empty());
        let patch = !patches || !patched(release, &set, evidence.patches.file.as_deref(), advisory).0.is_empty();
        patch && verdict::standing(advisory).is <= Is::Done && !advisory.summary.trim().is_empty() && advisory.severity.is_some() && !advisory.affected.is_empty() && versions && scored
    };
    let its = release.released.is_none()
        && embargo
        && said
        && (!settings.attach || crate::patchset::ready(releases, release, evidence))
        && recipients(releases).len() == settings.to.len()
        && [&evidence.releases, &evidence.every].iter().all(|mark| mark.is <= Is::Done)
        && release.advisories.iter().all(|written| evidence.advisory(&written.ghsa).is_ok_and(whole));
    verdict::finished(releases, release, evidence, its)
}

/// Where the parts of an email with an attachment meet. `=_` is in no base64, and in no body that is
/// not written to have it: one that has it gets a number on its end (`boundary`).
const BOUNDARY: &str = "=_crusti_patch_set_=";

/// A boundary that is not in the body.
fn boundary(body: &str) -> String {
    std::iter::once(BOUNDARY.to_string()).chain((1..).map(|number| format!("{BOUNDARY}{number}"))).find(|boundary| !body.contains(boundary.as_str())).unwrap_or_default()
}

/// The email as an `.eml` file: headers, then the body, with CRLF line ends. With an attachment,
/// its name and bytes, the body and it are the parts of a `multipart/mixed` email.
fn eml(to: &[String], subject: &str, body: &str, attached: Option<(&str, &[u8])>) -> String {
    let mut headers = Vec::new();
    if !to.is_empty() {
        headers.push(format!("To: {}", to.iter().map(|to| addressed(to)).collect::<Vec<_>>().join(",\r\n ")));
    }
    // Header values must be one line.
    headers.push(format!("Subject: {}", encoded(&subject.replace(['\r', '\n'], " "))));
    let text = ["Content-Type: text/plain; charset=utf-8", "Content-Transfer-Encoding: 8bit"];
    let body = body.replace("\r\n", "\n").replace('\n', "\r\n");
    let boundary = boundary(&body);
    let Some((name, bytes)) = attached else {
        headers.extend(["MIME-Version: 1.0"].iter().chain(&text).chain(&["X-Unsent: 1"]).map(|header| header.to_string()));
        return format!("{}\r\n\r\n{body}", headers.join("\r\n"));
    };
    headers.extend(["MIME-Version: 1.0".to_string(), format!("Content-Type: multipart/mixed; boundary=\"{boundary}\""), "X-Unsent: 1".to_string()]);
    // Base64 in lines of 76 characters, as MIME has it.
    let encoded = crusti_sdk::file::encode(bytes);
    let lines: Vec<&str> = encoded.as_bytes().chunks(76).map(|line| std::str::from_utf8(line).unwrap_or_default()).collect();
    let file = [format!("Content-Type: application/zip; name=\"{name}\""), "Content-Transfer-Encoding: base64".to_string(), format!("Content-Disposition: attachment; filename=\"{name}\"")];
    format!("{}\r\n\r\n--{boundary}\r\n{}\r\n\r\n{body}\r\n--{boundary}\r\n{}\r\n\r\n{}\r\n--{boundary}--\r\n", headers.join("\r\n"), text.join("\r\n"), file.join("\r\n"), lines.join("\r\n"))
}

/// Builds the `.eml` file for a press of the dialog's download button. If it is not complete, its
/// name says so. None while the files load.
pub fn build(message: &Message) -> Option<Saved> {
    // The release, how the patch set is named if it goes with it, and whether only the text is asked for.
    let asked = crate::patchset::Chosen::deserialize(&message.args).ok()?;
    let plain = message.args.get("as").and_then(|value| value.as_str()) == Some("text");
    let inputs = Inputs::at(&message.now);
    if [inputs::File::Releases, inputs::File::Advisories].into_iter().any(|file| inputs.loading(file)) {
        return None;
    }
    let Ok(releases) = &inputs.releases else { return Some(Saved::Error(inputs.relied(inputs::File::Releases).sentence())) };
    let evidence = Evidence::of(&inputs);
    let attached = releases.email.as_ref().is_some_and(|email| email.attach);
    let attach = !plain && attached;
    // The patch set is made from the patches and branches as well, and whether the email is complete
    // depends on it, even for its text alone.
    if attached && evidence.loading {
        return None;
    }
    let Some(release) = releases.find(&asked.release) else { return Some(Saved::Error(format!("No release has the slug {}.", asked.release))) };
    if let Some(why) = nothing(release, &evidence) {
        return Some(Saved::Error(why));
    }
    // A patch set that cannot be made leaves the email without it, and not complete.
    let archive = attach.then(|| crate::patchset::archive(releases, release, &evidence, &asked, &message.now).ok()).flatten();
    let (subject, body) = text(releases, release, evidence.advisories.file.as_deref(), evidence.patches.file.as_deref());
    if plain {
        let not_ready = if complete(releases, release, &evidence) { "" } else { NOT_READY };
        return Some(File::text(format!("{}-embargo{not_ready}.txt", release.slug), "text/plain", body).into());
    }
    let to = recipients(releases);
    let attached = archive.as_ref().map(|archive| (archive.name.as_str(), archive.bytes.as_slice()));
    let mut made = eml(&to, &subject, &body, attached);
    // Too large to save with the patch set, it is saved without it, and is not complete.
    let fits = made.len() <= crusti_sdk::file::MOST;
    if !fits {
        made = eml(&to, &subject, &body, None);
    }
    let whole = complete(releases, release, &evidence) && (!attach || (archive.is_some() && fits));
    let not_ready = if whole { "" } else { NOT_READY };
    Some(File::text(format!("{}-embargo{not_ready}.eml", release.slug), "message/rfc822", made).into())
}

/// The dialog's body. First, how the patch set that goes with the email is named, if one does, and
/// a press to make the email, which says if it is not complete: without a patch set, a complete
/// email needs no press. Once pressed (`anyway`): the email,
/// what the patch set is built from, and at the bottom, the downloads: the `.eml`, its text, and the
/// patch set by itself. If there is nothing to make the email from, only why is said.
pub fn dialog(releases: &Releases, release: &Release, evidence: &Evidence, chosen: &crate::patchset::Chosen, anyway: bool) -> View {
    if let Some(why) = nothing(release, evidence) {
        return vec![Node::note(why)];
    }
    let attach = releases.email.as_ref().is_some_and(|email| email.attach);
    let mut view = Vec::new();
    // The patch set that goes with it is named as the reader chooses. The fields keep their values
    // in the page's address.
    if attach {
        let settings = releases.patch_set.clone().unwrap_or_default();
        view.push(Node::Strong("The patch set (.zip) attached to the email".into()));
        match crate::patchset::whole(releases, release, evidence) {
            // Nothing to make it from: why, and no fields.
            Err(why) => view.push(Node::note(why)),
            Ok(whole) => {
                view.push(crate::patchset::fields(&settings, release, chosen));
                match crate::patchset::names(&settings, release, chosen, "TIMESTAMP", whole) {
                    Ok((_, archive)) => view.push(Node::Line(vec![Node::Muted("Attached: ".into()), Node::Text(archive)])),
                    // Named so, it cannot be made: the fields are to be changed before the email is.
                    Err(problem) => {
                        view.push(Node::problem(problem));
                        return view;
                    }
                }
            }
        }
    }
    // An email without fields to fill in is shown at once, if it is complete.
    if !anyway {
        if !complete(releases, release, evidence) {
            view.extend(ask("Generate email anyway"));
            return view;
        }
        if attach {
            let link = Link { asks: Some(ANYWAY.into()), text: "Generate email".into(), look: LinkLook::Action, ..Link::default() };
            view.push(Node::Section { name: "anyway".into(), of: vec![Node::Link(link)] });
            return view;
        }
    }
    let (subject, body) = text(releases, release, evidence.advisories.file.as_deref(), evidence.patches.file.as_deref());
    let to = recipients(releases);
    if !to.is_empty() {
        view.push(Node::Line(vec![Node::Muted("To: ".into()), Node::Text(to.join(", "))]));
    }
    view.push(Node::Line(vec![Node::Muted("Subject: ".into()), Node::Text(subject)]));
    view.push(Node::Message(body));
    if attach {
        view.extend(crate::patchset::attached(releases, release, evidence));
    }
    let args = serde_json::to_value(crate::patchset::Chosen { release: release.slug.clone(), ..chosen.clone() }).unwrap_or_default();
    view.push(Node::Download { text: "Download as .eml".into(), title: Some("Opens in a mail client as a draft".into()), act: Action { name: BUILD.into(), args: args.clone() } });
    let mut text = args.clone();
    text["as"] = serde_json::json!("text");
    view.push(Node::Download { text: "Download the text".into(), title: Some("The body, as a .txt file".into()), act: Action { name: BUILD.into(), args: text } });
    if attach && crate::patchset::whole(releases, release, evidence).is_ok() {
        view.push(Node::Download { text: "Download the patch set".into(), title: Some("The .zip that is attached, by itself".into()), act: Action { name: crate::patchset::BUILD.into(), args } });
    }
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
    fn the_email_can_take_a_template_for_each_advisory_and_its_sign_off() {
        let given = crate::tests::given();
        let advisory = Advisory::of_forge(&given, crate::tests::FORGE, "acme/widget").unwrap();
        let mut older = advisory.clone();
        (older.id, older.cve, older.severity) = ("GHSA-8888-8888-8888".into(), None, Some(crate::Severity::Medium));
        older.affected[0].patched = "2.2.9, 2.1.7".into();
        let advisories = Advisories { advisories: vec![advisory.clone(), older.clone()], ..Advisories::default() };
        let release = Release {
            name: "2099 January".into(),
            slug: "2099-01".into(),
            target: Some("2099-01-22".into()),
            branches: vec!["2.2".into(), "2.1".into()],
            fix_lead: Some("lead".into()),
            release_manager: Some("@manager".into()),
            advisories: vec![Entry { ghsa: advisory.id.clone(), ..Entry::default() }, Entry { ghsa: older.id.clone(), cve_requested: Some("2099-01-04".into()), ..Entry::default() }],
            ..Release::default()
        };
        let email = Settings {
            subject: "Release on {date}".into(),
            body: "Versions:\n{versions}\nOn {date} at {time}, fixing {number}, at most {severity}.\n\n{advisories}\n\nBranches:\n{branches}\n\n{signers}".into(),
            advisory: "{title}\n{cve}: {vector} ({score}/10)".into(),
            time: "9AM PDT (5PM GMT)".into(),
            branch: "release/v{line}".into(),
            people: [("lead".to_string(), "Lead Person".to_string())].into(),
            ..Settings::default()
        };
        let releases = Releases { email: Some(email.clone()), ..Releases::default() };
        let (subject, body) = text(&releases, &release, Some(&advisories), None);
        assert_eq!(subject, "Release on 22nd January 2099");
        let title = &advisory.summary;
        let vector = "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H";
        assert_eq!(
            body,
            format!("Versions:\n- 2.3.4\n- 2.2.9\n- 2.1.7\nOn 22nd January 2099 at 9AM PDT (5PM GMT), fixing 2, at most High.\n\n{title}\nCVE-2099-12345: {vector} (7.5/10)\n\n{title}\n[CVE requested]: {vector} (7.5/10)\n\nBranches:\n- main\n- release/v2.2\n- release/v2.1\n\nLead Person (@lead)\n@manager")
        );
        // What the templates use and nothing says is a gap.
        let bare = Releases { email: Some(Settings { time: String::new(), ..email.clone() }), ..Releases::default() };
        let unsigned = Release { fix_lead: None, release_manager: None, ..release.clone() };
        let (_, body) = text(&bare, &unsigned, Some(&advisories), None);
        assert!(body.contains("at [time missing]") && body.ends_with("[signers missing]"), "{body}");
        // Nothing in a value is taken for a key, and the same person signs once.
        let mut odd = advisory.clone();
        odd.summary = "Crash on {versions} {date} {advisories}".into();
        let oddly = Advisories { advisories: vec![odd], ..Advisories::default() };
        let one = Release { release_manager: Some("lead".into()), advisories: vec![release.advisories[0].clone()], ..release.clone() };
        let (_, body) = text(&releases, &one, Some(&oddly), None);
        assert!(body.contains("Crash on {versions} {date} {advisories}\n") && body.ends_with("\n\nLead Person (@lead)"), "{body}");
        assert_eq!(filled("{a} {b {c}} {}", &[("a", "{b}"), ("c", "C")]), "{b} {b C} {}");
        assert_eq!([in_words("2099-03-01"), in_words("2099-03-02"), in_words("2099-03-03"), in_words("2099-03-11"), in_words("2099-03-23"), in_words("soon")], ["1st March 2099", "2nd March 2099", "3rd March 2099", "11th March 2099", "23rd March 2099", "soon"]);
    }

    #[test]
    fn each_advisory_can_say_the_patch_that_fixes_it_as_git_am_does() {
        use crate::patchset::{Line, Patch};
        let advisory = Advisory::of_forge(&crate::tests::given(), crate::tests::FORGE, "acme/widget").unwrap();
        let mut other = advisory.clone();
        other.id = "GHSA-8888-8888-8888".into();
        // Fixed versions as the forge has them: with spaces, commas, or a `v`.
        let mut spaced = advisory.clone();
        spaced.affected[0].patched = "2.1.7 2.3.4".into();
        other.affected[0].patched = "v2.3.4, v2.2.9".into();
        let advisories = Advisories { advisories: vec![spaced, other.clone()], ..Advisories::default() };
        let ghsa = advisory.id.clone();
        let patch = |name: &str, subject: &str, body: &str| Patch { name: name.into(), text: format!("From {} Mon Sep 17 00:00:00 2001\nFrom: A <a@b>\nSubject: {subject}\n\n{body}\n---\n a | 1 +\n", "a".repeat(40)) };
        let fix = patch("0001-widget-fix.patch", "[PATCH 01/02] widget: Stop the crash when the header\n is long", &format!("Fix: [{ghsa}](x)\n\nSigned-off-by: A <a@b>"));
        // It names the first in its message, but fixes the other.
        let next = patch("0002-widget-more.patch", "[PATCH 02/02] widget: More", &format!("Fix: [GHSA-8888-8888-8888](x)\n\nAfter {ghsa}."));
        let line = |name: &str| Line { set: "fixes".into(), line: name.into(), patches: vec![fix.clone(), next.clone()], ..Line::default() };
        let patches = Patches { lines: vec![line("main"), line("2.2"), Line { set: "other".into(), ..line("2.1") }], ..Patches::default() };
        let release = Release {
            name: "2099 January".into(),
            slug: "2099-01".into(),
            set: Some("fixes".into()),
            branches: vec!["2.2".into()],
            advisories: vec![Entry { ghsa: ghsa.clone(), ..Entry::default() }, Entry { ghsa: other.id.clone(), ..Entry::default() }],
            ..Release::default()
        };
        let email = Settings { body: "{versions}\n\n{advisories}".into(), advisory: "{patch}: {subject}".into(), ..Settings::default() };
        let releases = Releases { email: Some(email), ..Releases::default() };
        let (_, body) = text(&releases, &release, Some(&advisories), Some(&patches));
        assert_eq!(body, "- 2.3.4\n- 2.2.9\n- 2.1.7\n\n0001-widget-fix.patch: widget: Stop the crash when the header is long\n\n0002-widget-more.patch: widget: More");
        // Without the patches, that is a gap.
        let (_, body) = text(&releases, &release, Some(&advisories), None);
        assert!(body.ends_with("[patch missing]: [subject missing]"), "{body}");
        // As `git mailinfo` cleans it: every `[...]`, `Re:` and `:` before it, and runs of spaces.
        let odd = patch("0003-x.patch", "[PATCH 3/3] [widget] Re: :  Stop\n\tthe  crash", "Fix: CVE-2099-0007");
        assert_eq!(odd.subject(), "Stop the crash");
        // Found by its CVE as well; a title that says `Fix:` is not where a fix is named.
        assert!(odd.fixes("GHSA-0000-0000-0000", Some("cve-2099-0007")) && !odd.fixes("GHSA-0000-0000-0000", None));
        let titled = patch("0004-x.patch", &format!("[PATCH] Fix: {ghsa}"), "Fix: [GHSA-8888-8888-8888](x)");
        assert!(!titled.fixes(&ghsa, None) && titled.fixes("GHSA-8888-8888-8888", None));
    }

    #[test]
    fn an_email_can_have_the_patch_set_attached() {
        let bytes: Vec<u8> = (0..=255u8).cycle().take(200).collect();
        let file = eml(&["list@example.org".into()], "Subject", "one\ntwo\n", Some(("p-2099-01.zip", &bytes)));
        let (headers, rest) = file.split_once("\r\n\r\n").unwrap();
        assert!(headers.contains(&format!("Content-Type: multipart/mixed; boundary=\"{BOUNDARY}\"")) && !headers.contains("text/plain"), "{headers}");
        let parts: Vec<&str> = rest.split(&format!("--{BOUNDARY}")).collect();
        assert_eq!((parts.len(), parts[0], parts[3]), (4, "", "--\r\n"));
        assert!(parts[1].starts_with("\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\none\r\ntwo\r\n"), "{}", parts[1]);
        let (head, data) = parts[2].split_once("\r\n\r\n").unwrap();
        assert!(head.contains("Content-Type: application/zip; name=\"p-2099-01.zip\"") && head.contains("Content-Disposition: attachment; filename=\"p-2099-01.zip\""), "{head}");
        let lines: Vec<&str> = data.trim_end().split("\r\n").collect();
        assert!(lines.iter().all(|line| line.len() <= 76) && lines.len() == 4);
        assert_eq!(crusti_sdk::file::decode(&lines.concat()).unwrap(), bytes);
        // A body that has the boundary in it gets another.
        let file = eml(&[], "Subject", &format!("--{BOUNDARY}\n--{BOUNDARY}1\n"), Some(("p.zip", &bytes)));
        assert!(file.contains(&format!("boundary=\"{BOUNDARY}2\"")) && file.ends_with(&format!("--{BOUNDARY}2--\r\n")), "{file}");
    }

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
        let (subject, body) = text(&releases, &release, Some(&advisories), None);
        assert_eq!(subject, "Security release 2099 January, planned for 2099-01-20");
        assert!(body.contains("fixes 2 vulnerabilities") && body.contains(&format!("- {} (CVE-2099-0001): ", advisory.id)) && body.contains("- GHSA-9999-9999-9999"), "{body}");
        assert!(body.contains("Versions: widget < 2.3.4, fixed in 2.3.4"), "{body}");
        let file = eml(&["list@example.org".into()], "a\nb", "one\ntwo\n", None);
        assert!(file.starts_with("To: list@example.org\r\nSubject: a b\r\n") && file.ends_with("\r\n\r\none\r\ntwo\r\n"), "{file}");
    }

    #[test]
    fn headers_are_ascii_and_one_recipient_is_one() {
        let to = ["Zoë Müller <zoe@example.org>".to_string(), "list@example.org".into()];
        let subject = format!("Sécurité {}", "é".repeat(60));
        let file = eml(&to, &subject, "body", None);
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
        let shown = |anyway| dialog(releases, &releases.releases[0], &Evidence::of(&Inputs::at(NOW)), &crate::patchset::Chosen::default(), anyway);
        let file = match build(&Message { args: serde_json::json!({"release": releases.releases[0].slug}), now: NOW.replace('Z', ".123Z") }) {
            Some(Saved::File(file)) => Ok(file),
            Some(Saved::Error(why)) => Err(why),
            None => panic!("not loaded"),
        };
        (shown(false), shown(true), file)
    }

    /// Whether the email is complete. If not, the dialog has one line and a button, and then what it
    /// has for one that is. With no patch set attached, it has no fields. The file's name says it, and its text does not. Gives the dialog too.
    fn finished(releases: &Releases, advisories: Option<&Advisories>) -> (bool, String) {
        let (first, then, file) = made(releases, advisories);
        let (file, whole) = (file.unwrap(), first == then);
        let shown = format!("{then:?}");
        assert!(shown.matches("Download {").count() == 2 && ["Download as .eml", "Download the text"].iter().all(|text| shown.contains(&format!("text: \"{text}\""))) && !shown.contains("Problem"), "{shown}");
        if !whole {
            assert_eq!(first, ask("Generate email anyway"));
        }
        assert!(!shown.contains("Suffix") && !shown.contains("Attached: "), "{shown}");
        assert_eq!(file.name, if whole { "2099-01-embargo.eml" } else { "2099-01-embargo-not-ready.eml" });
        assert!(!format!("{:?}", file.text).to_lowercase().contains("not ready"));
        // The text alone, named as the email is.
        let Some(Saved::File(plain)) = build(&Message { args: serde_json::json!({"release": "2099-01", "as": "text"}), now: NOW.into() }) else { panic!() };
        assert_eq!((plain.name.as_str(), plain.mime.as_str()), (if whole { "2099-01-embargo.txt" } else { "2099-01-embargo-not-ready.txt" }, "text/plain"));
        assert!(!format!("{:?}", plain.text).contains("Subject:"));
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
        // Nor is one whose template uses who signs it, or the time, and nothing says them.
        let signing = |body: &str, time: &str, lead: Option<&str>| {
            let settings = Settings { body: body.into(), time: time.into(), ..Settings::default() };
            whole(&Releases { email: Some(settings), ..releases(Release { fix_lead: lead.map(Into::into), ..release.clone() }) }, &of(&advisory))
        };
        assert!(!signing("{signers}", "", None) && signing("{signers}", "", Some("lead")));
        assert!(!signing("{time}", "", None) && signing("{time}", "9AM", None));
        // Nor is one whose template says each advisory's patch, and none is known.
        let patching = Settings { advisory: "{title} {patch}".into(), ..Settings::default() };
        assert!(!whole(&Releases { email: Some(patching), ..releases(release.clone()) }, &of(&advisory)));
        assert!(whole(&Releases { email: Some(Settings { advisory: "{title}".into(), ..Settings::default() }), ..releases(release.clone()) }, &of(&advisory)));
        // A template that uses the score needs one, and its vector only if it uses that.
        let scoring = |template: &str, vector: &str| {
            let mut scored = advisory.clone();
            scored.cvss = vec![("v3".into(), crate::Score { score: Some(7.5), vector: vector.into() })];
            let unscored = Advisory { cvss: Vec::new(), ..advisory.clone() };
            let settings = Settings { advisory: template.into(), ..Settings::default() };
            let releases = Releases { email: Some(settings), ..releases(release.clone()) };
            (whole(&releases, &of(&scored)), whole(&releases, &of(&unscored)))
        };
        assert_eq!([scoring("{score}", ""), scoring("{vector}", ""), scoring("{vector}", "CVSS:3.1/AV:N")], [(true, false), (false, false), (true, false)]);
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
