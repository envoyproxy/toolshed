//! A repository's security advisories on the forge: reports waiting for triage, drafts being worked
//! on, and advisories that were published, closed or withdrawn. The plugin lists them and shows
//! what each draft still needs before it can be published. `security advisories` builds the
//! plugin's data file from the forge's API output.
//!
//! A fixed advisory is published in a security release. The releases are written by hand
//! (`releases`), and what is on the branches they are made from is read from the forge
//! (`branches`), with each patch as it is in a clone (`patches`). Whether one is done is worked out
//! in one place (`verdict`).
//!
//! The command never keeps an advisory's description, in the file or anywhere else: only
//! whether it has one. The description is the longest and most sensitive text in an advisory,
//! and people read it on the forge. The command checks every other field as it reads it: it
//! shortens text, strips hidden characters, and drops values that do not have the expected form.
//! This keeps out of the file anything the page could be tricked into acting on.
//!
//! An advisory that was never published is under embargo, all of it, not only its description. Some
//! parts of a published advisory are also under embargo, because the forge does not show them: when
//! it was reported, and credits that were not accepted. The command keeps these only with
//! `--unpublished`, and a file that contains them must only be served where nobody else can read
//! it. The author, the publisher, the collaborators and teams, the vulnerable functions, and when
//! it was closed or withdrawn are in no file, as no page shows them.

pub mod advisory;
pub mod branches;
pub mod calendar;
#[cfg(not(target_arch = "wasm32"))]
pub mod cli;
pub mod email;
pub mod ids;
pub mod inputs;
pub mod linked;
pub mod message;
#[cfg(not(target_arch = "wasm32"))]
pub mod patches;
pub mod patchset;
pub mod plugin;
#[cfg(not(target_arch = "wasm32"))]
pub mod public;
pub mod releases;
pub mod signoff;
pub mod undone;
pub mod verdict;
pub mod views;

use crusti_sdk::model::{Files, Kind, Named};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The advisories data kind. All advisories are in one file.
pub const ADVISORIES: Kind = Kind("security/advisories");
/// Where the advisories file is under the site's data.
pub const ADVISORIES_FILES: Files = Files { at: "security/advisories", named: Named::One };
/// The plugin's data kinds, and where the files of each kind are.
pub const KEPT: [(Kind, Files); 5] =
    [(ADVISORIES, ADVISORIES_FILES), (releases::RELEASES, releases::RELEASES_FILES), (branches::BRANCHES, branches::BRANCHES_FILES), (linked::LINKED, linked::LINKED_FILES), (patchset::PATCHES, patchset::PATCHES_FILES)];

/// The kind of thing that can be labelled (`crusti_sdk::labels`): an advisory, by its id.
pub const ADVISORY: &str = "security/advisory";

/// The file's schema version. Change it when the file's contents change.
pub const SCHEMA: u32 = 1;

/// The most characters kept of a summary.
const SUMMARY: usize = 300;
/// The most characters kept of any other text.
const SHORT: usize = 120;
/// The most characters in a CVSS vector. A longer vector is dropped, because a truncated vector
/// is not valid.
const VECTOR: usize = 256;
/// The most items kept in each list of an advisory.
const MOST: usize = 50;

/// The credit types the forge uses.
const CREDITED_FOR: [&str; 10] = ["analyst", "finder", "reporter", "coordinator", "remediation_developer", "remediation_reviewer", "remediation_verifier", "tool", "sponsor", "other"];

/// The advisories file that the plugin reads.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Advisories {
    pub schema: u32,
    /// The repository, as `<owner>/<name>`.
    pub repo: String,
    /// When the file was generated.
    pub generated: String,
    /// Whether the file includes unpublished advisories.
    pub unpublished: bool,
    /// How many input advisories could not be read and were left out. A file without
    /// unpublished advisories counts only those that claimed to be published.
    pub skipped: usize,
    /// The ids of the unreadable advisories. Set only in a file with unpublished advisories.
    pub unreadable: Vec<String>,
    pub advisories: Vec<Advisory>,
}

impl Advisories {
    /// Whether it is to have those unpublished, and has nothing at all. There may be none, or the
    /// token they were fetched with cannot see them: the forge gives an empty list for both.
    pub fn nothing(&self) -> bool {
        self.unpublished && self.advisories.is_empty() && self.skipped == 0
    }
}

/// An advisory's state: reported and not yet accepted (triage), being worked on (draft),
/// published, closed without being published, or withdrawn after publication.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Triage,
    Draft,
    Published,
    Closed,
    Withdrawn,
}

impl State {
    pub const ALL: [State; 5] = [State::Triage, State::Draft, State::Published, State::Closed, State::Withdrawn];

