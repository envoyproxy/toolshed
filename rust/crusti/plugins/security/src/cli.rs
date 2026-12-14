//! The `security` command, which writes the files the plugin reads. `security linked` writes only
//! what is under embargo, so it needs `--unpublished`, and its file says `"unpublished": true`.
//! `security check-public <dir>` fails if a directory to be published has any such file
//! (`public`).
//!
//! `security advisories --repo <owner>/<name> [--forge https://<host>] [--unpublished]` reads
//! the repository's security advisories from the forge's API output on stdin, and writes the
//! file the plugin reads. The forge defaults to `https://github.com`.
//!
//! The input is JSON: lists of advisories or single advisories, one after another, as a paged
//! fetch returns them. Replace each description in the fetch with whether there is one, so the
//! text is never written anywhere. Write the file only after the whole fetch succeeds.
//! With the GitHub CLI:
//!
//! ```sh
//! set -euo pipefail
//! gh api --paginate "repos/<owner>/<name>/security-advisories?per_page=100" \
//!     --jq 'map(.description |= ((. // "") | test("\\S")))' \
//!   | security advisories --repo <owner>/<name> > advisories.json.new
//! mv advisories.json.new <data>/security/advisories.json
//! ```
//!
//! By default the command keeps only published advisories (published or withdrawn, with a
//! publication date), and only the fields the forge shows for them (`Advisory::public_part`).
//! Advisories in triage, drafts, and advisories closed without publication are under embargo. So
//! are the fields the forge hides on published advisories: when it was reported, and credits that
//! were not accepted. The command keeps all of this only with `--unpublished`. A file that contains
//! it must only be served where nobody else can read it.
//!
//! The forge gives a token that cannot read a repository's unpublished advisories only the
//! published ones, and does not say so. But it leaves out when they were reported, so with
//! `--unpublished` the command fails if a published one lacks that (`created_at`). An empty list
//! looks the same with such a token as without any advisories, so it is written, and the pages do
//! not say that there are none.
//!
//! The command checks the input with the same rules as the plugin's file (`Advisory::of_forge`)
//! and drops everything else, including the description. Unreadable advisories are skipped and
//! counted. The command fails if the input is not advisories at all, if an advisory belongs to
//! another repository, or if none of the input can be read. It also fails on empty input, which
//! is what a failed fetch produces. So it never writes a file from the wrong data, or an empty
//! file in place of real advisories.

use super::{Advisories, Advisory, ELSEWHERE, SCHEMA, State, plain};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Read;

const USAGE: &str = "usage: security advisories --repo <owner>/<name> [--forge https://<host>] [--unpublished] < <advisories as JSON>
       security linked --repo <owner>/<name> [--forge https://<host>] --unpublished < <issues and pull requests as JSON>
       security check-public <dir> [--allow-none]";

/// The default forge.
const GITHUB: &str = "https://github.com";

/// The flag that says the output may be embargoed.
const UNPUBLISHED: &str = "--unpublished";

/// Runs the command and returns its output. An error is one line of plain text, whatever was in
/// the input, so that no part of it can pass for a line of its own in a log.
pub fn run(args: &[String], input: impl Read, now: &str) -> Result<String, String> {
    match args.split_first().map(|(first, rest)| (first.as_str(), rest)) {
        Some(("advisories", rest)) => advisories_command(rest, input, now),
        Some(("linked", rest)) => linked_command(rest, input, now),
        Some(("check-public", [dir])) => super::public::check(std::path::Path::new(dir), false),
        Some(("check-public", [dir, flag])) if flag == "--allow-none" => super::public::check(std::path::Path::new(dir), true),
        _ => Err(USAGE.into()),
    }
    .map_err(|problem| if problem == USAGE { problem } else { plain(Some(&problem), 1000) })
}

/// A command's options, as given: each flag, and each option's value.
struct Options<'a>(BTreeMap<&'a str, Option<&'a str>>);

impl<'a> Options<'a> {
    /// Reads the options. Fails on one that is not known, is given twice or has no value.
    fn read(mut rest: &'a [String], flags: &[&str], valued: &[&str]) -> Result<Options<'a>, String> {
        let mut options = BTreeMap::new();
        while let Some((arg, after)) = rest.split_first() {
            rest = after;
            let value = match arg.as_str() {
                arg if flags.contains(&arg) => None,
                arg if valued.contains(&arg) => {
                    let Some((value, after)) = rest.split_first() else { return Err(USAGE.into()) };
                    rest = after;
                    Some(value.as_str())
                }
                _ => return Err(USAGE.into()),
            };
            if options.insert(arg.as_str(), value).is_some() {
                return Err(USAGE.into());
            }
        }
        Ok(Options(options))
    }

    fn has(&self, flag: &str) -> bool {
        self.0.contains_key(flag)
    }

    fn value(&self, option: &str) -> Result<&'a str, String> {
        self.0.get(option).copied().flatten().ok_or_else(|| USAGE.into())
    }

    /// The forge, or the default one.
    fn forge(&self) -> Result<&'a str, String> {
        let forge = self.value("--forge").unwrap_or(GITHUB);
        if is_forge(forge) { Ok(forge) } else { Err(format!("not a forge: {forge}")) }
    }
}