    pub fn name(self) -> &'static str {
        match self {
            State::Triage => "triage",
            State::Draft => "draft",
            State::Published => "published",
            State::Closed => "closed",
            State::Withdrawn => "withdrawn",
        }
    }

    pub fn of(name: &str) -> Option<State> {
        State::ALL.into_iter().find(|state| state.name() == name)
    }

    /// Whether the advisory is in triage or is a draft.
    pub fn open(self) -> bool {
        matches!(self, State::Triage | State::Draft)
    }

    /// Whether the state says the advisory was published. A closed advisory never was. See
    /// `Advisory::public` for whether it is under embargo.
    pub fn released(self) -> bool {
        matches!(self, State::Published | State::Withdrawn)
    }
}

/// The severity an advisory declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Critical,
    High,
    Medium,
    Low,
}

impl Severity {
    pub const ALL: [Severity; 4] = [Severity::Critical, Severity::High, Severity::Medium, Severity::Low];

    pub fn name(self) -> &'static str {
        match self {
            Severity::Critical => "critical",
            Severity::High => "high",
            Severity::Medium => "medium",
            Severity::Low => "low",
        }
    }

    /// The severity that a CVSS score is of. None for 0.0, which is of no severity.
    pub fn of_score(score: f64) -> Option<Severity> {
        match score {
            9.0.. => Some(Severity::Critical),
            7.0.. => Some(Severity::High),
            4.0.. => Some(Severity::Medium),
            0.1.. => Some(Severity::Low),
            _ => None,
        }
    }

    pub fn of(name: &str) -> Option<Severity> {
        Severity::ALL.into_iter().find(|severity| severity.name() == name)
    }
}

/// A CVSS score and its vector.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Score {
    pub score: Option<f64>,
    pub vector: String,
}

/// A weakness the advisory names, as `CWE-<number>`, with its name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Weakness {
    pub id: String,
    pub name: String,
}

/// A package the advisory affects, with its affected and patched versions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Affected {
    pub ecosystem: String,
    pub package: String,
    /// The affected versions, as a range such as `< 1.2.3`.
    pub vulnerable: String,
    /// The patched versions, such as `1.2.3`.
    pub patched: String,
}

/// A person the advisory credits, the credit type, and whether they accepted it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Credit {
    pub login: String,
    /// The credit type, such as `reporter`.
    #[serde(rename = "type")]
    pub kind: String,
    /// `accepted`, `declined` or `pending`.
    pub state: String,
}

impl Credit {
    /// Whether the person has not yet accepted or declined. The forge hides declined credits
    /// when it publishes the advisory, and a declined credit does not block publication.
    pub fn pending(&self) -> bool {
        self.state == "pending"
    }
}

/// An advisory as the file stores it: the fields the pages use, and of the description only
/// whether there is one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Advisory {
    /// The forge's id for the advisory, `GHSA-xxxx-xxxx-xxxx`.
    pub id: String,
    pub cve: Option<String>,
    pub url: String,
    pub summary: String,
    pub state: State,
    pub severity: Option<Severity>,
    /// The CVSS scores, each with its CVSS version, `v3` or `v4`.
    pub cvss: Vec<(String, Score)>,
    pub weaknesses: Vec<Weakness>,
    /// Whether it has a description. The description itself is never kept.
    pub described: bool,
    pub affected: Vec<Affected>,
    pub credits: Vec<Credit>,
    /// Whether the report was accepted. Set only for a reported advisory that was decided.
    pub accepted: Option<bool>,
    /// The number of comments. Not in a file of published advisories.
    pub comments: Option<u64>,
    /// When it was reported or made. Empty if that is not known: the forge shows it only to
    /// people working on the advisory, so a file of published advisories does not have it.
    pub created: String,
    pub updated: String,
    pub published: Option<String>,
}

/// The error for an advisory whose link points to another repository. It means the input is
/// not what the caller said it was, so the command reads none of it.
pub const ELSEWHERE: &str = "its link points to another repository, forge, or advisory";

/// A requirement a draft advisory must meet before it can be published.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Check {
    /// It has a severity.
    Severity,
    /// It has a CVE.
    Cve,
    /// It has a CVSS score, with its vector, that is of its severity.
    Score,
    /// It has a description.
    Description,
    /// It names a weakness.
    Weakness,
    /// It names at least one package, and each package has an ecosystem, an affected version
    /// range and a patched version.
    Versions,
    /// No credit is still pending. The forge will publish an advisory with pending credits, so
    /// this check is a choice to wait for them.
    Credits,
}

impl Check {
    pub const ALL: [Check; 7] = [Check::Severity, Check::Cve, Check::Score, Check::Description, Check::Weakness, Check::Versions, Check::Credits];

    /// A short name for the check.
    pub fn name(self) -> &'static str {
        match self {
            Check::Severity => "severity",
            Check::Cve => "CVE",
            Check::Score => "score",
            Check::Description => "description",
            Check::Weakness => "weakness",
            Check::Versions => "versions",
            Check::Credits => "credits",
        }
    }

    /// The check's heading in a grid, short to keep the columns narrow.
    pub fn heading(self) -> &'static str {
        match self {
            Check::Weakness => "CWE",
            Check::Description => "desc",
            check => check.name(),
        }
    }

    /// A sentence that says what is wrong when the check fails.
    pub fn missing(self) -> &'static str {
        match self {
            Check::Severity => "It has no severity.",
            Check::Cve => "It has no CVE.",
            Check::Score => "It has no CVSS score, or none that is of its severity.",
            Check::Description => "It has no description.",
            Check::Weakness => "It names no weakness (CWE).",
            Check::Versions => "It names no package, or a package has no ecosystem, affected versions or patched version.",
            Check::Credits => "A credited person has not accepted or declined yet. The forge would not wait for them.",
        }
    }
}

impl Advisory {
    /// Whether the advisory passes one publication check.
    pub fn done(&self, check: Check) -> bool {
        match check {
            Check::Severity => self.severity.is_some(),
            Check::Cve => self.cve.is_some(),
            Check::Score => self.severity.is_some() && self.cvss.iter().any(|(_, score)| score.score.and_then(Severity::of_score) == self.severity),
            Check::Description => self.described,
            Check::Weakness => !self.weaknesses.is_empty(),
            Check::Versions => !self.affected.is_empty() && self.affected.iter().all(|affected| !affected.ecosystem.is_empty() && !affected.package.is_empty() && !affected.vulnerable.is_empty() && !affected.patched.is_empty()),
            Check::Credits => !self.credits.iter().any(Credit::pending),
        }
    }

    /// Whether a check is partly met. Only the credits check can be: some credits are accepted
    /// and at least one is still pending.
    pub fn partly(&self, check: Check) -> bool {
        match check {
            Check::Credits => !self.done(check) && self.credits.iter().any(|credit| credit.state == "accepted"),
            _ => false,
        }
    }

    /// The checks the advisory still fails before it can be published.
    pub fn missing(&self) -> Vec<Check> {
        Check::ALL.into_iter().filter(|check| !self.done(*check)).collect()
    }

    /// Whether the advisory is a draft that passes every check, so all its details are there. It
    /// says nothing of its fix. A reported advisory must be accepted first.
    pub fn complete(&self) -> bool {
        self.state == State::Draft && self.missing().is_empty()
    }

    /// Whether the advisory is public, so is not under embargo: its state says it was published,
    /// and it has the date it was.
    pub fn public(&self) -> bool {
        self.state.released() && self.published.is_some()
    }

    /// The advisory with only the fields the forge shows to anyone on a published advisory. Each
    /// field shown is listed here, so a field that is added to `Advisory` is hidden until it is
    /// added here too. Hidden are when it was reported, whether the report was accepted, the
    /// comment count, and credits that were not accepted.
    pub fn public_part(self) -> Advisory {
        // Nothing from before it was published is shown.
        let updated = self.updated.max(self.published.clone().unwrap_or_default());
        Advisory {
            id: self.id,
            cve: self.cve,
            url: self.url,
            summary: self.summary,
            state: self.state,
            severity: self.severity,
            cvss: self.cvss,
            weaknesses: self.weaknesses,
            described: self.described,
            affected: self.affected,
            credits: self.credits.into_iter().filter(|credit| credit.state == "accepted").collect(),
            updated,
            published: self.published,
            ..Advisory::default()
        }
    }

    /// Whether a search query matches the advisory's id, CVE or summary. An empty query
    /// matches every advisory.
    pub fn found_by(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        query.is_empty()
            || self.id.to_lowercase().contains(&query)
            || self.cve.as_deref().is_some_and(|cve| cve.to_lowercase().contains(&query))
            || self.summary.to_lowercase().contains(&query)
    }

    /// Reads an advisory of `repo` on the forge at `forge` from the forge's API output. Keeps
    /// only checked fields and drops the description. Returns None if the advisory cannot be
    /// read: it has no id in the forge's format, it has no known state, or one of its links
    /// points to another repository.
    pub fn of_forge(given: &Value, forge: &str, repo: &str) -> Option<Advisory> {
        Advisory::read(given, forge, repo).ok()
    }