/// Whether this is a forge, `https://<host>`, where the host has only letters, digits, `-`
/// and `.`.
fn is_forge(forge: &str) -> bool {
    forge.strip_prefix("https://").is_some_and(|host| !host.is_empty() && host.len() <= 100 && !host.starts_with(['.', '-']) && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.'))
}

/// A file as these commands write it.
pub(crate) fn written(file: &impl serde::Serialize) -> Result<String, String> {
    serde_json::to_string(file).map(|text| text + "\n").map_err(|problem| problem.to_string())
}

fn text_of(mut input: impl Read) -> Result<String, String> {
    let mut text = String::new();
    input.read_to_string(&mut text).map_err(|problem| format!("the input cannot be read: {problem}"))?;
    Ok(text)
}

/// `security linked`: outputs the repository's issues and pull requests that link to
/// advisories.
fn linked_command(rest: &[String], input: impl Read, now: &str) -> Result<String, String> {
    let options = Options::read(rest, &[UNPUBLISHED], &["--repo", "--forge"])?;
    let (repo, forge) = (options.value("--repo")?, options.forge()?);
    if !options.has(UNPUBLISHED) {
        return Err(format!("what `security linked` writes is under embargo: give {UNPUBLISHED}, and keep it only where nobody else can read it"));
    }
    written(&super::linked::Linked::of_forge(&text_of(input)?, forge, repo, now)?)
}

fn advisories_command(rest: &[String], input: impl Read, now: &str) -> Result<String, String> {
    let options = Options::read(rest, &[UNPUBLISHED], &["--repo", "--forge"])?;
    let repo = options.value("--repo")?;
    if !super::is_repo(repo) {
        return Err(format!("not a repository: {repo}"));
    }
    let collected = advisories(options.forge()?, repo, input, options.has(UNPUBLISHED), now)?;
    if collected.skipped > 0 {
        eprintln!("{} advisories could not be read and were left out", collected.skipped);
    }
    written(&collected)
}

/// Reads the advisories of `repo` from the input into the plugin's file format, most recently
/// updated first. Keeps embargoed data only if `unpublished` is set.
pub fn advisories(forge: &str, repo: &str, input: impl Read, unpublished: bool, now: &str) -> Result<Advisories, String> {
    let mut advisories: Vec<Advisory> = Vec::new();
    let (mut values, mut read, mut left_out) = (0, 0, 0);
    // How many are published, and how many of those do not say when they were reported.
    let (mut released, mut undated) = (0, 0);
    // The skipped advisories, each with whether it claimed to be published. An advisory with a
    // valid id is listed once per id. One without a valid id is listed every time it appears.
    let mut skipped: Vec<(Option<String>, bool)> = Vec::new();
    for value in serde_json::Deserializer::from_reader(input).into_iter::<Value>() {
        let value = value.map_err(|problem| format!("the input is not JSON: {}", super::place(&problem)))?;
        values += 1;
        let given = match value {
            Value::Array(list) => list,
            one => vec![one],
        };
        for given in given {
            read += 1;
            // An entry with no id is not an advisory. The error from a failed fetch has none, for
            // example. Fail, because the input is not advisories.
            let Some(id) = given["ghsa_id"].as_str() else { return Err(if unpublished { format!("input entry {read} is not an advisory: it has no ghsa_id") } else { "an input entry is not an advisory: it has no ghsa_id".into() }) };
            // Name the advisory by its place and id only when the file may hold embargoed data.
            // Its place says how many there are that are not published.
            let said = match unpublished {
                true if super::is_ghsa(id) => format!("advisory {read} ({id})"),
                true => format!("advisory {read}"),
                false => "an advisory".to_string(),
            };
            let public = given["state"].as_str().and_then(|state| State::of(&state.to_ascii_lowercase())).is_some_and(State::released);
            if public {
                released += 1;
                undated += usize::from(given["created_at"].as_str().is_none());
            }
            // Skip and report an unreadable advisory. An advisory of another repository means the
            // input is not for this repository at all, so fail.
            let advisory = match Advisory::read(&given, forge, repo) {
                Ok(advisory) => advisory,
                Err(why) if why == ELSEWHERE => return Err(format!("{said} does not belong to {repo}: {why}")),
                Err(why) => {
                    if unpublished || public {
                        eprintln!("{said} was left out: {why}");
                    }
                    let id = Some(id.to_string()).filter(|id| super::is_ghsa(id));
                    if id.is_none() || !skipped.iter().any(|(other, _)| *other == id) {
                        skipped.push((id, public));
                    }
                    left_out += 1;
                    continue;
                }
            };
            let advisory = match unpublished {
                true => advisory,
                false if advisory.public() => advisory.public_part(),
                // One with no publication date cannot be shown to be public.
                false if advisory.state.released() => {
                    eprintln!("{said} was left out: it has no publication date");
                    skipped.push((Some(advisory.id), true));
                    left_out += 1;
                    continue;
                }
                false => continue,
            };
            advisories.retain(|kept| kept.id != advisory.id);
            advisories.push(advisory);
        }
    }
    if values == 0 {
        return Err("the input is empty: a repository with no advisories gives an empty list".into());
    }
    // The forge tells when a published advisory was reported only to who can see it whole. If it
    // is not told for some, the token may only see those it was let in to, and others that are not
    // published would be missing with nothing to show it. So one is enough to fail.
    if unpublished && undated > 0 {
        let which = if undated == released { "no" } else { "not every" };
        return Err(format!("the token may not see all the unpublished advisories of {repo}: {which} published advisory has created_at, which the forge leaves out for a token that cannot see them. Use one that can, keep created_at in the fetch, or leave out {UNPUBLISHED}"));
    }
    if read > 0 && left_out == read {
        return Err("no advisory in the input could be read".into());
    }
    // Drop skipped advisories that were read successfully elsewhere in the input. A file that may
    // be public counts only those that claimed to be published, and keeps no ids.
    skipped.retain(|(id, _)| !advisories.iter().any(|kept| Some(&kept.id) == id.as_ref()));
    let (count, unreadable) = if unpublished {
        (skipped.len(), skipped.into_iter().filter_map(|(id, _)| id).collect())
    } else {
        (skipped.iter().filter(|(_, public)| *public).count(), Vec::new())
    };
    advisories.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.id.cmp(&b.id)));
    Ok(Advisories { schema: SCHEMA, repo: repo.into(), generated: now.into(), unpublished, skipped: count, unreadable, advisories })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::State;
    use crate::tests::{FORGE, given};
    use serde_json::json;

    fn args(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
    }

    fn with(id: &str, state: &str, updated: &str) -> Value {
        let mut given = given();
        given["ghsa_id"] = json!(id);
        given["html_url"] = json!(format!("https://forge.example/acme/widget/security/advisories/{id}"));
        given["state"] = json!(state);
        given["updated_at"] = json!(updated);
        if ["published", "withdrawn"].contains(&state) {
            given["published_at"] = json!("2097-01-01T00:00:00Z");
        }
        given
    }

    #[test]
    fn pages_of_advisories_make_one_file() {
        let older = with("GHSA-0000-0000-0000", "published", "2098-01-01T00:00:00Z");
        let newer = with("GHSA-1111-1111-1111", "withdrawn", "2099-01-01T00:00:00Z");
        // Pages as `--jq 'map(...)'` outputs them, plus a single advisory.
        let input = format!("[{older}]\n[]\n{newer}\n");
        let said = run(&args(&["advisories", "--repo", "acme/widget", "--forge", "https://forge.example"]), input.as_bytes(), "2099-02-02T00:00:00Z").unwrap();
        assert!(!said.contains("SECRET"));
        let made: Advisories = serde_json::from_str(&said).unwrap();
        assert_eq!((made.schema, made.repo.as_str(), made.generated.as_str(), made.unpublished), (SCHEMA, "acme/widget", "2099-02-02T00:00:00Z", false));
        assert_eq!(made.advisories.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["GHSA-1111-1111-1111", "GHSA-0000-0000-0000"]);
    }

    #[test]
    fn those_under_embargo_are_kept_only_when_asked() {
        let input: String = ["triage", "draft", "published", "closed", "withdrawn"]
            .iter()
            .enumerate()
            .map(|(at, state)| with(&format!("GHSA-{at}{at}{at}{at}-0000-0000"), state, "2099-01-01T00:00:00Z").to_string())
            .collect();
        let kept = |unpublished| advisories(FORGE, "acme/widget", input.as_bytes(), unpublished, "now").unwrap().advisories;
        // A closed advisory was never published.
        assert_eq!(kept(false).into_iter().map(|a| a.state).collect::<Vec<_>>(), [State::Published, State::Withdrawn]);
        assert_eq!(kept(true).len(), 5);
        // Published advisories keep only the fields the forge shows.
        let published = &kept(false)[0];
        assert_eq!((published.created.as_str(), published.comments, published.accepted), ("", None, None));
        assert!(published.credits.iter().all(|credit| credit.state == "accepted"));
        let all = &kept(true)[2];
        assert!(!all.created.is_empty() && all.comments.is_some() && all.accepted.is_some());
        let said = run(&args(&["advisories", "--unpublished", "--forge", FORGE, "--repo", "acme/widget"]), input.as_bytes(), "now").unwrap();
        assert!(said.contains("\"unpublished\":true") && said.contains("\"triage\""));
    }

    #[test]
    fn the_examples_make_the_pages_the_preview_is_checked_for() {
        let read = |command: &str, input: &str| run(&args(&[command, "--repo", "acme/widget", "--forge", FORGE, "--unpublished"]), input.as_bytes(), "2099-02-02T00:00:00Z").unwrap();
        let made: Advisories = serde_json::from_str(&read("advisories", include_str!("../example.json"))).unwrap();
        let linked: crate::linked::Linked = serde_json::from_str(&read("linked", include_str!("../example-issues.json"))).unwrap();
        // One of each kind is listed, and one draft has all its details, and a pull request.
        let listed = |query: &[(&str, &str)]| {
            let asked = crate::views::Asked::of(&query.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect::<Vec<_>>());
            asked.listed(&made).into_iter().map(|advisory| advisory.id.as_str()).collect::<Vec<_>>()
        };
        assert_eq!((listed(&[("state", "triage")]).len(), listed(&[("state", "draft")]).len(), listed(&[("state", "all")]).len()), (1, 2, 6));
        assert_eq!(listed(&[("resolution", "complete")]), ["GHSA-3333-3333-3333"]);
        assert_eq!(linked.pulls(made.advisories.iter().find(|advisory| advisory.id == "GHSA-3333-3333-3333").unwrap()), "1 merged");
        assert!(include_str!("../../../pages.yaml").contains("route: 'security?advisory=GHSA-3333-3333-3333'"));
    }

    #[test]
    fn what_is_under_embargo_is_written_only_when_asked_and_says_so() {
        let linked = |more: &[&str]| run(&args(&[&["linked", "--repo", "acme/widget"], more].concat()), "[]".as_bytes(), "now");
        assert!(linked(&[]).unwrap_err().contains("under embargo: give --unpublished"));
        assert!(linked(&["--unpublished"]).unwrap().contains("\"unpublished\":true"));
    }

    #[test]
    fn an_error_says_where_and_not_what() {
        let of = |command: &str, input: &str| run(&args(&[command, "--repo", "acme/widget", "--unpublished"]), input.as_bytes(), "now").unwrap_err();
        for problem in [of("linked", r#"[{"number": "SECRET"}]"#), of("advisories", "[SECRET]")] {
            assert!(problem.contains("line ") && problem.contains(" column ") && !problem.contains("SECRET"), "{problem}");
        }
        assert_eq!(of("linked", r#"[{"number": 7, "state": "SECRET"}]"#), "#7 has an unknown state");
        // Whatever an argument has, the error is one line, so no part of it is a line of its own.
        let problem = run(&args(&["advisories", "--repo", "a\n::warning::b\u{1b}[31m"]), "".as_bytes(), "now").unwrap_err();
        assert!(problem.contains("a ::warning::b") && !problem.chars().any(char::is_control), "{problem}");
    }

    #[test]
    fn one_said_to_be_published_with_no_date_is_left_out_of_a_public_file() {
        let mut undated = with("GHSA-1111-1111-1111", "published", "2099-01-01T00:00:00Z");
        undated["published_at"] = json!(null);
        let input = format!("[{}, {undated}]", with("GHSA-0000-0000-0000", "published", "2099-01-01T00:00:00Z"));
        let made = advisories(FORGE, "acme/widget", input.as_bytes(), false, "now").unwrap();
        assert_eq!((made.advisories.len(), made.skipped, made.unreadable.len()), (1, 1, 0));
        assert_eq!(made.advisories[0].created, "");
        assert_eq!(advisories(FORGE, "acme/widget", input.as_bytes(), true, "now").unwrap().advisories.len(), 2);
    }

    #[test]
    fn an_advisory_given_twice_is_kept_once() {
        let input = format!("{}{}", given(), given());
        assert_eq!(advisories(FORGE, "acme/widget", input.as_bytes(), true, "now").unwrap().advisories.len(), 1);
    }

    #[test]
    fn a_token_that_may_not_see_all_of_them_fails() {
        let one = |id: &str, state: &str, created: bool| {
            let mut one = with(id, state, "2099-01-01T00:00:00Z");
            one["published_at"] = if State::of(state).unwrap().released() { json!("2099-01-01T00:00:00Z") } else { json!(null) };
            if !created {
                one["created_at"] = json!(null);
            }
            one
        };
        let of = |given: serde_json::Value, unpublished| advisories(FORGE, "acme/widget", given.to_string().as_bytes(), unpublished, "now").map(|made| made.advisories.len());
        let (a, b, c) = ("GHSA-1111-1111-1111", "GHSA-2222-2222-2222", "GHSA-3333-3333-3333");
        let none = json!([one(a, "published", false), one(b, "withdrawn", false)]);
        let problem = of(none.clone(), true).unwrap_err();
        assert!(problem.contains("the token may not see all") && problem.contains("no published advisory has created_at") && !problem.contains("GHSA"), "{problem}");
        // One is enough, whether or not others, or drafts, can be seen.
        for mixed in [json!([one(a, "published", true), one(b, "published", false)]), json!([one(a, "published", true), one(b, "withdrawn", false), one(c, "draft", true)])] {
            assert!(of(mixed.clone(), true).unwrap_err().contains("not every published advisory has created_at"));
            assert_eq!(of(mixed, false), Ok(2));
        }
        // One left out of the fetch is the same as one that is null.
        let mut absent = one(a, "published", true);
        absent.as_object_mut().unwrap().remove("created_at");
        assert!(of(json!([absent]), true).is_err());
        // It is what is expected of a file of the published, and nothing is to be had from one
        // that is not published, or from none at all.
        assert_eq!(of(none, false), Ok(2));
        assert_eq!(of(json!([one(a, "published", true), one(b, "withdrawn", true)]), true), Ok(2));
        assert_eq!(of(json!([one(a, "draft", false)]), true), Ok(1));
        assert_eq!(of(json!([]), true), Ok(0));
    }

    #[test]
    fn what_is_not_advisories_fails() {
        let run = |args: &[&str], input: &str| run(&self::args(&[args, &["--forge", FORGE]].concat()), input.as_bytes(), "now");
        assert!(run(&["advisories"], "").unwrap_err().starts_with("usage"));
        assert!(run(&["advisories", "--repo", "a/b", "--other"], "").unwrap_err().starts_with("usage"));
        assert!(run(&["advisories", "--repo", "a/b", "--repo", "a/b"], "").unwrap_err().starts_with("usage"));
        assert!(run(&["advisories", "--repo"], "").unwrap_err().starts_with("usage"));
        for forge in ["http://x.example", "https://u@x.example", "https://x.example/", "https://"] {
            let problem = super::run(&args(&["advisories", "--repo", "a/b", "--forge", forge]), "[]".as_bytes(), "now").unwrap_err();
            assert!(problem.starts_with("not a forge"), "{forge}: {problem}");
        }
        // The forge defaults to GitHub.
        assert!(super::run(&args(&["advisories", "--repo", "acme/widget"]), format!("[{}]", given()).as_bytes(), "now").unwrap_err().contains("does not belong to acme/"));
        // Advisories of another repository fail.
        assert!(run(&["advisories", "--repo", "acme/other"], &given().to_string()).unwrap_err().contains("does not belong to acme/"));
        assert!(run(&["advisories", "--repo", "not a repo"], "").unwrap_err().starts_with("not a repository"));
        assert!(run(&["advisories", "--repo", "acme/widget"], "{").unwrap_err().starts_with("the input is not JSON"));
        let mut bad = given();
        bad["state"] = json!("other");
        bad["ghsa_id"] = json!("GHSA-8888-8888-8888");
        bad["html_url"] = json!(null);
        // An unreadable advisory is skipped and counted.
        let mut other = given();
        other["ghsa_id"] = json!("GHSA-9999-9999-9999");
        other["html_url"] = json!(null);
        other["state"] = json!("PUBLISHED");
        let made: Advisories = serde_json::from_str(&run(&["advisories", "--repo", "acme/widget", "--unpublished"], &format!("[{}, {bad}, {other}]", given())).unwrap()).unwrap();
        assert_eq!((made.advisories.len(), made.skipped), (2, 1));
        assert_eq!(made.advisories.iter().find(|a| a.id == "GHSA-9999-9999-9999").unwrap().url, "https://forge.example/acme/widget/security/advisories/GHSA-9999-9999-9999");
        // The error output of a failed fetch is not advisories. A list where no advisory can be
        // read also fails.
        assert_eq!(run(&["advisories", "--repo", "acme/widget"], r#"{"message":"Not Found","status":"404"}"#).unwrap_err(), "an input entry is not an advisory: it has no ghsa_id");
        assert_eq!(run(&["advisories", "--repo", "acme/widget"], &format!("[{bad}, {bad}]")).unwrap_err(), "no advisory in the input could be read");
        // An advisory whose page link or API link points to another repository fails the
        // command, even when its id is invalid.
        let mut api = given();
        api["html_url"] = json!(null);
        api["url"] = json!("https://api.forge.example/repos/evil/other/security-advisories/GHSA-abcd-1234-wxyz");
        assert!(run(&["advisories", "--repo", "acme/widget"], &api.to_string()).unwrap_err().contains("does not belong to acme/widget"));
        api["url"] = json!("https://api.forge.example/repos/acme/widget/security-advisories/GHSA-abcd-1234-wxyz");
        assert!(run(&["advisories", "--repo", "acme/widget", "--unpublished"], &api.to_string()).is_ok());
        let mut elsewhere = bad.clone();
        elsewhere["ghsa_id"] = json!("nope");
        elsewhere["html_url"] = json!("https://forge.example/evil/other/security-advisories/nope");
        assert!(run(&["advisories", "--repo", "acme/widget"], &elsewhere.to_string()).unwrap_err().contains("does not belong to acme/widget"));
        // Where one is in the input is said only with `--unpublished`, as it says how many are
        // not published.
        let mut elsewhere_after = vec![given(), given()];
        elsewhere_after[1]["html_url"] = json!("https://forge.example/evil/other/security/advisories/GHSA-abcd-1234-wxyz");
        let input = serde_json::to_string(&elsewhere_after).unwrap();
        assert!(run(&["advisories", "--repo", "acme/widget"], &input).unwrap_err().starts_with("an advisory does not belong"));
        assert!(run(&["advisories", "--repo", "acme/widget", "--unpublished"], &input).unwrap_err().starts_with("advisory 2 (GHSA-abcd-1234-wxyz) does not belong"));
        // A file that may be public counts only skipped advisories that claimed to be
        // published, and keeps no ids.
        let mut unknown_id = bad.clone();
        unknown_id["ghsa_id"] = json!("");
        unknown_id["state"] = json!("Published?");
        let mut published_id = bad.clone();
        published_id["ghsa_id"] = json!("GHSA-7777");
        published_id["state"] = json!("published");
        let public: Advisories =
            serde_json::from_str(&run(&["advisories", "--repo", "acme/widget"], &format!("[{}, {bad}, {unknown_id}, {published_id}, {published_id}]", with("GHSA-0000-0000-0000", "published", "2099-01-01T00:00:00Z"))).unwrap()).unwrap();
        assert_eq!((public.skipped, public.unreadable.len()), (2, 0));
        // A file with unpublished advisories counts every skipped advisory. Each one without a
        // valid id counts separately. The file keeps the valid ids.
        let all: Advisories = serde_json::from_str(&run(&["advisories", "--repo", "acme/widget", "--unpublished"], &format!("[{}, {bad}, {bad}, {unknown_id}, {unknown_id}]", given())).unwrap()).unwrap();
        assert_eq!((all.skipped, all.unreadable.clone()), (3, vec!["GHSA-8888-8888-8888".to_string()]));
        // An API link matches the repository only by its whole path.
        let mut crafted = given();
        crafted["html_url"] = json!(null);
        crafted["url"] = json!("https://evil.example/repos/evil/other/security-advisories/GHSA-abcd-1234-wxyz?x=/repos/acme/widget/security-advisories/GHSA-abcd-1234-wxyz");
        assert!(run(&["advisories", "--repo", "acme/widget"], &crafted.to_string()).unwrap_err().contains("does not belong to acme/widget"));
        // Empty input is what a failed fetch gives, so it fails. An empty list means no advisories.
        assert!(run(&["advisories", "--repo", "acme/widget"], "").unwrap_err().starts_with("the input is empty"));
        assert!(run(&["advisories", "--repo", "acme/widget"], "[]").unwrap().contains("\"advisories\":[]"));
    }
}