    /// Like `of_forge`, but returns the reason on failure. The reason names a missing or
    /// invalid field and never includes the advisory's content.
    pub fn read(given: &Value, forge: &str, repo: &str) -> Result<Advisory, &'static str> {
        // Check the links first. A link to another repository means the input is not what the
        // caller said it was.
        let page = format!("{forge}/{repo}/security/advisories/");
        if given["html_url"].as_str().is_some_and(|url| !url.starts_with(&page)) {
            return Err(ELSEWHERE);
        }
        // The API link points to the forge's API, which is on another host, so check only its
        // path. Check the whole path, because nothing may follow the id.
        let api = format!("/repos/{repo}/security-advisories/");
        let api_path = |url: &str| url.strip_prefix("https://").and_then(|rest| rest.split_once('/')).map(|(_, path)| format!("/{path}")).filter(|path| !path.contains(['?', '#']));
        if given["url"].as_str().is_some_and(|url| api_path(url).is_none_or(|path| !path.contains(&api))) {
            return Err(ELSEWHERE);
        }
        let id = given["ghsa_id"].as_str().filter(|id| is_ghsa(id)).ok_or("it has no valid id")?.to_string();
        // Build the link instead of keeping the given one, so it can only point to this
        // advisory. An advisory with no link still belongs to the repository it was fetched from.
        let url = format!("{page}{id}");
        if given["html_url"].as_str().is_some_and(|given| given != url) || given["url"].as_str().and_then(api_path).is_some_and(|path| !path.ends_with(&format!("{api}{id}"))) {
            return Err(ELSEWHERE);
        }
        let login = |value: &Value| value["login"].as_str().filter(|login| is_login(login)).map(String::from);
        let score = |value: &Value| {
            let vector = value["vector_string"].as_str().filter(|vector| is_vector(vector))?;
            Some(Score { score: value["score"].as_f64().filter(|score| (0.0..=10.0).contains(score)), vector: vector.into() })
        };
        let mut cvss: Vec<(String, Score)> = ["v3", "v4"].into_iter().filter_map(|version| Some((version.to_string(), score(&given["cvss_severities"][format!("cvss_{version}")])?))).collect();
        // If the forge gives only one score, take its CVSS version from its vector.
        if let Some(one) = score(&given["cvss"]).filter(|_| cvss.is_empty()) {
            let version = if one.vector.starts_with("CVSS:4") { "v4" } else { "v3" };
            cvss.push((version.into(), one));
        }
        let list = |key: &str| given[key].as_array().map(|list| list.iter().take(MOST).collect::<Vec<_>>()).unwrap_or_default();
        // Put pending credits first, so the cap on kept items never hides one from the credits
        // check.
        let mut credits: Vec<&Value> = given["credits_detailed"].as_array().map(|list| list.iter().collect()).unwrap_or_default();
        credits.sort_by_key(|credit| credit["state"].as_str() != Some("pending"));
        credits.truncate(MOST);
        // The forge may omit a time. One that was not updated since has the latest time that
        // something happened to it that is shown. Nothing stands in for when it was created.
        let updated = time(&given["updated_at"]).or_else(|| ["created_at", "published_at", "withdrawn_at"].iter().filter_map(|key| time(&given[*key])).max()).unwrap_or_default();
        Ok(Advisory {
            url,
            cve: given["cve_id"].as_str().filter(|cve| is_cve(cve)).map(String::from),
            summary: plain(given["summary"].as_str(), SUMMARY),
            state: given["state"].as_str().and_then(|state| State::of(&state.to_ascii_lowercase())).ok_or("it has no known state")?,
            severity: given["severity"].as_str().and_then(Severity::of),
            cvss,
            // The fetch should replace the description with whether there is one, so the text is
            // never written anywhere. If the text is given, only whether there is any is kept.
            described: match &given["description"] {
                Value::Bool(described) => *described,
                Value::String(description) => !description.trim().is_empty(),
                _ => false,
            },
            weaknesses: list("cwes")
                .into_iter()
                .filter_map(|cwe| cwe["cwe_id"].as_str().filter(|cwe| is_cwe(cwe)).map(|cwe_id| Weakness { id: cwe_id.into(), name: plain(cwe["name"].as_str(), SHORT) }))
                .collect(),
            affected: list("vulnerabilities")
                .into_iter()
                .map(|vulnerability| Affected {
                    ecosystem: plain(vulnerability["package"]["ecosystem"].as_str(), SHORT),
                    package: plain(vulnerability["package"]["name"].as_str(), SHORT),
                    vulnerable: plain(vulnerability["vulnerable_version_range"].as_str(), SHORT),
                    patched: plain(vulnerability["patched_versions"].as_str(), SHORT),
                })
                .collect(),
            credits: credits
                .into_iter()
                .map(|credit| {
                    // Keep a credit whose account is deleted, without a login, so it still counts.
                    Credit {
                        login: login(&credit["user"]).unwrap_or_default(),
                        kind: credit["type"].as_str().filter(|kind| CREDITED_FOR.contains(kind)).unwrap_or("other").into(),
                        state: credit["state"].as_str().filter(|state| ["accepted", "declined", "pending"].contains(state)).unwrap_or("pending").into(),
                    }
                })
                .collect(),
            accepted: given["submission"]["accepted"].as_bool(),
            comments: given["comments"].as_u64(),
            created: time(&given["created_at"]).unwrap_or_default(),
            updated,
            published: time(&given["published_at"]),
            id,
        })
    }
}

/// Whether a character is invisible but can change how nearby text displays, or can carry hidden
/// text. This covers control characters, Unicode format characters (direction marks and
/// zero-width characters), tags, variation selectors, and fillers.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{0600}'..='\u{0605}'
                | '\u{061C}'
                | '\u{06DD}'
                | '\u{070F}'
                | '\u{0890}'..='\u{0891}'
                | '\u{08E2}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF0}'..='\u{FFFB}'
                | '\u{110BD}'
                | '\u{110CD}'
                | '\u{13430}'..='\u{1343F}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E0FFF}'
        )
}

/// Where in the input a JSON error is. The parser's own message can quote the input, which may be
/// embargoed, and errors go to logs, so only this is said of it.
pub(crate) fn place(problem: &serde_json::Error) -> String {
    format!("line {} column {}", problem.line(), problem.column())
}

/// Text in its stored form: on one line, with hidden characters removed, and truncated.
pub(crate) fn plain(text: Option<&str>, most: usize) -> String {
    let text: String = text.unwrap_or_default().chars().map(|c| if hidden(c) { ' ' } else { c }).collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= most { text } else { format!("{}…", text.chars().take(most.saturating_sub(1)).collect::<String>()) }
}

/// Parses a UTC time from the forge into `YYYY-MM-DDTHH:MM:SSZ`. Accepts fractional seconds and
/// `+00:00` in place of `Z`, and drops both.
fn time(value: &Value) -> Option<String> {
    let time = value.as_str()?;
    let (seconds, rest) = (time.get(..19)?, time.get(19..)?);
    let fraction = rest.strip_prefix('.').map(|rest| rest.trim_start_matches(|c: char| c.is_ascii_digit()));
    let zone = match fraction {
        Some(zone) if zone.len() < rest.len() - 1 => zone,
        Some(_) => return None,
        None => rest,
    };
    let shape = matches!(zone, "Z" | "+00:00")
        && seconds.bytes().enumerate().all(|(at, b)| match at {
            4 | 7 => b == b'-',
            10 => b == b'T',
            13 | 16 => b == b':',
            _ => b.is_ascii_digit(),
        });
    shape.then(|| format!("{seconds}Z"))
}

pub(crate) fn is_ghsa(id: &str) -> bool {
    let parts: Vec<&str> = id.split('-').collect();
    parts.len() == 4 && parts[0] == "GHSA" && parts[1..].iter().all(|part| part.len() == 4 && part.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_lowercase()))
}

pub(crate) fn is_cve(cve: &str) -> bool {
    let parts: Vec<&str> = cve.split('-').collect();
    parts.len() == 3 && parts[0] == "CVE" && parts[1].len() == 4 && parts[2].len() >= 4 && parts[2].len() <= 9 && parts[1..].iter().all(|part| part.bytes().all(|b| b.is_ascii_digit()))
}

fn is_cwe(cwe: &str) -> bool {
    cwe.strip_prefix("CWE-").is_some_and(|number| !number.is_empty() && number.len() <= 6 && number.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether this is a CVSS 3 or 4 vector: the version, then metrics, each a name and a value.
fn is_vector(vector: &str) -> bool {
    let Some(metrics) = ["CVSS:3.0/", "CVSS:3.1/", "CVSS:4.0/"].iter().find_map(|version| vector.strip_prefix(version)) else { return false };
    vector.len() <= VECTOR
        && metrics.split('/').all(|metric| {
            metric.split_once(':').is_some_and(|(name, value)| !name.is_empty() && !value.is_empty() && name.bytes().all(|b| b.is_ascii_uppercase()) && value.bytes().all(|b| b.is_ascii_alphabetic()))
        })
}

/// Whether this is a login or team slug: letters, digits, `-` and `_`. Bots end in `[bot]`.
fn is_login(login: &str) -> bool {
    let name = login.strip_suffix("[bot]").unwrap_or(login);
    !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Whether this is a repository, `<owner>/<name>`.
pub(crate) fn is_repo(repo: &str) -> bool {
    repo.split_once('/').is_some_and(|(owner, name)| is_login(owner) && !name.is_empty() && name != "." && name != ".." && name.len() <= 100 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The fake forge that the test advisories are on.
    pub const FORGE: &str = "https://forge.example";

    fn read(given: &Value) -> Option<Advisory> {
        Advisory::of_forge(given, FORGE, "acme/widget")
    }

    /// A fake advisory in the forge's API format.
    pub fn given() -> Value {
        json!({
            "ghsa_id": "GHSA-abcd-1234-wxyz",
            "cve_id": "CVE-2099-12345",
            "html_url": "https://forge.example/acme/widget/security/advisories/GHSA-abcd-1234-wxyz",
            "summary": "Widget\u{0}  crashes\non a long header",
            "description": "SECRET DETAIL that is never kept",
            "severity": "high",
            "state": "draft",
            "cvss": {"vector_string": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H", "score": 7.5},
            "cvss_severities": {"cvss_v3": {"vector_string": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H", "score": 7.5}, "cvss_v4": {"vector_string": null, "score": null}},
            "cwes": [{"cwe_id": "CWE-400", "name": "Uncontrolled Resource Consumption"}, {"cwe_id": "<script>", "name": "x"}],
            "vulnerabilities": [{"package": {"ecosystem": "other", "name": "widget"}, "vulnerable_version_range": "< 2.3.4", "patched_versions": "2.3.4", "vulnerable_functions": ["parse"]}],
            "credits_detailed": [{"user": {"login": "finder"}, "type": "reporter", "state": "accepted"}, {"user": {"login": "<b>"}, "type": "x", "state": "declined"}],
            "author": {"login": "finder"},
            "publisher": null,
            "collaborating_users": [{"login": "fixer"}],
            "collaborating_teams": [{"slug": "security"}],
            "private_fork": {"full_name": "acme/widget-ghsa-abcd-1234-wxyz", "html_url": "https://forge.example/acme/widget-ghsa-abcd-1234-wxyz"},
            "submission": {"accepted": true},
            "comments": 3,
            "created_at": "2099-01-02T03:04:05Z",
            "updated_at": "2099-01-03T03:04:05Z",
            "published_at": null,
            "closed_at": null,
            "withdrawn_at": null
        })
    }

    #[test]
    fn an_advisory_is_kept_without_its_description() {
        let advisory = read(&given()).unwrap();
        let kept = serde_json::to_string(&advisory).unwrap();
        assert!(!kept.contains("SECRET"), "{kept}");
        assert_eq!(advisory.summary, "Widget crashes on a long header");
        assert_eq!((advisory.id.as_str(), advisory.cve.as_deref(), advisory.state, advisory.severity), ("GHSA-abcd-1234-wxyz", Some("CVE-2099-12345"), State::Draft, Some(Severity::High)));
        assert_eq!(advisory.cvss, vec![("v3".to_string(), Score { score: Some(7.5), vector: "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H".into() })]);
        // Values without the expected form are dropped.
        assert_eq!(advisory.weaknesses, vec![Weakness { id: "CWE-400".into(), name: "Uncontrolled Resource Consumption".into() }]);
        // A credit with an invalid login is kept without it, so it still counts.
        assert_eq!(advisory.credits, vec![Credit { login: "finder".into(), kind: "reporter".into(), state: "accepted".into() }, Credit { login: "".into(), kind: "other".into(), state: "declined".into() }]);
        // Who works on it is not kept, as no page shows it.
        assert!(!kept.contains("fixer") && !kept.contains("parse"), "{kept}");
        assert_eq!((advisory.accepted, advisory.comments, advisory.created.as_str(), advisory.published), (Some(true), Some(3), "2099-01-02T03:04:05Z", None));
        assert_eq!(advisory.affected[0], Affected { ecosystem: "other".into(), package: "widget".into(), vulnerable: "< 2.3.4".into(), patched: "2.3.4".into() });
    }

    #[test]
    fn every_state_the_forge_has_is_read() {
        for state in ["triage", "draft", "published", "closed", "withdrawn"] {
            let mut given = given();
            given["state"] = json!(state);
            assert_eq!(read(&given).unwrap().state.name(), state);
        }
    }

    #[test]
    fn what_is_not_an_advisory_of_the_repository_is_not_kept() {
        for (key, value) in [
            ("ghsa_id", json!("GHSA-1")),
            ("ghsa_id", json!(null)),
            ("state", json!("other")),
            ("html_url", json!("javascript:alert(1)")),
            // Links that end like the advisory's link but do not point to it.
            ("html_url", json!("https://forge.example@elsewhere.example/acme/widget/security/advisories/GHSA-abcd-1234-wxyz")),
            ("html_url", json!("https://elsewhere.example/?/acme/widget/security/advisories/GHSA-abcd-1234-wxyz")),
            ("html_url", json!("https://forge.example/acme/other/security/advisories/GHSA-abcd-1234-wxyz")),
        ] {
            let mut given = given();
            given[key] = value.clone();
            assert_eq!(read(&given), None, "{key}: {value}");
        }
        let mut given = given();
        given["cve_id"] = json!("CVE-2099-1<");
        given["credits_detailed"][0]["type"] = json!("<i>");
        given["credits_detailed"][0]["user"] = json!(null);
        let advisory = read(&given).unwrap();
        assert_eq!(advisory.url, "https://forge.example/acme/widget/security/advisories/GHSA-abcd-1234-wxyz");
        assert_eq!((advisory.cve, advisory.credits[0].kind.as_str(), advisory.credits[0].login.as_str()), (None, "other", ""));
    }

    #[test]
    fn times_are_read_as_the_forge_may_give_them() {
        for (given, read) in [
            (json!("2099-01-02T03:04:05Z"), Some("2099-01-02T03:04:05Z")),
            (json!("2099-01-02T03:04:05.123Z"), Some("2099-01-02T03:04:05Z")),
            (json!("2099-01-02T03:04:05+00:00"), Some("2099-01-02T03:04:05Z")),
            (json!("2099-01-02T03:04:05.Z"), None),
            (json!("2099-01-02T03:04:05+01:00"), None),
            (json!("2099-01-02 03:04:05Z"), None),
            (json!(null), None),
        ] {
            assert_eq!(time(&given).as_deref(), read, "{given}");
        }
        // One that was not updated since has the latest time that something happened to it.
        // Nothing stands in for when it was created, and when it was closed is not told.
        let mut given = given();
        given["updated_at"] = json!(null);
        assert_eq!(read(&given).unwrap().updated, "2099-01-02T03:04:05Z");
        (given["closed_at"], given["withdrawn_at"]) = (json!("2099-03-04T05:06:07Z"), json!("2099-03-01T00:00:00Z"));
        given["created_at"] = json!(null);
        let advisory = read(&given).unwrap();
        assert_eq!((advisory.created.as_str(), advisory.updated.as_str()), ("", "2099-03-01T00:00:00Z"));
        given["withdrawn_at"] = json!(null);
        assert_eq!(read(&given).unwrap().updated, "");
    }

    #[test]
    fn the_private_fork_is_not_kept() {
        let kept = serde_json::to_string(&read(&given()).unwrap()).unwrap();
        assert!(!kept.contains("fork") && !kept.contains("widget-ghsa-abcd-1234-wxyz"), "{kept}");
    }

    #[test]
    fn credits_yet_to_answer_are_never_left_out() {
        let mut given = given();
        let mut credits: Vec<Value> = (0..MOST + 5).map(|at| json!({"user": {"login": format!("u{at}")}, "type": "finder", "state": "accepted"})).collect();
        credits.push(json!({"user": {"login": "late"}, "type": "finder", "state": "pending"}));
        given["credits_detailed"] = json!(credits);
        let advisory = read(&given).unwrap();
        assert_eq!(advisory.credits.len(), MOST);
        assert!(!advisory.done(Check::Credits));
    }

    #[test]
    fn a_published_advisory_keeps_only_what_the_forge_shows() {
        let mut given = given();
        given["credits_detailed"][1] = json!({"user": {"login": "shy"}, "type": "finder", "state": "declined"});
        given["credits_detailed"].as_array_mut().unwrap().push(json!({"user": {"login": "asked"}, "type": "finder", "state": "pending"}));
        let public = read(&given).unwrap().public_part();
        assert_eq!(public.credits.iter().map(|credit| credit.login.as_str()).collect::<Vec<_>>(), ["finder"]);
        assert_eq!((public.created.as_str(), public.accepted, public.comments), ("", None, None));
        assert!(State::Published.released() && State::Withdrawn.released() && !State::Closed.released() && !State::Draft.released() && !State::Triage.released());
    }

    #[test]
    fn only_the_fields_listed_are_in_the_public_part() {
        // Every field of it is set. A field that is added to `Advisory` fails this until it is set
        // here, and is then hidden unless `public_part` shows it.
        let mut given = given();
        (given["state"], given["published_at"]) = (json!("withdrawn"), json!("2099-02-01T00:00:00Z"));
        given["updated_at"] = json!("2099-03-02T00:00:00Z");
        let advisory = read(&given).unwrap();
        let (default, fields) = (serde_json::to_value(Advisory::default()).unwrap(), |advisory: &Advisory| serde_json::to_value(advisory).unwrap().as_object().unwrap().clone());
        let set = |advisory: &Advisory| fields(advisory).into_iter().filter(|(key, value)| default[key] != *value).map(|(key, _)| key).collect::<Vec<_>>();
        assert_eq!(set(&advisory).len(), default.as_object().unwrap().len(), "{:?}", set(&advisory));
        let mut shown = set(&advisory.clone().public_part());
        shown.sort();
        assert_eq!(shown, ["affected", "credits", "cve", "cvss", "described", "id", "published", "severity", "state", "summary", "updated", "url", "weaknesses"]);
        // When it was last updated says nothing of before it was published.
        assert_eq!(advisory.public_part().updated, "2099-03-02T00:00:00Z");
        given["updated_at"] = json!("2099-01-20T00:00:00Z");
        assert_eq!(read(&given).unwrap().public_part().updated, "2099-02-01T00:00:00Z");
        // Its state alone does not make it public.
        assert!(read(&given).unwrap().public());
        given["published_at"] = json!(null);
        assert!(!read(&given).unwrap().public());
    }

    #[test]
    fn long_text_is_cut_short_and_hidden_characters_are_dropped() {
        let mut given = given();
        given["summary"] = json!("a".repeat(1000));
        given["vulnerabilities"][0]["vulnerable_version_range"] = json!("\u{202E}< 1.2.3\u{200B}");
        let advisory = read(&given).unwrap();
        assert_eq!(advisory.summary.chars().count(), SUMMARY);
        assert!(advisory.summary.ends_with('…'));
        assert_eq!(advisory.affected[0].vulnerable, "< 1.2.3");
        assert_eq!(plain(Some("ok \u{2066}x\u{2069} \u{FEFF}y"), 0), "…");
        assert_eq!(plain(Some("ok \u{2066}x\u{2069} \u{FEFF}y"), 10), "ok x y");
        // Tags (which carry invisible text), soft hyphens, joiners, variation selectors, fillers.
        assert_eq!(plain(Some("a\u{E0041}\u{E0042}b\u{00AD}c\u{034F}d\u{FE0F}e\u{3164}f\u{E0100}g"), 50), "a b c d e f g");
    }

    #[test]
    fn a_vector_is_kept_only_whole_and_well_formed() {
        assert!(is_vector("CVSS:4.0/AV:N/AC:L/AT:N/PR:N/UI:N/VC:N/VI:N/VA:H/SC:N/SI:N/SA:N"));
        let long = format!("CVSS:3.1/{}", "AV:N/".repeat(60));
        for not in ["", "CVSS:2.0/AV:N", "CVSS:3.1/", "CVSS:3.1/AV:N/<x>", "CVSS:3.1/av:n", long.as_str()] {
            assert!(!is_vector(not), "{not}");
        }
        let mut given = given();
        given["cvss_severities"] = json!(null);
        given["cvss"] = json!({"vector_string": "CVSS:4.0/AV:N", "score": 9.1});
        assert_eq!(read(&given).unwrap().cvss, vec![("v4".to_string(), Score { score: Some(9.1), vector: "CVSS:4.0/AV:N".into() })]);
    }

    #[test]
    fn what_is_missing_before_publishing_is_known() {
        let advisory = read(&given()).unwrap();
        assert!(advisory.complete(), "{:?}", advisory.missing());
        let mut given = given();
        given["cve_id"] = json!(null);
        given["cwes"] = json!([]);
        given["cvss_severities"] = json!(null);
        given["cvss"] = json!({"vector_string": null, "score": null});
        given["vulnerabilities"][0]["package"]["ecosystem"] = json!(null);
        given["severity"] = json!(null);
        given["credits_detailed"][0]["state"] = json!("pending");
        // Only space is no description, and the fetch may give only whether there is one.
        assert!(read(&json!({"ghsa_id": "GHSA-abcd-1234-wxyz", "state": "draft", "description": true})).unwrap().described);
        given["description"] = json!("  \n");
        let advisory = read(&given).unwrap();
        assert_eq!(advisory.missing(), Check::ALL.to_vec());
        assert!(!advisory.complete());
        given["vulnerabilities"] = json!([]);
        assert!(!read(&given).unwrap().done(Check::Versions));
        // The score needs a severity as well as a vector.
        let mut given = self::given();
        given["severity"] = json!(null);
        assert_eq!(read(&given).unwrap().missing(), [Check::Severity, Check::Score]);
        // Each package needs its name, its ecosystem, and its affected and patched versions.
        for (key, what) in [("vulnerable_version_range", "/vulnerabilities/0"), ("patched_versions", "/vulnerabilities/0"), ("ecosystem", "/vulnerabilities/0/package"), ("name", "/vulnerabilities/0/package")] {
            let mut given = self::given();
            given.pointer_mut(what).unwrap()[key] = json!(null);
            assert_eq!(read(&given).unwrap().missing(), [Check::Versions], "{key}");
        }
        // The score has to be there, and be of the severity, or one of them if there are two.
        let scored = |severity: &str, v3: Value, v4: Value| {
            let mut given = self::given();
            given["severity"] = json!(severity);
            let score = |version: &str, score: Value| json!({"vector_string": format!("CVSS:{version}/AV:N"), "score": score});
            given["cvss_severities"] = json!({"cvss_v3": score("3.1", v3), "cvss_v4": score("4.0", v4)});
            read(&given).unwrap().missing()
        };
        for (severity, v3) in [("low", 0.1), ("low", 3.9), ("medium", 4.0), ("medium", 6.9), ("high", 7.0), ("high", 8.9), ("critical", 9.0), ("critical", 10.0)] {
            assert_eq!(scored(severity, json!(v3), json!(null)), [], "{severity} {v3}");
        }
        for (severity, v3) in [("critical", 0.0), ("low", 0.0), ("critical", 8.9), ("high", 9.0), ("medium", 3.9)] {
            assert_eq!(scored(severity, json!(v3), json!(null)), [Check::Score], "{severity} {v3}");
        }
        assert_eq!(scored("critical", json!(7.5), json!(9.3)), []);
        assert_eq!(scored("critical", json!(null), json!(null)), [Check::Score]);
    }

    #[test]
    fn a_declined_credit_does_not_hold_it_up() {
        let mut given = given();
        given["credits_detailed"][0]["state"] = json!("declined");
        assert!(read(&given).unwrap().complete());
    }

    #[test]
    fn only_one_being_worked_on_can_be_complete() {
        for state in ["triage", "published", "closed", "withdrawn"] {
            let mut given = given();
            given["state"] = json!(state);
            let advisory = read(&given).unwrap();
            assert!(!advisory.complete(), "{state}");
        }
    }

    #[test]
    fn a_search_finds_by_id_cve_and_summary() {
        let advisory = read(&given()).unwrap();
        for query in ["", "ghsa-abcd", "cve-2099", "LONG HEADER"] {
            assert!(advisory.found_by(query), "{query}");
        }
        assert!(!advisory.found_by("nothing"));
    }
}
