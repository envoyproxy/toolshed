//! The patches on each branch that a release is made from, as `patches.json` has them, and the
//! patch set that is made of a release's. `security patches` writes the file (`patches`), so the
//! browser never runs git. The pages read from each patch whether its commit names the advisory
//! that it fixes, and whether its message has a description.
//!
//! A patch set is a `.zip` that the reader downloads from the release page. Each line's patches
//! go in a directory named for the line's version, with a README that says how to apply them with
//! `git am`.

use crate::branches::{Branch, Commit, Is, same_sha};
use crate::inputs::{self, Inputs};
use crate::releases::{Release, Releases};
use crate::undone::Undoes;
use crate::verdict::{self, Evidence, Is as Good, Mark};
use crusti_sdk::file::{File, Saved};
use crusti_sdk::model::{Files, Kind, Named};
use crusti_sdk::slot::Message;
use crusti_sdk::view::{Action, Cell, Control, Head, Link, LinkLook, Node, Table, TableLook, View};
use serde::{Deserialize, Serialize};

/// The data kind of the patches file.
pub const PATCHES: Kind = Kind("security/patches");
/// The path of the file under the site's data.
pub const PATCHES_FILES: Files = Files { at: "security/patches", named: Named::One };
/// The file's schema version. Bump it when the format changes.
pub const SCHEMA: u32 = 2;
/// The message that builds the archive.
pub const BUILD: &str = "security/patch-set";
/// The command that applies a line's patches, with `{dir}` and `{version}` as in a README. A
/// README has it as `{apply}`, and `security patches` runs it to check them. `--keep-cr` is for
/// files with CRLF line ends, which `git am` would otherwise change or fail on.
pub const APPLY: &str = "git am --keep-cr {dir}/{version}/*.patch";

/// The command that applies the patches in a directory.
pub fn applying(dir: &str, version: &str) -> String {
    filled(APPLY, &[("dir", dir), ("version", version)])
}

/// The patches on every branch that an unreleased release is made from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Patches {
    pub schema: u32,
    /// Whether the file has what is under embargo, which it always does.
    pub unpublished: bool,
    pub generated: String,
    /// The releases it was made from, by their digest (`Releases::digest`).
    pub releases: String,
    pub lines: Vec<Line>,
}

impl Patches {
    /// The patch that was made from a commit.
    pub fn of(&self, sha: &str) -> Option<&Patch> {
        self.lines.iter().flat_map(|line| &line.patches).find(|patch| patch.sha().is_some_and(|of| same_sha(&of, sha)))
    }
}

/// One line's patch branch and the upstream it sits on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// The branch set the line belongs to.
    pub set: String,
    /// The line, as the releases name it: `main`, or a release branch.
    pub line: String,
    /// The patch branch.
    pub branch: String,
    /// The upstream branch: one commit on top of the base.
    pub upstream: String,
    /// The commit the patches apply on: the upstream's first parent.
    pub base: Option<String>,
    /// The branch that shows the base is public, as `<remote>/<branch>`, if one does.
    pub public: Option<String>,
    /// The upstream's tip commit. The patches start after it.
    pub on: Option<String>,
    /// The patch branch's tip commit.
    pub tip: Option<String>,
    /// The patches, in the order to apply them.
    pub patches: Vec<Patch>,
    /// Why there are no patches, or why they do not apply.
    pub problem: Option<String>,
    /// Whether the base is public, and `APPLY`, run there, gives the branch's files apart from the
    /// upstream's own commit.
    pub applies: bool,
    /// The names of the patches that change nothing, which `git am` stops on.
    pub empty: Vec<String>,
}

impl Line {
    /// Why its patches cannot be given out, if they cannot: they are not shown to apply on a
    /// commit that is public.
    pub fn unusable(&self) -> Option<String> {
        let applies = self.applies && self.problem.is_none() && self.base.is_some() && self.public.is_some() && !self.patches.is_empty() && self.empty.is_empty();
        (!applies).then(|| self.problem.as_deref().unwrap_or("they are not shown to apply on a public commit").trim_end_matches('.').to_string())
    }
}

/// A patch, with the file name and text that `git format-patch` gives it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    pub name: String,
    pub text: String,
}

/// The GHSA and CVE ids a patch names: in its commit message, and in the lines it adds to a file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mentions {
    pub message: Vec<String>,
    pub file: Vec<String>,
}

impl Patch {
    /// The commit the patch was made from: the sha on its first line, as `git format-patch`
    /// writes it.
    pub fn sha(&self) -> Option<String> {
        let sha = self.text.strip_prefix("From ")?.split(' ').next()?;
        (sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit())).then(|| sha.to_ascii_lowercase())
    }

    /// The title and the body of the patch's commit message, and its diff.
    fn parts(&self) -> (String, &str, &str) {
        let (head, diff) = match self.text.find("\n---\n").or_else(|| self.text.find("\ndiff --git ")) {
            Some(at) => self.text.split_at(at),
            None => (self.text.as_str(), ""),
        };
        // What is above the first empty line is headers, the title among them.
        let (headers, body) = head.split_once("\n\n").unwrap_or((head, ""));
        let title = headers.split_once("\nSubject: ").map_or("", |(_, title)| title);
        let title: Vec<&str> = title.lines().enumerate().take_while(|(at, line)| *at == 0 || line.starts_with([' ', '\t'])).map(|(_, line)| line).collect();
        (decoded(&title.concat()), body, diff)
    }

    /// Its subject as `git am` says it as it applies it, cleaned as `git mailinfo` cleans it: what
    /// is before it, as `[PATCH n/m]`, any other `[...]`, `Re:` and `:`, taken off until there is
    /// none, and each run of spaces made one.
    pub fn subject(&self) -> String {
        let title = self.parts().0;
        let mut rest = title.as_str();
        loop {
            let trimmed = rest.trim_start().trim_start_matches(':');
            if let Some(after) = trimmed.get(..3).filter(|start| start.eq_ignore_ascii_case("re:")).map(|_| &trimmed[3..]) {
                rest = after;
            } else if let Some((_, after)) = trimmed.strip_prefix('[').and_then(|inside| inside.split_once(']')) {
                rest = after;
            } else if trimmed.len() != rest.len() {
                rest = trimmed;
            } else {
                break;
            }
        }
        rest.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Whether it is the fix of an advisory, by its GHSA or CVE id: a line of its message's body
    /// that says `Fix:` or `Fixes:` names it, or, if none says so, its message does.
    pub fn fixes(&self, ghsa: &str, cve: Option<&str>) -> bool {
        let (_, body, _) = self.parts();
        let said: Vec<&str> = body.lines().filter(|line| ["fix:", "fixes:"].iter().any(|word| line.trim_start().get(..word.len()).is_some_and(|start| start.eq_ignore_ascii_case(word)))).collect();
        let ids = if said.is_empty() { self.ids() } else { crate::linked::ids_in(&said.join("\n")) };
        ids.iter().any(|id| id.eq_ignore_ascii_case(ghsa) || cve.is_some_and(|cve| id.eq_ignore_ascii_case(cve)))
    }

    /// The whole of its commit message.
    fn message(&self) -> String {
        let (title, body, _) = self.parts();
        format!("{title}\n\n{body}")
    }

    /// Whether its commit message has a description, besides its title, which is given as the
    /// branch has it (`message::describes`).
    pub fn described(&self, title: &str) -> bool {
        crate::message::describes(title, self.parts().1)
    }

    /// The ids that its commit message names.
    pub fn ids(&self) -> Vec<String> {
        crate::linked::ids_in(&self.message())
    }

    /// What its commit message says of taking another commit out. A message can have a `---` of
    /// its own, where `git am` ends it, so this goes on to the one above the list of files.
    pub fn undoes(&self) -> Undoes {
        let body = self.text.split_once("\n\n").map_or("", |(_, body)| body);
        let listed = |at: &usize| {
            let mut lines = body[at + 5..].lines().skip_while(|line| line.starts_with(' ') && line.contains(" | "));
            lines.next().is_some_and(|line| line.starts_with(' ') && (line.contains(" file changed") || line.contains(" files changed")))
        };
        let end = body.match_indices("\n---\n").map(|(at, _)| at).filter(listed).last().or_else(|| body.find("\ndiff --git "));
        Undoes::of(end.map_or(body, |end| &body[..end]))
    }

    /// Whether it has a file that is not text, whose content is not read for ids.
    pub fn binary(&self) -> bool {
        self.parts().2.lines().any(|line| line == "GIT binary patch" || line.starts_with("Binary files "))
    }

    /// Every GHSA and CVE id that whoever gets the patch reads in what it brings, wherever it is:
    /// its headers and message, what is under the message, the names of its files and the lines it
    /// adds. One in a line that it leaves or takes out was there before it. What is in a file that
    /// is not text is not read (`binary`).
    pub fn reveals(&self) -> Vec<String> {
        let (headers, rest) = self.text.split_once("\n\n").unwrap_or((&self.text, ""));
        let headers = headers.replace("\r", "").replace("\n ", " ").replace("\n\t", " ");
        let mut text: Vec<String> = headers.lines().map(decoded).collect();
        let (mut diff, mut binary) = (false, false);
        for line in rest.lines() {
            if line.starts_with("diff --git ") {
                (diff, binary) = (true, false);
            }
            binary |= diff && line == "GIT binary patch";
            if !diff || !(binary || line.starts_with([' ', '-', '@'])) {
                text.push(line.into());
            }
        }
        crate::ids::every(&text.join("\n"))
    }

    /// The ids the patch names in its commit message, and in the lines it adds to `file`. The
    /// message is the subject and body, up to the `---` before the diff.
    pub fn named(&self, changelog: &[String]) -> Mentions {
        let diff = self.parts().2;
        let mut added = String::new();
        // A file is the changelog's if it is one of its paths, or under one.
        let of_changelog = |file: &str| changelog.iter().any(|path| file == path || file.strip_prefix(path.as_str()).is_some_and(|rest| rest.starts_with('/')));
        if !changelog.is_empty() {
            let mut inside = false;
            for line in diff.lines() {
                if let Some(paths) = line.strip_prefix("diff --git ") {
                    inside = paths.rsplit_once(" b/").is_some_and(|(_, file)| of_changelog(file));
                } else if inside && line.starts_with('+') && !line.starts_with("+++") {
                    added.push_str(&line[1..]);
                    added.push('\n');
                }
            }
        }
        Mentions { message: self.ids(), file: crate::linked::ids_in(&added) }
    }
}

/// A header as it was before it was encoded for an email: `git format-patch` writes a title that is
/// not all ASCII as `=?UTF-8?q?...?=`, over several lines if it is long. What is not encoded that
/// way stays as it is.
fn decoded(header: &str) -> String {
    let (mut text, mut bytes, mut rest) = (String::new(), Vec::new(), header);
    while let Some((before, (inside, after))) = rest.split_once("=?").and_then(|(before, word)| Some((before, encoded(word)?))) {
        // The space between two encoded words is only of the encoding, and a character can go on
        // from one to the next.
        if bytes.is_empty() || !before.trim().is_empty() {
            text.push_str(&String::from_utf8_lossy(&std::mem::take(&mut bytes)));
            text.push_str(before);
        }
        bytes.extend(inside);
        rest = after;
    }
    text + &String::from_utf8_lossy(&bytes) + rest
}

/// The bytes of an encoded word, given after its `=?`, and what is after it.
fn encoded(word: &str) -> Option<(Vec<u8>, &str)> {
    let mut parts = word.splitn(3, '?');
    let (charset, how, rest) = (parts.next()?, parts.next()?, parts.next()?);
    let (data, after) = rest.split_once("?=")?;
    if !charset.eq_ignore_ascii_case("utf-8") || !how.eq_ignore_ascii_case("q") {
        return None;
    }
    let mut bytes = Vec::new();
    let mut data = data.bytes();
    while let Some(byte) = data.next() {
        bytes.push(match byte {
            b'_' => b' ',
            b'=' => u8::from_str_radix(&String::from_utf8(vec![data.next()?, data.next()?]).ok()?, 16).ok()?,
            byte => byte,
        });
    }
    Some((bytes, after))
}

/// How the patch set is named and documented, as the releases file sets it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// The start of the archive's name: `<prefix>-<release slug>[.<suffix>].zip`.
    pub prefix: String,
    /// The README in each line's directory. It can use `{version}`, `{line}`, `{branch}`,
    /// `{commit}`, `{archive}`, `{dir}` and `{apply}`. `{dir}` is where the archive unpacks to:
    /// its name, or `.` if it is flat.
    pub readme: String,
    /// The README at the top of the archive. It can use `{release}` and `{archive}`.
    pub index: String,
    /// What a line is called in `{branch}`, with `{line}`. main is always main.
    pub branch: String,
    /// The command that applies a line's patches, as `{apply}` says it, with `{dir}` and
    /// `{version}`. It is checked if it is `APPLY` but for the directory the archive is unpacked
    /// in, `--keep-cr` if no patch has a CR (`Settings::checked`), and `*patch` for `*.patch`.
    pub apply: String,
    /// Whether the READMEs and the lines' directories are at the top of the archive, and not in a
    /// directory of its name.
    pub flat: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            prefix: "patches".into(),
            readme: "# Patches for {line}\n\nThese patches apply on {line} at commit {commit}. In a clone of the repository:\n\n```console\n$ unzip {archive}\n$ git checkout {commit}\n$ {apply}\n```\n".into(),
            index: "# {release}\n\nUnpack this with `unzip {archive}`. Each directory has the patches for one branch, and a README that says how to apply them.\n".into(),
            branch: "{line}".into(),
            apply: APPLY.into(),
            flat: false,
        }
    }
}

impl Settings {
    /// Whether the README applies the patches with the command that was checked, and no other.
    /// `cr` is whether a patch has a CR, which `git am` keeps only with `--keep-cr`.
    pub fn checked(&self, cr: bool) -> bool {
        let readme = self.readme.replace(APPLY, "{apply}");
        let alone = readme.contains("{apply}") && !["git am", "git apply", "git-am", "git-apply", "patch -"].iter().any(|other| readme.contains(other));
        alone && self.applies_as_checked(cr)
    }

    /// Whether `apply` does what `APPLY` does, wherever the archive was unpacked.
    fn applies_as_checked(&self, cr: bool) -> bool {
        // Split on spaces alone, so a line end or tab cannot make it two commands.
        let words: Vec<&str> = self.applying().trim_matches(' ').split(' ').filter(|word| !word.is_empty()).collect();
        let (keep, path) = match words[..] {
            ["git", "am", "--keep-cr", path] => (true, path),
            ["git", "am", path] => (false, path),
            _ => return false,
        };
        let glob = path.strip_suffix("/{version}/*.patch").or_else(|| path.strip_suffix("/{version}/*patch"));
        // A directory that the shell takes as it is, and that is not an option.
        let plain = |dir: &str| !dir.is_empty() && !dir.starts_with('-') && dir.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-'));
        // Unless it is flat, the archive unpacks into a directory of its name, so the path ends in it.
        let unpacked = |dir: &str| dir == "{dir}" || if self.flat { plain(dir) } else { dir.strip_suffix("/{dir}").is_some_and(plain) };
        (keep || !cr) && glob.is_some_and(unpacked)
    }

    /// The command that applies the patches, as a README says it.
    fn applying(&self) -> &str {
        if self.apply.trim().is_empty() { APPLY } else { &self.apply }
    }
}

/// What the reader chose in the dialog, from the page's query. The archive is named
/// `<prefix>-<name>[.<suffix>].zip`. Without a suffix, a timestamp takes its place unless
/// `stamp` is off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chosen {
    pub release: String,
    /// The patch set's name. Empty means the release's slug.
    pub name: String,
    /// Empty means the settings' prefix.
    pub prefix: String,
    pub suffix: String,
    pub stamp: bool,
}

impl Default for Chosen {
    fn default() -> Chosen {
        Chosen { release: String::new(), name: String::new(), prefix: String::new(), suffix: String::new(), stamp: true }
    }
}

/// Text with `-` in place of each character that a file's name cannot have on every system: a slash,
/// those that Windows forbids, and control characters.
fn allowed(text: &str) -> String {
    text.chars().map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '-' } else { c }).collect()
}

/// A name in the archive that every system can unpack: `allowed`, with `-` for a dot or space at its
/// end, and after the part of it that Windows keeps for a device, as `CON`.
fn portable(name: &str) -> String {
    let mut name = allowed(name);
    if name.is_empty() || name.ends_with(['.', ' ']) {
        name.pop();
        name.push('-');
    }
    if crusti_sdk::file::reserved(&name) {
        name.insert(name.find('.').unwrap_or(name.len()), '-');
    }
    name
}

/// Whether a part of the archive's name is safe in a file name: letters, digits, `.`, `_` and
/// `-`, not starting with `.` or `-`.
pub fn safe(part: &str) -> bool {
    !part.is_empty() && !part.starts_with(['.', '-']) && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// The directory for a line's patches: the version at the end of a release branch (`1.2` for
/// `release/v1.2`), or the line itself with `/` as `-`.
pub fn version(line: &str) -> String {
    let tail = line.rsplit('/').next().unwrap_or(line);
    match tail.strip_prefix('v') {
        Some(version) if !version.is_empty() && version.chars().all(|c| c.is_ascii_digit() || c == '.') => version.into(),
        _ => line.replace('/', "-"),
    }
}

/// The directory of each of a patch set's lines, in order. Lines whose versions are the same, as
/// those of `release/v1.2` and `lts/v1.2`, or would be on a disk that does not tell case apart,
/// have their whole name instead. If that is still the name of another, or of the README, it has a
/// number at its end, and the set is not complete (`vet`).
pub fn dirs(lines: &[&str]) -> Vec<String> {
    let mut dirs: Vec<String> = Vec::new();
    for dir in wanted(lines) {
        let taken = |dir: &str| dir.eq_ignore_ascii_case(INDEX) || dirs.iter().any(|other| other.eq_ignore_ascii_case(dir));
        let free = std::iter::once(dir.clone()).chain((2..).map(|number| format!("{dir}-{number}"))).find(|dir| !taken(dir));
        dirs.push(free.unwrap_or(dir));
    }
    dirs
}

/// The directory that each line would have, by itself.
fn wanted(lines: &[&str]) -> Vec<String> {
    let versions: Vec<String> = lines.iter().map(|line| version(line)).collect();
    let shared = |dir: &str| dir.eq_ignore_ascii_case(INDEX) || versions.iter().filter(|other| other.eq_ignore_ascii_case(dir)).count() > 1;
    lines.iter().zip(&versions).map(|(line, version)| portable(if shared(version) { line } else { version })).collect()
}

/// What the name of a file has at its end if it was made before it was complete.
pub const NOT_READY: &str = "-not-ready";

/// What the plugin is given (`slot::Page::asked`) once the reader asks for a file that is not complete.
pub const ANYWAY: &str = "anyway";

/// What a dialog whose file is not complete shows until the reader asks for it anyway. What is not
/// complete is on the release's page.
pub fn ask(text: &str) -> View {
    let link = Link { asks: Some(ANYWAY.into()), text: text.into(), look: LinkLook::Action, ..Link::default() };
    vec![Node::problem("Some aspects of this build are not complete"), Node::Section { name: "anyway".into(), of: vec![Node::Link(link)] }]
}

/// The name of the READMEs: the one beside the lines' directories, and the one in each.
const INDEX: &str = "README.md";

/// The archive's directory and file name, with `stamp` as the timestamp, and at the end whether it
/// is not complete (`NOT_READY`). Fails if a part is not `safe`.
pub fn names(settings: &Settings, release: &Release, chosen: &Chosen, stamp: &str, complete: bool) -> Result<(String, String), String> {
    let pick = |chosen: &str, default: &str| allowed(if chosen.is_empty() { default } else { chosen });
    let (prefix, name) = (pick(&chosen.prefix, &settings.prefix), pick(&chosen.name, &release.slug));
    let suffix = allowed(&chosen.suffix);
    let mut parts = vec![("prefix", prefix.as_str()), ("name", name.as_str())];
    if !suffix.is_empty() {
        parts.push(("suffix", suffix.as_str()));
    }
    if let Some((what, _)) = parts.iter().find(|(_, part)| !safe(part)) {
        return Err(format!("The {what} can only have letters, digits, `.`, `_` and `-`, and cannot start with `.` or `-`."));
    }
    let dir = match (suffix.as_str(), chosen.stamp) {
        ("", true) => format!("{prefix}-{name}.{stamp}"),
        ("", false) => format!("{prefix}-{name}"),
        (suffix, _) => format!("{prefix}-{name}.{suffix}"),
    };
    let dir = portable(&if complete { dir } else { dir + NOT_READY });
    let archive = format!("{dir}.zip");
    // A longer name would be cut short as it is saved, and the README would name another file.
    if archive.len() > crusti_sdk::file::NAME_MOST {
        return Err(format!("The archive's name can have at most {} characters.", crusti_sdk::file::NAME_MOST));
    }
    Ok((dir, archive))
}

/// A patch of one of the release's lines, and why the patch set is not complete with it, if so.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed<'a> {
    pub line: &'a str,
    pub name: &'a str,
    pub stops: Option<String>,
}

/// What a release's patch set has, and everything that is not as it should be in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vetted<'a> {
    /// The lines that have patches. There is nothing to build a set from without one.
    pub lines: Vec<&'a Line>,
    pub patches: Vec<Listed<'a>>,
    pub stops: Vec<String>,
}

/// Checks that the release's patch set is ready to be given out: the patches file has every line of
/// the release, with patches that were shown to apply, and every patch on every line is a fix this
/// release wants there. The branches say what each patch fixes, so without them, or if they
/// have other commits than the patches, it is not. Nor is it if any of the three files cannot be
/// relied on (`Inputs::relied`).
pub fn vet<'a>(releases: &Releases, release: &'a Release, evidence: &'a Evidence) -> Vetted<'a> {
    let set = release.set.clone().or_else(|| releases.sets.first().map(|set| set.name.clone())).unwrap_or_default();
    let mut vetted = Vetted::default();
    // The branches have the patches of the releases still to come, which are not for anyone who
    // has one that is out.
    if release.released.is_some() {
        vetted.stops.push(format!("{} is released. The branches have the patches of the releases after it.", release.name));
        return vetted;
    }
    if release.advisories.is_empty() {
        vetted.stops.push("The release has no advisories, so no patch is for it.".into());
        return vetted;
    }
    vetted.stops.extend([&evidence.releases, &evidence.patches.mark, &evidence.branches.mark].into_iter().filter(|mark| mark.is > Good::Done).map(|mark| mark.sentence()));
    // What each patch fixes, by the release as it is now.
    let branches = evidence.branches.file.as_deref();
    let Some(patches) = evidence.patches.file.as_deref() else { return vetted };
    for name in release.lines() {
        let Some(line) = patches.lines.iter().find(|line| line.set == set && line.line == name) else {
            vetted.stops.push(format!("{} {name} is not in the patch set.", verdict::without(inputs::File::Patches, name).sentence()));
            continue;
        };
        if line.patches.is_empty() {
            let why = line.problem.as_deref().unwrap_or("there are no patches").trim_end_matches('.');
            vetted.stops.push(format!("{name}: {why}. It is not in the patch set."));
            continue;
        }
        vetted.lines.push(line);
        vetted.stops.extend(line.unusable().map(|why| format!("{name}: {why}.")));
        let mut whose: Vec<Option<String>> = vec![None; line.patches.len()];
        if let Some(branches) = branches {
            match branches.branches.iter().find(|branch| branch.set == set && branch.line == name) {
                None => vetted.stops.push(verdict::without(inputs::File::Branches, name).sentence()),
                Some(branch) if branch.missing.is_some() => vetted.stops.push(format!("{name}: {} is not on the forge.", branch.missing.as_deref().unwrap_or_default())),
                Some(branch) if !same_commits(line, branch) => vetted.stops.push(verdict::unlike(&branch.name).sentence()),
                Some(branch) => {
                    let checked = crate::branches::check(releases, branch);
                    if !checked.patches.iter().any(|(commit, _)| commit.fixes.iter().any(|fixes| fixes.release == release.slug)) {
                        vetted.stops.push(format!("{name}: none of the release's fixes are on it."));
                    }
                    let looks = checked.looks(None);
                    let look = |at: usize| looks.contains(&at).then(|| "Only its title says that it is part of a fix, so someone has to look at it".to_string());
                    whose = checked.patches.iter().zip(&line.patches).enumerate().map(|(at, ((commit, _), patch))| [stops(releases, release, &checked, at), faults(releases, release, commit, patch, evidence)].into_iter().flatten().reduce(|one, other| format!("{one}. {other}")).or_else(|| look(at))).collect();
                }
            }
        }
        vetted.patches.extend(line.patches.iter().zip(whose).map(|(patch, stops)| Listed { line: &line.line, name: &patch.name, stops }));
    }
    // Each line's patches are applied as all that is in its directory.
    let lines: Vec<&str> = vetted.lines.iter().map(|line| line.line.as_str()).collect();
    let (dirs, has) = (wanted(&lines), dirs(&lines));
    for (at, (dir, has)) in dirs.iter().zip(&has).enumerate() {
        if dir.eq_ignore_ascii_case(INDEX) {
            vetted.stops.push(format!("{}: its directory would have the name of the README, so it is {has}.", lines[at]));
        } else if let Some(before) = dirs[..at].iter().position(|other| other.eq_ignore_ascii_case(dir)) {
            vetted.stops.push(format!("{} and {} would have the same directory, {dir}, so that of the second is {has}.", lines[before], lines[at]));
        }
    }
    vetted
}

/// Whether a line's patches are the branch's commits, all of them and in order.
pub fn same_commits(line: &Line, branch: &Branch) -> bool {
    branch.ahead == branch.commits.len() as u64
        && branch.commits.len() == line.patches.len()
        && line.patches.iter().zip(&branch.commits).all(|(patch, commit)| patch.sha().is_some_and(|sha| same_sha(&sha, &commit.sha)))
        && branch.commits.last().is_none_or(|commit| line.tip.as_deref().is_some_and(|tip| same_sha(tip, &commit.sha)))
        && branch.tip.as_deref().is_none_or(|tip| line.tip.as_deref().is_some_and(|of| same_sha(tip, of)))
}

/// What is wrong with what a patch says, if anything, naming its commit: that it names an advisory
/// or CVE that is not of the release, wherever that is, as whoever has the patch set would read
/// it; that it names no advisory, in its message or the changelog; and that it has no description.
/// The commits that are a fix together name its advisory between them.
fn faults(releases: &Releases, release: &Release, commit: &Commit, patch: &Patch, evidence: &Evidence) -> Option<String> {
    // The two files can say different things of one commit.
    let mut ids = patch.reveals();
    ids.extend(commit.ids.iter().flatten().filter(|id| !ids.contains(id)).cloned().collect::<Vec<_>>());
    let others = verdict::others(&ids, &[release], evidence);
    // Without all the advisories not every CVE of the release is known.
    let how = if evidence.every.is > Good::Done && others.iter().all(|id| id.starts_with("CVE-")) { "not known to be" } else { "not" };
    let mut faults = Vec::new();
    if !others.is_empty() {
        faults.push(format!("names {}, which {} {how} of this release", others.join(" and "), if others.len() == 1 { "is" } else { "are" }));
    }
    let named = patch.named(&releases.changelog);
    if !commit.names.is_some_and(|names| names.message || names.changelog == Some(true)) {
        if named.message.is_empty() && named.file.is_empty() && others.is_empty() {
            faults.push("names no advisory".into());
        } else if !commit.fixes.is_empty() {
            let cve = |ghsa: &str| evidence.advisory(ghsa).ok().and_then(|advisory| advisory.cve.clone());
            let names = |ghsa: &str| named.message.iter().chain(&named.file).any(|id| id == ghsa || Some(id) == cve(ghsa).as_ref());
            faults.push(format!("does not name {}", commit.fixes.iter().map(|fixes| fixes.ghsa.as_str()).filter(|ghsa| !names(ghsa)).collect::<Vec<_>>().join(" or ")));
        }
    }
    if !patch.described(&commit.subject) {
        faults.push("has no description".into());
    }
    (!faults.is_empty()).then(|| format!("Commit {} (“{}”) {}", commit.sha.get(..7).unwrap_or(&commit.sha), commit.subject, faults.join(" and ")))
}

/// Why a release's patch set is not complete, each reason once: what `vet` finds, what the release
/// lacks, with a line for each advisory and branch, and a line for each patch. What is wrong with
/// the patches of an advisory or a branch is said only of them.
fn reasons(releases: &Releases, release: &Release, evidence: &Evidence, vetted: &Vetted) -> Vec<String> {
    let stops = &vetted.stops;
    let verdict = verdict::of(releases, release, evidence);
    // A line with none of the fixes stops the set, so that each is missing there is said too.
    let none = |line: &str| !line.is_empty() && stops.iter().any(|stop| stop.strip_prefix(line).is_some_and(|rest| rest.starts_with("none of")));
    let stopped = |mark: &Mark| mark.why.strip_suffix("not on the branch").is_some_and(none) || stops.iter().any(|stop| mark.why.contains(stop.trim_end_matches('.')));
    let by_file = |mark: &Mark| verdict.files.iter().any(|file| mark.why.contains(&file.why));
    let mut found: Vec<Mark> = verdict.files.clone();
    found.extend(verdict.late.then(|| Mark::new(Good::NotDone, format!("It is late: it was expected on {}", release.target.as_deref().unwrap_or_default()))));
    found.extend(verdict.written.iter().cloned());
    let mut all: Vec<String> = stops.iter().cloned().chain(found.iter().filter(|mark| !stopped(mark)).map(Mark::sentence)).collect();
    // What each advisory and each branch lacks, the worst first: only what is red if any of it is.
    // What is not known only as a file is not is said above.
    let mut add = |what: &str, whole: &Mark, lacks: Vec<&Mark>| {
        if whole.is.done() || by_file(whole) {
            return;
        }
        let mut lacks: Vec<&Mark> = lacks.into_iter().filter(|mark| mark.is > Good::Done && !by_file(mark) && !stopped(mark) && !found.iter().any(|written| mark.why == written.why)).collect();
        lacks.sort_by_key(|mark| std::cmp::Reverse(mark.is));
        // The advisory as a whole lacks what its checks do.
        let (each, worst) = (lacks.clone(), lacks.first().and_then(|mark| mark.is.going()));
        lacks.retain(|mark| mark.is.going() == worst && !each.iter().any(|other| mark.why == format!("the advisory: {}", other.why)));
        let mut why: Vec<&str> = Vec::new();
        for mark in &lacks {
            let text = mark.why.strip_prefix("the advisory: ").unwrap_or(&mark.why);
            if !why.contains(&text) {
                why.push(text);
            }
        }
        if !why.is_empty() {
            all.push(format!("{what}: {}.", why.join(". ")));
        }
    };
    for (entry, row) in release.advisories.iter().zip(&verdict.rows) {
        add(&entry.ghsa, &row.ready, row.lacks.iter().collect());
    }
    for stack in &verdict.stacks {
        add(stack.branch.map_or(&stack.line, |branch| &branch.name), &stack.mark, stack.health.iter().flat_map(|health| health.said()).collect());
    }
    all.extend(vetted.patches.iter().filter_map(|patch| Some(format!("{}, {}: {}.", patch.line, patch.name, patch.stops.as_ref()?))));
    all
}

/// Those reasons as the top of the archive's README.
fn top(reasons: &[String]) -> String {
    let list: String = reasons.iter().map(|why| format!("- {}\n", why.replace(char::is_control, " "))).collect();
    format!("# Not ready\n\nThis patch set was made before it was complete:\n\n{list}\n")
}

/// Whether the release is as it should be, and so is everything in its patch set.
fn complete(releases: &Releases, release: &Release, evidence: &Evidence, vetted: &Vetted) -> bool {
    verdict::finished(releases, release, evidence, vetted.stops.is_empty() && vetted.patches.iter().all(|patch| patch.stops.is_none()))
}

/// Why there is nothing to build the patch set from, if so.
fn nothing(release: &Release, evidence: &Evidence, vetted: &Vetted) -> Option<String> {
    if !vetted.lines.is_empty() {
        return None;
    }
    Some(match (&release.released, &evidence.patches.file) {
        (Some(_), _) => "This release is out, and the branches have the patches of those after it.".into(),
        _ if release.advisories.is_empty() => "This release has no advisories.".into(),
        (_, None) => evidence.patches.mark.sentence(),
        _ => format!("{} has no patches of this release's branches.", inputs::File::Patches.path()),
    })
}

/// Why a patch should not be in the release's patch set, if so.
fn stops(releases: &Releases, release: &Release, checked: &crate::branches::Checked, at: usize) -> Option<String> {
    let (commit, is) = checked.patches[at];
    if commit.fixes.is_empty() {
        return Some(if commit.perhaps.is_empty() { "It is for no release" } else { "It may be a part of a fix, and the rest of that is not here, or it names more than one advisory" }.into());
    }
    if let Some(fixes) = commit.fixes.iter().find(|fixes| fixes.release != release.slug) {
        let other = releases.find(&fixes.release).map_or(fixes.release.as_str(), |other| other.name.as_str());
        return Some(format!("It is for another release, {other}"));
    }
    let fixes = commit.fixes.iter().map(|fixes| fixes.ghsa.as_str()).collect::<Vec<_>>().join(" and ");
    match is {
        // The release is not ready with it, so it is not only the fix it undoes that stops the set.
        Is::Fine => verdict::undoes(checked, at).map(|(_, mark)| mark.why),
        Is::OutOfOrder => Some(format!("The fix of {fixes} is out of order")),
        Is::Fold => checked.fold(at).map(|(_, why)| why),
        Is::Reverted => Some(format!("The fix of {fixes} is reverted by one after it")),
        Is::Unsure => Some(format!("Whether the fix of {fixes} is still there is not known. {}", checked.why[at])),
        Is::NotWanted => Some(format!("{fixes} is not to be fixed on this line")),
        Is::Unknown => Some("It is for no release still to come".into()),
    }
}

fn filled(template: &str, values: &[(&str, &str)]) -> String {
    values.iter().fold(template.to_string(), |text, (key, value)| text.replace(&format!("{{{key}}}"), value))
}

/// The files of the archive, each with its path and text. `not_ready` goes at the top of its README.
pub fn files(settings: &Settings, release: &Release, lines: &[&Line], (dir, archive): (&str, &str), not_ready: &str) -> Vec<(String, String)> {
    let (dir, archive) = (dir.to_string(), archive.to_string());
    let top = if settings.flat { String::new() } else { format!("{dir}/") };
    let mut files = vec![(format!("{top}{INDEX}"), not_ready.to_string() + &filled(&settings.index, &[("release", &release.name), ("archive", &archive)]))];
    let dirs = dirs(&lines.iter().map(|line| line.line.as_str()).collect::<Vec<_>>());
    for (line, version) in lines.iter().zip(dirs) {
        let commit = line.base.clone().unwrap_or_else(|| "[commit missing]".into());
        let branch = if line.line == crate::releases::MAIN { line.line.clone() } else { settings.branch.replace("{line}", &line.line) };
        let unpacked = if settings.flat { "." } else { dir.as_str() };
        let readme = filled(&settings.readme.replace("{apply}", settings.applying()), &[("version", &version), ("line", &line.line), ("branch", &branch), ("commit", &commit), ("archive", &archive), ("dir", unpacked)]);
        files.push((format!("{top}{version}/{INDEX}"), readme));
        files.extend(line.patches.iter().map(|patch| (format!("{top}{version}/{}", portable(&patch.name)), patch.text.clone())));
    }
    files
}

/// A zip archive of the files, with an entry for each directory. The files are stored as they are:
/// patches are small, and this needs no compression library. Every entry has the time that is
/// given, so the same files give the same bytes.
pub fn zip(files: &[(String, String)], time: &str) -> Vec<u8> {
    let (mut zip, mut central, mut count) = (Vec::new(), Vec::new(), 0u16);
    let mut add = |path: &str, data: &[u8], mode: u32| {
        // What both headers of the entry say. The flag is that its name is UTF-8.
        let mut said = Vec::new();
        for value in [20, if path.is_ascii() { 0 } else { 0x0800 }, 0].into_iter().chain(dos(time)) {
            said.extend(u16::to_le_bytes(value));
        }
        for value in [crc32(data), data.len() as u32, data.len() as u32] {
            said.extend(value.to_le_bytes());
        }
        said.extend((path.len() as u16).to_le_bytes());
        said.extend([0, 0]);
        let at = zip.len() as u32;
        zip.extend(*b"PK\x03\x04");
        zip.extend(&said);
        zip.extend(path.as_bytes());
        zip.extend(data);
        // Made on Unix, so that its mode is read. The lowest byte is what DOS knows: a directory.
        central.extend(*b"PK\x01\x02\x14\x03");
        central.extend(&said);
        central.extend([0; 6]);
        central.extend((mode << 16 | u32::from(path.ends_with('/')) << 4).to_le_bytes());
        central.extend(at.to_le_bytes());
        central.extend(path.as_bytes());
        count += 1;
    };
    let mut made = std::collections::BTreeSet::new();
    for (path, text) in files {
        for (at, _) in path.match_indices('/') {
            if made.insert(&path[..=at]) {
                add(&path[..=at], &[], 0o040_755);
            }
        }
        add(path, text.as_bytes(), 0o100_644);
    }
    let at = zip.len() as u32;
    zip.extend(&central);
    zip.extend(*b"PK\x05\x06\0\0\0\0");
    zip.extend([count.to_le_bytes(), count.to_le_bytes()].concat());
    zip.extend((central.len() as u32).to_le_bytes());
    zip.extend(at.to_le_bytes());
    zip.extend([0, 0]);
    zip
}

/// An RFC 3339 time as a zip has it, the time and then the date. One that it cannot have is its
/// first day, in 1980.
fn dos(time: &str) -> [u16; 2] {
    let number = |range: std::ops::Range<usize>, within: std::ops::RangeInclusive<u16>| time.get(range)?.parse().ok().filter(|number| within.contains(number));
    let of = || {
        let date = (number(0..4, 1980..=2107)? - 1980) << 9 | number(5..7, 1..=12)? << 5 | number(8..10, 1..=31)?;
        Some([number(11..13, 0..=23)? << 11 | number(14..16, 0..=59)? << 5 | (number(17..19, 0..=59)? / 2), date])
    };
    of().unwrap_or([0, 1 << 5 | 1])
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// Seconds since 1970 for an RFC 3339 time such as `2099-01-02T03:04:05Z`. Zero if it cannot
/// be read.
fn seconds(time: &str) -> u64 {
    let number = |range: std::ops::Range<usize>| time.get(range).and_then(|text| text.parse::<i64>().ok());
    let (Some(year), Some(month), Some(day)) = (number(0..4), number(5..7), number(8..10)) else { return 0 };
    let (hour, minute, second) = (number(11..13).unwrap_or(0), number(14..16).unwrap_or(0), number(17..19).unwrap_or(0));
    // Days from 1970-01-01 to the date, by the civil-from-days algorithm in reverse.
    let (y, m) = if month <= 2 { (year - 1, month + 9) } else { (year, month - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).unwrap_or(0)
}

/// Builds the archive for a press of the dialog's download button. If the patch set is not
/// complete, its name says so, and its README says why. None while the files load.
pub fn build(message: &Message) -> Option<Saved> {
    let chosen = Chosen::deserialize(&message.args).ok()?;
    let inputs = Inputs::at(&message.now);
    let evidence = Evidence::of(&inputs);
    if inputs.loading(inputs::File::Releases) || evidence.loading {
        return None;
    }
    let Ok(releases) = &inputs.releases else { return Some(Saved::Error(inputs.relied(inputs::File::Releases).sentence())) };
    let Some(release) = releases.find(&chosen.release) else { return Some(Saved::Error(format!("No release has the slug {}.", chosen.release))) };
    Some(match archive(releases, release, &evidence, &chosen, &message.now) {
        Ok(made) => File::bytes(made.name, "application/zip", &made.bytes).into(),
        Err(why) => Saved::Error(why),
    })
}

/// Whether the release's patch set is complete, as its archive says, or why there is nothing to
/// make it from.
pub fn whole(releases: &Releases, release: &Release, evidence: &Evidence) -> Result<bool, String> {
    let vetted = vet(releases, release, evidence);
    match nothing(release, evidence, &vetted) {
        Some(why) => Err(why),
        None => Ok(complete(releases, release, evidence, &vetted)),
    }
}

/// Whether the release's patch set can be made, as its download is by default, and is complete.
pub fn ready(releases: &Releases, release: &Release, evidence: &Evidence) -> bool {
    let vetted = vet(releases, release, evidence);
    let settings = releases.patch_set.clone().unwrap_or_default();
    // A timestamp has ten digits until 2286.
    let named = names(&settings, release, &Chosen { release: release.slug.clone(), ..Chosen::default() }, "0000000000", true).is_ok();
    nothing(release, evidence, &vetted).is_none() && named && complete(releases, release, evidence, &vetted)
}

/// A patch set's archive, as it is made.
pub struct Archive {
    pub name: String,
    pub bytes: Vec<u8>,
    /// Whether it is complete. If not, its name and README say so.
    pub complete: bool,
}

/// Makes the archive of a release's patch set, as the reader chose it, at `now`. Fails with why
/// there is nothing to make it from, or why its name cannot be.
pub fn archive(releases: &Releases, release: &Release, evidence: &Evidence, chosen: &Chosen, now: &str) -> Result<Archive, String> {
    let settings = releases.patch_set.clone().unwrap_or_default();
    let vetted = vet(releases, release, evidence);
    if let Some(why) = nothing(release, evidence, &vetted) {
        return Err(why);
    }
    let complete = complete(releases, release, evidence, &vetted);
    let not_ready = if complete { String::new() } else { top(&reasons(releases, release, evidence, &vetted)) };
    let (dir, name) = names(&settings, release, chosen, &seconds(now).to_string(), complete)?;
    // As it was when the patches were collected, and not now, so that the same ones are the same file.
    let time = evidence.patches.file.as_ref().map_or("", |patches| patches.generated.as_str());
    let bytes = zip(&files(&settings, release, &vetted.lines, (&dir, &name), &not_ready), time);
    Ok(Archive { name, bytes, complete })
}

/// The fields that name the archive: its name, prefix, suffix and timestamp. Each keeps its value in
/// the page's address, so the patch set's dialog and the email's share them.
pub fn fields(settings: &Settings, release: &Release, chosen: &Chosen) -> Node {
    let text = |label: &str, value: &str, placeholder: &str, param: &str| Control::Text { label: label.into(), value: value.into(), placeholder: placeholder.into(), act: None, param: Some(param.into()), icon: None };
    let controls = vec![
        text("Name", &chosen.name, &release.slug, "name"),
        text("Prefix", &chosen.prefix, &settings.prefix, "prefix"),
        text("Suffix", &chosen.suffix, "for example pre1, or post2", "suffix"),
        Control::Check { label: "Timestamp the archive (ignored if there is a suffix)".into(), checked: chosen.stamp, act: None, param: Some("stamp".into()), default: true },
    ];
    Node::Filters { controls, query: String::new() }
}

/// The dialog's body: the archive's name, prefix, suffix and timestamp, the download, and each patch
/// that goes in it. A patch set that is not complete is shown once the reader asks for it
/// (`anyway`). If there is nothing to build it from, only why is said. Each field keeps its value in
/// the page's address.
pub fn dialog(releases: &Releases, release: &Release, evidence: &Evidence, chosen: &Chosen, anyway: bool) -> View {
    let vetted = vet(releases, release, evidence);
    if let Some(why) = nothing(release, evidence, &vetted) {
        return vec![Node::note(why)];
    }
    let complete = complete(releases, release, evidence, &vetted);
    if !complete && !anyway {
        return ask("Generate patch set anyway");
    }
    let settings = releases.patch_set.clone().unwrap_or_default();
    let mut body = vec![fields(&settings, release, chosen)];
    let cr = vetted.lines.iter().flat_map(|line| &line.patches).any(|patch| patch.text.contains('\r'));
    if !settings.checked(cr) {
        body.push(Node::note(format!("The README has a command of its own, which was not checked. The patches were checked with `{APPLY}`.")));
    }
    match names(&settings, release, chosen, "TIMESTAMP", complete) {
        Err(problem) => body.push(Node::problem(problem)),
        Ok((_, archive)) => {
            body.push(Node::Line(vec![Node::Muted("Archive: ".into()), Node::Text(archive.clone()), Node::Muted(format!(", from patches collected {}", evidence.patches.file.as_ref().map_or(String::new(), |patches| inputs::at(&patches.generated))))]));
            let args = serde_json::to_value(chosen).unwrap_or_default();
            body.push(Node::Download { text: "Download patch set".into(), title: Some(archive), act: Action { name: BUILD.into(), args } });
        }
    }
    body.extend(built(releases, &vetted));
    body
}

/// What a patch set is built from: each branch's tip when the patches were collected, and each
/// patch. The site cannot see the branches now, so the reader checks them, each a link to the
/// branch as it is now.
fn built(releases: &Releases, vetted: &Vetted) -> View {
    let mut body = vec![Node::note("Built from each branch's tip as it was when the patches were collected. Check that each branch is still at it before sending.".to_string())];
    let tips = vetted.lines.iter().map(|line| vec![Cell::Of(vec![Node::Link(releases.tree(&line.branch))]), Cell::Of(vec![line.tip.as_deref().map_or(Node::Muted("not known".into()), |tip| Node::Link(releases.commit(tip)))])]).collect();
    body.push(Node::Table(Table { look: TableLook::Plain, name: "patch-set-tips".into(), head: ["Branch", "Tip"].into_iter().map(Head::text).collect(), rows: tips, ..Table::default() }));
    let rows = vetted.patches.iter().map(|patch| [patch.line, patch.name].map(|text| Cell::Of(vec![Node::Text(text.into())])).into()).collect();
    body.push(Node::Table(Table { look: TableLook::Plain, name: "patch-set".into(), head: ["Branch", "Patch"].into_iter().map(Head::text).collect(), rows, ..Table::default() }));
    body
}

/// What the email's dialog says of the patch set that goes with it: whether its README's command
/// was checked, and what it is built from. Nothing if there is nothing to build it from.
pub fn attached(releases: &Releases, release: &Release, evidence: &Evidence) -> View {
    let vetted = vet(releases, release, evidence);
    if nothing(release, evidence, &vetted).is_some() {
        return Vec::new();
    }
    let settings = releases.patch_set.clone().unwrap_or_default();
    let cr = vetted.lines.iter().flat_map(|line| &line.patches).any(|patch| patch.text.contains('\r'));
    let mut body = Vec::new();
    if !settings.checked(cr) {
        body.push(Node::note(format!("The README has a command of its own, which was not checked. The patches were checked with `{APPLY}`.")));
    }
    body.extend(built(releases, &vetted));
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::branches::{BRANCHES, Branches};
    use crusti_sdk::data::{Given, give};

    #[test]
    fn a_line_has_a_directory_of_its_version() {
        let versions = ["main", "release/v1.2", "release/v", "release/vnext", "1.2"].map(version);
        assert_eq!(versions, ["main", "1.2", "release-v", "release-vnext", "1.2"]);
        assert_eq!(applying("a", "1.2"), "git am --keep-cr a/1.2/*.patch");
    }

    #[test]
    fn the_patches_are_those_of_the_branch_if_every_commit_is_the_same() {
        let sha = |digit: &str| digit.repeat(40);
        let patch = |digit: &str| Patch { name: String::new(), text: format!("From {} Mon Sep 17 00:00:00 2001\n", sha(digit)) };
        let line = Line { tip: Some(sha("b")), patches: vec![patch("a"), patch("b")], ..Line::default() };
        let commit = |digit: &str| crate::branches::Commit { sha: sha(digit), ..Default::default() };
        let branch = Branch { ahead: 2, tip: Some(sha("b")), commits: vec![commit("a"), commit("b")], ..Branch::default() };
        assert!(same_commits(&line, &branch) && same_commits(&line, &Branch { tip: None, ..branch.clone() }));
        for (line, branch) in [
            (Line { tip: Some(sha("c")), ..line.clone() }, Branch { tip: None, ..branch.clone() }),
            (Line { tip: None, ..line.clone() }, branch.clone()),
            (Line { patches: vec![patch("b"), patch("a")], ..line.clone() }, branch.clone()),
            (Line { patches: vec![patch("b")], ..line.clone() }, branch.clone()),
            (line.clone(), Branch { ahead: 3, ..branch.clone() }),
            (line.clone(), Branch { tip: Some(sha("c")), ..branch.clone() }),
        ] {
            assert!(!same_commits(&line, &branch), "{line:?} {branch:?}");
        }
    }

    #[test]
    fn a_line_can_be_given_out_only_if_all_of_it_is_shown_to_apply_on_what_is_public() {
        let line = Line { base: Some("a".into()), public: Some("public/main".into()), applies: true, patches: vec![Patch::default()], ..Line::default() };
        assert_eq!(line.unusable(), None);
        let some = || Some("they are not shown to apply on a public commit".to_string());
        for (line, why) in [
            (Line { base: None, ..line.clone() }, some()),
            (Line { public: None, ..line.clone() }, some()),
            (Line { applies: false, ..line.clone() }, some()),
            (Line { patches: Vec::new(), ..line.clone() }, some()),
            (Line { empty: vec!["0001.patch".into()], ..line.clone() }, some()),
            (Line { problem: Some("The branch has a merge.".into()), ..line.clone() }, Some("The branch has a merge".into())),
        ] {
            assert_eq!(line.unusable(), why, "{line:?}");
        }
        // One that does not say is not read.
        let file = serde_json::json!(line);
        for key in ["set", "line", "branch", "upstream", "patches", "applies", "empty"] {
            let mut without = file.clone();
            without.as_object_mut().unwrap().remove(key);
            assert!(serde_json::from_value::<Line>(without).is_err(), "{key}");
        }
    }

    /// A patch with these headers and body, and this diff.
    fn made(headers: &str, body: &str, diff: &str) -> Patch {
        Patch { name: String::new(), text: format!("From {} Mon Sep 17 00:00:00 2001\nFrom: Someone <someone@example.org>\n{headers}\n\n{body}\n---\n a.txt | 1 +\n\n{diff}", "a".repeat(40)) }
    }

    #[test]
    fn a_title_that_was_encoded_is_read_as_it_was_written() {
        // As `git format-patch` writes one that is not all ASCII.
        let title = "Subject: [PATCH] =?UTF-8?q?Fix=20the=20br=C3=B6ken=20GHSA-aaaa-aaaa-?=\n =?UTF-8?q?aaaa=20and=20CVE-2099-1234=5Fb=3F=20=E2=82?=\n =?UTF-8?q?=AC?=\nMIME-Version: 1.0\nContent-Type: text/plain; charset=UTF-8\nContent-Transfer-Encoding: 8bit";
        let patch = made(title, "Why.", "");
        assert_eq!(patch.parts().0, "[PATCH] Fix the bröken GHSA-aaaa-aaaa-aaaa and CVE-2099-1234_b? €");
        assert_eq!(patch.ids(), ["GHSA-aaaa-aaaa-aaaa", "CVE-2099-1234"]);
        assert_eq!(patch.reveals(), ["GHSA-aaaa-aaaa-aaaa", "CVE-2099-1234"]);
        assert!(patch.described("Fix the bröken GHSA-aaaa-aaaa-aaaa and CVE-2099-1234_b? €"));
        // One that is long goes on over several lines, and what is not encoded stays.
        assert_eq!(made("Subject: [PATCH] Fix GHSA-aaaa-aaaa-aaaa and\n more =?x", "", "").parts().0, "[PATCH] Fix GHSA-aaaa-aaaa-aaaa and more =?x");
        assert_eq!(decoded("a =?utf-8?Q?b?= c =?UTF-8?q?d_e?= f"), "a b c d e f");
        for other in ["=?UTF-8?q?b", "=?latin-1?q?b?=", "=?UTF-8?q?=zz?=", "=?UTF-8?q?=e?="] {
            assert_eq!(decoded(other), other);
        }
    }

    #[test]
    fn every_id_that_a_patch_brings_is_found() {
        let subject = "Subject: [PATCH] Fix";
        let one = ["GHSA-xxxx-xxxx-xxxx".to_string()];
        let diff = |line: &str| format!("diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@\n{line}\n");
        for patch in [
            made("Subject: [PATCH] Fix GHSA-xxxx-xxxx-xxxx", "", ""),
            made("X-Note: ghsa-XXXX-xxxx-xxxx\nSubject: [PATCH] Fix", "", ""),
            made(subject, "See https://forge.example/advisories/GHSA-xxxx-xxxx-xxxx.", ""),
            made(subject, "Not a word of its own: aGHSA-xxxx-xxxx-xxxx2", ""),
            made(subject, "With other dashes: GHSA\u{2011}xxxx\u{2013}xxxx-\u{200b}xxxx", ""),
            made(subject, "Why.\n---\nA note under it: GHSA-xxxx-xxxx-xxxx", ""),
            made(subject, "", &diff("+It is GHSA-xxxx-xxxx-xxxx")),
            made(subject, "", &diff("+a").replace("a.txt", "GHSA-xxxx-xxxx-xxxx.txt")),
            made(subject, "", "diff --git a/a b/b\nrename from a\nrename to GHSA-xxxx-xxxx-xxxx\n"),
            made(subject, "", &diff("+a").replace("a.txt", "ghsa_xxxx_xxxx_xxxx_test.txt")),
            made(subject, "", &diff("+It is GHSA-xxxx-\n+  # xxxx-xxxx")),
            made(subject, "", "diff --git a/a b/a\nGIT binary patch\nliteral 1\nIcmZQz\n\ndiff --git a/b b/b\n+++ b/b\n+GHSA-xxxx-xxxx-xxxx\n"),
        ] {
            assert_eq!(patch.reveals(), one, "{patch:?}");
        }
        assert_eq!(made(subject, "CVE-2099-12345678 and cve-2099-1234, CVE-2099-1234", "").reveals(), ["CVE-2099-12345678", "CVE-2099-1234"]);
        // What was there before, and what is none.
        for patch in [made(subject, "", &diff(" GHSA-xxxx-xxxx-xxxx\n-GHSA-xxxx-xxxx-xxxx\n@@ -9 +9 @@ GHSA-xxxx-xxxx-xxxx")), made(subject, "GHSA-xxxx-xxxx, GHSA-xxxx-xxxx-xx x, CVE-2099-123, CVE-209-1234, CVE-20999-1234", "")] {
            assert_eq!(patch.reveals(), Vec::<String>::new(), "{patch:?}");
        }
    }

    #[test]
    fn a_file_that_is_not_text_is_normal_and_a_part_by_its_title_only_is_folded() {
        let (releases, mut patches, branches) = known();
        patches.lines[0].patches[0].text.push_str("GIT binary patch\nliteral 1\nIcmZQz\n");
        assert_eq!(stopped(&releases, &patches, Some(&branches)), "");
        // One of a fix's two commits does not name its advisory.
        let (_, mut patches, mut branches) = known();
        add(&mut patches, &mut branches, "b", Some(("2099-01", FIRST)));
        patches.lines[1].patches[1].text = text_of(&"b".repeat(40), "Rest", "");
        for (commit, subject) in branches.branches[1].commits.iter_mut().zip(["Fix", "Rest"]) {
            (commit.subject, commit.part) = (subject.into(), true);
        }
        let said = stopped(&releases, &patches, Some(&branches));
        assert!(!said.contains("Only its title") && said.matches("Fold them into one").count() == 1, "{said}");
    }

    #[test]
    fn a_file_that_is_not_text_is_not_read_but_told() {
        let diff = |inside: &str| format!("---\n a.bin | Bin 0 -> 9 bytes\n 1 file changed, 0 insertions(+), 0 deletions(-)\n\ndiff --git a/a.bin b/a.bin\nnew file mode 100644\n{inside}\n");
        let patch = made("Subject: [PATCH] Fix", "Why.\n", &diff("GIT binary patch\nliteral 9\nGHSA-xxxx-xxxx-xxxx\n"));
        assert!(patch.binary() && patch.reveals().is_empty());
        assert!(made("Subject: [PATCH] Fix", "Why.\n", &diff("Binary files /dev/null and b/a.bin differ")).binary());
        assert!(!made("Subject: [PATCH] Fix", "GIT binary patch\n", &diff("+GIT binary patch")).binary());
    }

    #[test]
    fn what_a_message_undoes_is_read_to_its_end() {
        let sha = "c".repeat(40);
        let stat = "---\n a.txt | 1 +\n 1 file changed, 1 insertion(+)\n\ndiff --git a/a.txt b/a.txt\n+++ b/a.txt\n+This reverts the fix.\n";
        let undoes = |body: &str, diff: &str| made("Subject: [PATCH] Fix", body, diff).undoes();
        let this = Undoes::of(&format!("This reverts commit {sha}."));
        assert_eq!(undoes(&format!("Why.\n---\nThis reverts commit {sha}.\n"), stat), this);
        assert_eq!(undoes(&format!("Why.\n\n---\n\nMore.\n---\nThis reverts commit {sha}.\n"), stat), this);
        // A list of files in the message is not the patch's own.
        assert_eq!(undoes(&format!("Why.\n---\n b.txt | 1 +\n 1 file changed, 1 insertion(+)\n\nThis reverts commit {sha}.\n"), stat), this);
        // Nothing of the files is of the message.
        for diff in [stat, &stat.replace("a.txt", "revert the fix"), &stat[stat.find("diff").unwrap() - 1..]] {
            assert_eq!(undoes("Why.\n", diff), Undoes::default(), "{diff}");
        }
    }

    #[test]
    fn a_patch_says_whether_its_commit_has_a_description() {
        let patch = |subject: &str, body: &str, diff: &str| Patch { name: "0001.patch".into(), text: format!("From {} Mon Sep 17 00:00:00 2001\nFrom: Someone <someone@example.org>\nDate: Thu, 1 Jan 2099 00:00:00 +0000\nSubject: [PATCH] {subject}\n\n{body}{diff}", "a".repeat(40)) };
        let diff = "---\n a.txt | 1 +\n 1 file changed, 1 insertion(+)\n\ndiff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -0,0 +1 @@\n+Text that is not of the message.\n";
        // Neither the diff nor the headers are of its message.
        assert!(!patch("Fix it", "", diff).described("Fix it"));
        assert!(!patch("Fix a long title that\n goes on", "", diff).described("Fix a long title that goes on"));
        let encoded = "=?UTF-8?q?Fix=20it?=\nMIME-Version: 1.0\nContent-Type: text/plain; charset=UTF-8\nContent-Transfer-Encoding: 8bit";
        assert!(!patch(encoded, "Signed-off-by: Sömeone <someone@example.org>\n", diff).described("Fix it"));
        assert!(patch(encoded, "It is bröken.\n", diff).described("Fix it"));
        assert!(patch("Fix it", "It is broken.\n\nSigned-off-by: Someone\n", diff).described("Fix it"));
        // The diff is not of it either where there is no list of files above it.
        assert!(!patch("Fix it", "", &diff[diff.find("diff --git").unwrap() - 1..]).described("Fix it"));
        // A commit that changes nothing is its message alone.
        assert!(patch("Hold the place", "For later.\n", "").described("Hold the place"));
        assert!(!patch("Hold the place", "", "").described("Hold the place"));
    }

    const NOW: &str = "2099-01-05T18:00:00Z";

    /// A press of the button, some hours after the files were made.
    fn press(args: serde_json::Value) -> Message {
        Message { args, now: NOW.replace('Z', ".123Z") }
    }

    fn line(name: &str, patches: &[(&str, &str)]) -> Line {
        Line {
            set: "patches".into(),
            line: name.into(),
            base: Some("abc123".into()),
            public: Some("public/main".into()),
            applies: true,
            patches: patches.iter().map(|(name, text)| Patch { name: (*name).into(), text: (*text).into() }).collect(),
            ..Line::default()
        }
    }

    /// The entries of a zip by its directory: each with its path, its mode and its text. What each has
    /// in its own header is checked to be the same, as some read only that, and so is its CRC.
    fn entries(zip: &[u8]) -> Vec<(String, u32, String)> {
        let two = |at: usize| usize::from(u16::from_le_bytes(zip[at..at + 2].try_into().unwrap()));
        let four = |at: usize| u32::from_le_bytes(zip[at..at + 4].try_into().unwrap());
        let end = zip.len() - 22;
        assert_eq!((&zip[end..end + 4], two(end + 8), two(end + 20)), (b"PK\x05\x06".as_slice(), two(end + 10), 0));
        let (mut at, mut next, mut found) = (four(end + 16) as usize, 0, Vec::new());
        assert_eq!(at + four(end + 12) as usize, end);
        for _ in 0..two(end + 10) {
            assert_eq!(&zip[at..at + 6], b"PK\x01\x02\x14\x03");
            let (own, length, size) = (four(at + 42) as usize, two(at + 28), four(at + 24) as usize);
            assert_eq!((own, &zip[own..own + 4], &zip[own + 4..own + 30]), (next, b"PK\x03\x04".as_slice(), &zip[at + 6..at + 32]));
            let (path, data) = (&zip[own + 30..own + 30 + length], &zip[own + 30 + length..own + 30 + length + size]);
            assert_eq!((path, two(at + 8), four(at + 20)), (&zip[at + 46..at + 46 + length], if path.is_ascii() { 0 } else { 0x0800 }, four(at + 24)));
            assert_eq!((crc32(data), two(at + 10)), (four(at + 16), 0));
            found.push((String::from_utf8(path.to_vec()).unwrap(), four(at + 38), String::from_utf8(data.to_vec()).unwrap()));
            (at, next) = (at + 46 + length, own + 30 + length + size);
        }
        assert_eq!((at, next), (end, four(end + 16) as usize));
        found
    }

    /// The paths and texts of the files in a zip.
    fn unzip(zip: &[u8]) -> Vec<(String, String)> {
        entries(zip).into_iter().filter(|(path, ..)| !path.ends_with('/')).map(|(path, _, text)| (path, text)).collect()
    }

    #[test]
    fn the_archive_unpacks_to_the_readmes_and_patches() {
        let release = Release { name: "2099 January".into(), slug: "2099-01".into(), branches: vec!["release/v1.2".into()], ..Release::default() };
        let long = format!("{}.patch", "x".repeat(80));
        let lines = [line("main", &[("0001-a.patch", "From a\n")]), line("release/v1.2", &[("0001-b.patch", "From b\n"), (&long, "From long\n")])];
        let chosen = Chosen { suffix: "pre1".into(), ..Chosen::default() };
        let (dir, archive) = names(&Settings::default(), &release, &chosen, "0", true).unwrap();
        let files = files(&Settings::default(), &release, &lines.iter().collect::<Vec<_>>(), (&dir, &archive), "");
        let unpacked = unzip(&zip(&files, NOW));
        assert_eq!(unpacked, files);
        assert_eq!(zip(&files, NOW), zip(&files, NOW));
        let paths: Vec<&str> = unpacked.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(&paths[..4], ["patches-2099-01.pre1/README.md", "patches-2099-01.pre1/main/README.md", "patches-2099-01.pre1/main/0001-a.patch", "patches-2099-01.pre1/1.2/README.md"]);
        assert!(unpacked[3].1.contains("at commit abc123") && unpacked[3].1.contains("$ git am --keep-cr patches-2099-01.pre1/1.2/*.patch\n"), "{}", unpacked[3].1);
    }

    #[test]
    fn an_archive_can_be_flat_and_its_readme_name_the_branch() {
        let release = Release { name: "2099 January".into(), slug: "2099-01".into(), branches: vec!["2.2".into()], ..Release::default() };
        let lines = [line("main", &[("0001-a.patch", "From a\n")]), line("2.2", &[("0001-b.patch", "From b\n")])];
        let settings = Settings {
            readme: "The `{branch}` branch at {commit}.\n\n$ unzip {archive} -d ./patches\n$ {apply}\n".into(),
            index: "See each folder.\n".into(),
            branch: "release/v{line}".into(),
            apply: "git am ../patches/{version}/*patch".into(),
            flat: true,
            ..Settings::default()
        };
        let (dir, archive) = names(&settings, &release, &Chosen { stamp: false, ..Chosen::default() }, "0", true).unwrap();
        let files = files(&settings, &release, &lines.iter().collect::<Vec<_>>(), (&dir, &archive), "");
        let unpacked = unzip(&zip(&files, NOW));
        let paths: Vec<&str> = unpacked.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(paths, ["README.md", "main/README.md", "main/0001-a.patch", "2.2/README.md", "2.2/0001-b.patch"]);
        assert_eq!(unpacked[0].1, "See each folder.\n");
        assert_eq!(unpacked[1].1, "The `main` branch at abc123.\n\n$ unzip patches-2099-01.zip -d ./patches\n$ git am ../patches/main/*patch\n");
        assert_eq!(unpacked[3].1, "The `release/v2.2` branch at abc123.\n\n$ unzip patches-2099-01.zip -d ./patches\n$ git am ../patches/2.2/*patch\n");
        assert!(settings.checked(false) && !settings.checked(true));
        // Flat, the checked command applies from where it was unpacked.
        let flat = Settings { flat: true, ..Settings::default() };
        let files = super::files(&flat, &release, &lines.iter().collect::<Vec<_>>(), (&dir, &archive), "");
        assert!(files[1].1.contains("$ git am --keep-cr ./main/*.patch\n"), "{}", files[1].1);
    }

    #[test]
    fn a_zip_has_what_every_system_reads() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        // Each byte is kept, also of a line's end.
        let files = [("p/README.md", "a\r\nb\n"), ("p/é/0001.patch", "é\r\n"), ("p/é/0002.patch", "")].map(|(path, text)| (path.to_string(), text.to_string()));
        let made = zip(&files, NOW);
        assert_eq!(unzip(&made), files);
        let modes: Vec<(String, u32)> = entries(&made).into_iter().map(|(path, mode, _)| (path, mode)).collect();
        let (dir, file) = (0o040_755 << 16 | 0x10, 0o100_644 << 16);
        assert_eq!(modes, [("p/", dir), ("p/README.md", file), ("p/é/", dir), ("p/é/0001.patch", file), ("p/é/0002.patch", file)].map(|(path, mode)| (path.to_string(), mode)));
        // Its time, to two seconds, and one that a zip cannot have.
        assert_eq!(dos("2099-01-05T18:07:09Z"), [18 << 11 | 7 << 5 | 4, 119 << 9 | 1 << 5 | 5]);
        for time in ["", "nonsense", "1970-01-01T00:00:00Z", "2108-01-01T00:00:00Z", "2099-13-01T00:00:00Z"] {
            assert_eq!(dos(time), [0, 33], "{time}");
        }
    }

    #[test]
    fn every_name_in_the_archive_can_be_on_windows() {
        for (name, is) in [("a:b*c?d\"e<f>g|h\\i/j\u{7}", "a-b-c-d-e-f-g-h-i-j-"), ("a.", "a-"), ("a ", "a-"), ("..", ".-"), ("", "-"), ("CON", "CON-"), ("nul.patch", "nul-.patch"), ("com1.a.b", "com1-.a.b"), ("console", "console"), ("0001-é.patch", "0001-é.patch")] {
            assert_eq!(portable(name), is, "{name:?}");
        }
        let fine = |path: &str| path.split('/').all(|name| portable(name) == name);
        let release = Release { name: "2099 January".into(), slug: "2099-01".into(), ..Release::default() };
        let lines = ["main", "aux", "release/a|b", "release/vCON.", "lts/a\"b"].map(|name| line(name, &[("0001-a:b.patch", "From a\n"), ("../x", "From b\n")]));
        for (prefix, name, suffix) in [("con.x", "", ""), ("a:b", "c?d", "e*f"), ("", "", "pre."), ("", "x\\y", "")] {
            for complete in [true, false] {
                let chosen = Chosen { prefix: prefix.into(), name: name.into(), suffix: suffix.into(), stamp: false, ..Chosen::default() };
                let (dir, archive) = names(&Settings::default(), &release, &chosen, "0", complete).unwrap();
                let files = files(&Settings::default(), &release, &lines.iter().collect::<Vec<_>>(), (&dir, &archive), "");
                assert!(fine(&archive) && files.iter().all(|(path, _)| fine(path) && path.split('/').count() <= 3), "{archive} {files:?}");
            }
        }
    }

    const FIRST: &str = "GHSA-aaaa-aaaa-aaaa";
    const SECOND: &str = "GHSA-bbbb-bbbb-bbbb";

    /// Two releases on the same lines, `2099-01` with the first advisory and `2099-02` with the
    /// second, and the patches and branches of them: the first's fix alone on each line.
    fn known() -> (Releases, Patches, Branches) {
        use crate::releases::Entry;
        let release = |slug: &str, name: &str, ghsa: &str| Release { name: name.into(), slug: slug.into(), set: Some("patches".into()), branches: vec!["release/v1.2".into()], advisories: vec![Entry { ghsa: ghsa.into(), ..Entry::default() }], ..Release::default() };
        let releases = Releases { schema: crate::releases::SCHEMA, generated: "2099-01-05T10:00:00Z".into(), releases: vec![release("2099-01", "2099 January", FIRST), release("2099-02", "2099 February", SECOND)], ..Releases::default() };
        let mut patches = Patches { schema: SCHEMA, generated: "2099-01-05T10:00:00Z".into(), ..Patches::default() };
        let mut branches = Branches { schema: crate::branches::SCHEMA, generated: "2099-01-05T10:00:00Z".into(), ..Branches::default() };
        for (name, digit) in [("main", "a"), ("release/v1.2", "f")] {
            patches.lines.push(line(name, &[]));
            branches.branches.push(Branch { set: "patches".into(), line: name.into(), name: format!("fixes/{name}"), ..Branch::default() });
            add(&mut patches, &mut branches, digit, Some(("2099-01", FIRST)));
        }
        (releases, patches, branches)
    }

    /// A patch whose commit has a description, and names this.
    fn text_of(sha: &str, subject: &str, names: &str) -> String {
        format!("From {sha} Mon Sep 17 00:00:00 2001\nFrom: Someone <someone@example.org>\nSubject: [PATCH] {subject}\n\nWhy it is so.\n\n{names}\n---\n")
    }

    /// Adds a patch to the last line, by its sha's digit, and what it fixes.
    fn add(patches: &mut Patches, branches: &mut Branches, digit: &str, fixes: Option<(&str, &str)>) {
        let sha = digit.repeat(40);
        let (line, branch) = (patches.lines.last_mut().unwrap(), branches.branches.last_mut().unwrap());
        line.patches.push(Patch { name: format!("{:04}-{digit}.patch", line.patches.len() + 1), text: text_of(&sha, "Fix", fixes.map(|(_, ghsa)| ghsa).unwrap_or_default()) });
        line.tip = Some(sha.clone());
        branch.ahead += 1;
        branch.commits.push(Commit { sha, subject: "Fix".into(), fixes: fixes.map(|(release, ghsa)| crate::branches::Placed { release: release.into(), at: 0, ghsa: ghsa.into() }).into_iter().collect(), ..Commit::default() });
    }

    /// The files as the core gives them, with the other two made from the releases.
    fn inputs(releases: &Releases, patches: &Patches, branches: Option<&Branches>) -> Evidence {
        let digest = releases.digest();
        give(crate::releases::RELEASES.0, "", Given::Loaded(serde_json::to_string(releases).unwrap()));
        give(PATCHES.0, "", Given::Loaded(serde_json::to_string(&Patches { releases: digest.clone(), ..patches.clone() }).unwrap()));
        give(BRANCHES.0, "", branches.map_or(Given::Missing, |branches| Given::Loaded(serde_json::to_string(&Branches { releases: digest, ..branches.clone() }).unwrap())));
        give(crate::ADVISORIES.0, "", Given::Missing);
        give(crusti_sdk::core::LABELS, "", Given::Missing);
        now()
    }

    /// What the pages and the button know as it is pressed.
    fn now() -> Evidence {
        Evidence::of(&Inputs::at(NOW))
    }

    /// What is not as it should be in the first release's patch set (`vet`), as the README of the one
    /// that is made anyway says, or why there is nothing to build it from.
    fn stopped(releases: &Releases, patches: &Patches, branches: Option<&Branches>) -> String {
        said(releases, &inputs(releases, patches, branches))
    }

    /// The dialog as it opens, and once it is asked for the patch set anyway.
    fn shown(releases: &Releases, evidence: &Evidence, chosen: &Chosen) -> (View, View) {
        let dialog = |anyway| dialog(releases, &releases.releases[0], evidence, &Chosen { release: "2099-01".into(), ..chosen.clone() }, anyway);
        (dialog(false), dialog(true))
    }

    /// The README at the top of an archive.
    fn readme(file: &File) -> String {
        let data = crusti_sdk::file::decode(file.base64.as_deref().unwrap()).unwrap();
        unzip(&data).swap_remove(0).1
    }

    fn said(releases: &Releases, evidence: &Evidence) -> String {
        let built = build(&press(serde_json::json!({"release": "2099-01"})));
        let (first, then) = shown(releases, evidence, &Chosen::default());
        // A patch that stops it is not fine on its branch's page.
        if let Some(branches) = evidence.branches.file.as_deref() {
            for patch in vet(releases, &releases.releases[0], evidence).patches.iter().filter(|patch| patch.stops.is_some()) {
                let Some(branch) = branches.branches.iter().find(|branch| branch.line == patch.line) else { continue };
                let page = crate::branches::branch(releases, branches, evidence, &branch.name);
                let table = page.iter().find_map(|node| match node { Node::Table(table) if table.name == "patches" => Some(table), _ => None }).unwrap();
                let at = evidence.patches.file.as_ref().unwrap().lines.iter().find(|line| line.line == patch.line).unwrap().patches.iter().position(|other| other.name == patch.name).unwrap();
                let row = format!("{:?}", table.rows[at].last().unwrap());
                assert!(!row.contains("state: Good"), "{patch:?} {row}");
            }
        }
        match built {
            // If it is not complete, the dialog has one line and a button, and then what it has for
            // one that is. The file's name and README say it.
            Some(Saved::File(file)) => {
                let (whole, then) = (first == then, format!("{then:?}"));
                assert!(then.matches("Download {").count() == 1 && then.contains("text: \"Download patch set\"") && !then.contains("Problem"), "{then}");
                if !whole {
                    assert_eq!(first, ask("Generate patch set anyway"));
                }
                let readme = readme(&file);
                assert_eq!((file.name.ends_with("-not-ready.zip"), file.name.contains("not-ready"), readme.starts_with("# Not ready\n")), (!whole, !whole, !whole), "{} {readme}", file.name);
                let vetted = vet(releases, &releases.releases[0], evidence);
                let wrong: Vec<&String> = vetted.stops.iter().chain(vetted.patches.iter().filter_map(|patch| patch.stops.as_ref())).collect();
                assert!(wrong.is_empty() || !whole, "{readme}");
                for why in &wrong {
                    assert!(readme.contains(*why) && !then.contains(*why), "{why}: {readme} {then}");
                }
                if wrong.is_empty() { String::new() } else { readme }
            }
            Some(Saved::Error(why)) => {
                assert!(first == then && first == [Node::note(why.clone())], "{first:?} {then:?}");
                why
            }
            None => panic!("not loaded"),
        }
    }

    #[test]
    fn only_a_set_whose_every_patch_is_the_release_s_is_built() {
        let (releases, patches, branches) = known();
        assert_eq!(stopped(&releases, &patches, Some(&branches)), "");
        // A patch for another release, or for none, on any line.
        // One that is no fix leaves the fix before it not known.
        for (fixes, why, count) in [(Some(("2099-02", SECOND)), "It is for another release, 2099 February", 1), (None, "It is for no release", 2), (Some(("2099-01", "")), "It is for no release", 2)] {
            let (_, mut patches, mut branches) = known();
            add(&mut patches, &mut branches, "b", fixes);
            let said = stopped(&releases, &patches, Some(&branches));
            assert!(said.contains(why) && said.contains("0002-b.patch") && said.matches("\n- release/v1.2, 000").count() == count, "{said}");
        }
        // Another patch for the same advisory has to be folded into its fix.
        let (_, mut patches, mut branches) = known();
        add(&mut patches, &mut branches, "b", Some(("2099-01", FIRST)));
        let said = stopped(&releases, &patches, Some(&branches));
        assert!(said.contains("2 patches for this advisory: #1 and #2. Fold them into one") && said.matches("\n- release/v1.2, 000").count() == 1, "{said}");
        // The release lists the second patch's advisory before the first's.
        let (mut releases, mut patches, mut branches) = known();
        let second = releases.releases[1].advisories.remove(0);
        releases.releases[0].advisories.insert(0, second);
        add(&mut patches, &mut branches, "b", Some(("2099-01", SECOND)));
        let said = stopped(&releases, &patches, Some(&branches));
        assert!(said.contains("is out of order"), "{said}");
        let (releases, patches, _) = known();
        // Without the branches nothing is known of whose the patches are.
        assert!(stopped(&releases, &patches, None).contains("What is on the patch branches is missing from this page"));
    }

    #[test]
    fn a_fix_is_of_the_release_that_has_its_advisory_now() {
        // The advisory has moved to the other release since the branches were read, and another
        // has its place.
        let (mut releases, patches, branches) = known();
        releases.releases[0].advisories[0].ghsa = SECOND.into();
        releases.releases[1].advisories[0].ghsa = FIRST.into();
        assert!(stopped(&releases, &patches, Some(&branches)).contains("It is for another release, 2099 February"));
        let settled = branches.settled(&releases);
        assert_eq!(settled.branches[0].commits[0].fixes.first().map(|fixes| fixes.release.as_str()), Some("2099-02"));
    }

    #[test]
    fn a_set_that_is_not_whole_or_not_checked_is_not_ready() {
        let (releases, patches, branches) = known();
        type Change = fn(&mut Patches, &mut Branches);
        let changes: [(Change, &str); 12] = [
            (|patches, _| { patches.lines.pop(); }, "security/patches.json does not have that branch"),
            (|patches, _| patches.lines[1].problem = Some("the branch is not on it".into()), "release/v1.2: the branch is not on it."),
            (|patches, _| patches.lines[1].applies = false, "release/v1.2: they are not shown to apply on a public commit."),
            (|patches, _| patches.lines[1].base = None, "release/v1.2: they are not shown to apply on a public commit."),
            (|patches, _| patches.lines[1].public = None, "release/v1.2: they are not shown to apply on a public commit."),
            (|patches, _| patches.lines[1].empty = vec!["0001-a.patch".into()], "release/v1.2: "),
            (|patches, _| patches.lines[1].patches.clear(), "release/v1.2: "),
            (|patches, _| patches.lines[1].tip = Some("c".repeat(40)), "security/patches.json and security/branches.json have different commits of it"),
            (|_, branches| branches.branches[1].commits[0].sha = "c".repeat(40), "security/patches.json and security/branches.json have different commits of it"),
            (|_, branches| branches.branches[1].ahead = 2, "security/patches.json and security/branches.json have different commits of it"),
            (|_, branches| { branches.branches.pop(); }, "security/branches.json does not have that branch"),
            (|_, branches| branches.branches[1].missing = Some("base/release/v1.2".into()), "release/v1.2: base/release/v1.2 is not on the forge"),
        ];
        for (change, why) in changes {
            let (mut patches, mut branches) = (patches.clone(), branches.clone());
            change(&mut patches, &mut branches);
            let said = stopped(&releases, &patches, Some(&branches));
            assert!(said.contains(why), "{why}: {said}");
        }
    }

    #[test]
    fn files_that_are_old_or_made_from_other_releases_make_a_set_that_is_not_ready() {
        let (releases, patches, branches) = known();
        let old = "2099-01-03T10:00:00Z".to_string();
        let stale = |what: &str| format!("security/{what}.json was last collected 2 days ago, at 2099-01-03 10:00 UTC");
        for said in [
            stopped(&releases, &Patches { generated: old.clone(), ..patches.clone() }, Some(&branches)),
            stopped(&releases, &Patches { generated: String::new(), ..patches.clone() }, Some(&branches)),
        ] {
            assert!(said.contains(&stale("patches")) || said.contains("security/patches.json does not say when it was collected"), "{said}");
        }
        assert!(stopped(&releases, &patches, Some(&Branches { generated: old.clone(), ..branches.clone() })).contains(&stale("branches")));
        assert!(stopped(&Releases { generated: old, ..releases.clone() }, &patches, Some(&branches)).contains(&stale("releases")));
        // One made from other releases, or that does not say from which.
        inputs(&releases, &patches, Some(&branches));
        give(BRANCHES.0, "", Given::Loaded(serde_json::to_string(&Branches { releases: "0123456789abcdef".into(), ..branches.clone() }).unwrap()));
        assert!(said(&releases, &now()).contains("security/branches.json was made for other releases"));
        inputs(&releases, &patches, Some(&branches));
        give(PATCHES.0, "", Given::Loaded(serde_json::to_string(&patches).unwrap()));
        assert!(said(&releases, &now()).contains("security/patches.json does not say which releases it was made for"));
        // An old copy of a file that has changed.
        inputs(&releases, &patches, Some(&branches));
        crusti_sdk::data::give_as(PATCHES.0, "", Given::Loaded(serde_json::to_string(&Patches { releases: releases.digest(), ..patches }).unwrap()), true);
        assert!(said(&releases, &now()).contains("a newer security/patches.json could not be fetched"));
    }

    #[test]
    fn a_set_with_a_patch_that_is_also_for_another_release_or_is_undone_is_not_ready() {
        let (releases, mut patches, mut branches) = known();
        branches.branches[1].commits[0].fixes.push(crate::branches::Placed { release: "2099-02".into(), at: 0, ghsa: SECOND.into() });
        assert!(stopped(&releases, &patches, Some(&branches)).contains("It is for another release, 2099 February"));
        let (_, _, whole) = known();
        branches = whole;
        add(&mut patches, &mut branches, "b", None);
        let commits = &mut branches.branches[1].commits;
        (commits[0].subject, commits[1].subject) = ("Fix it".into(), "Revert \"Fix it\"".into());
        assert!(stopped(&releases, &patches, Some(&branches)).contains(&format!("The fix of {FIRST} is reverted by one after it")));
        // Nor is one that names another advisory than its pull request's, or more than one and has
        // no pull request that says which.
        let named = |subject: &str, fixes: bool, ids: &[&str]| {
            let (_, patches, mut branches) = known();
            let commit = &mut branches.branches[1].commits[0];
            (commit.subject, commit.ids) = (subject.into(), Some(ids.iter().map(|id| id.to_string()).collect()));
            if !fixes {
                commit.fixes.clear();
            }
            stopped(&releases, &patches, Some(&branches))
        };
        assert!(named("Fix it", true, &[SECOND]).contains("It is for another release, 2099 February"));
        assert!(named("Other", false, &[SECOND]).contains("It is for another release, 2099 February"));
        assert!(named("Other", false, &[FIRST, SECOND]).contains("or it names more than one advisory"));
        assert!(named("Other", false, &[]).contains("It is for no release"));
        // One that names the release's advisory alone is its fix, whatever its title.
        assert_eq!(named("Other", false, &[FIRST]), "");
        assert_eq!(named("Revert \"Other\"", false, &[FIRST]), "");
        // A commit that may be part of a fix is not said to be one.
        let commit = &mut branches.branches[1].commits[1];
        (commit.subject, commit.perhaps) = ("Part".into(), vec![crate::branches::Placed { release: "2099-01".into(), at: 0, ghsa: FIRST.into() }]);
        assert!(stopped(&releases, &patches, Some(&branches)).contains("the rest of that is not here"));
    }

    #[test]
    fn a_set_with_a_patch_that_names_an_advisory_not_of_the_release_is_not_ready() {
        const OTHER: &str = "GHSA-xxxx-xxxx-xxxx";
        let text = |subject: &str, rest: &str| format!("From {} Mon Sep 17 00:00:00 2001\nFrom: Someone <someone@example.org>\nSubject: [PATCH] {subject}\n\nWhy it is so.\n\n{rest}", "f".repeat(40));
        let with = |text: &str, change: &dyn Fn(&mut Releases, &mut Branches)| {
            let (mut releases, mut patches, mut branches) = known();
            patches.lines[1].patches[0].text = text.into();
            change(&mut releases, &mut branches);
            stopped(&releases, &patches, Some(&branches))
        };
        let nothing = |_: &mut Releases, _: &mut Branches| {};
        assert_eq!(with(&text("Fix", &format!("Fixes {FIRST}.\n---\n")), &nothing), "");
        // In any part of what whoever has the patch reads.
        let encoded = "=?UTF-8?q?Fix=20the=20br=C3=B6ken=20GHSA-xxxx-?=\n =?UTF-8?q?xxxx-xxxx=20thing?=";
        let diff = format!("---\n a.txt | 1 +\n\ndiff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1,2 @@\n+see {OTHER}\n");
        for (subject, rest) in [(encoded, "Why.\n".to_string()), ("Fix", format!("Fixes {OTHER}\n")), ("Fix", format!("Fixes {FIRST} and {OTHER}\n")), ("Fix", format!("Fixes {FIRST}\n---\nNot {OTHER}\n")), ("Fix", format!("Fixes {FIRST}\n{diff}"))] {
            let said = with(&text(subject, &rest), &nothing);
            assert!(said.contains(&format!("Commit fffffff (“Fix”) names {OTHER}, which is not of this release")) && said.matches("\n- release/v1.2, 000").count() == 1, "{subject} {rest}: {said}");
        }
        // Wherever that one is: dropped from this release, a candidate for it, in another one that
        // is not made for this line, or in none.
        let names = text("Fix", &format!("Fixes {FIRST} and {OTHER}\n"));
        let dropped = |releases: &mut Releases, _: &mut Branches| releases.releases[0].dropped.push(crate::releases::Dropped { ghsa: OTHER.into(), ..Default::default() });
        let candidate = |releases: &mut Releases, _: &mut Branches| releases.releases[0].candidates.push(crate::releases::Dropped { ghsa: OTHER.into(), ..Default::default() });
        let elsewhere = |releases: &mut Releases, _: &mut Branches| (releases.releases[1].advisories[0].ghsa, releases.releases[1].branches) = (OTHER.into(), Vec::new());
        for change in [&dropped as &dyn Fn(&mut Releases, &mut Branches), &candidate, &elsewhere] {
            assert!(with(&names, change).contains(&format!(" names {OTHER}")));
        }
        // By what the branches say of the commit, if not by its patch.
        assert!(with(&text("Fix", ""), &|_, branches| branches.branches[1].commits[0].ids = Some(vec![FIRST.into(), OTHER.into()])).contains(&format!(" names {OTHER}")));
        // A CVE is the release's if it is that of one of its advisories.
        let (releases, mut patches, branches) = known();
        patches.lines[1].patches[0].text = text("Fix", &format!("Fixes {FIRST}, CVE-2099-0001\n"));
        assert!(stopped(&releases, &patches, Some(&branches)).contains(" names CVE-2099-0001, which is not known to be of this release"));
        let with_cve = |cve: &str| {
            let advisories = crate::Advisories { schema: crate::SCHEMA, unpublished: true, generated: NOW.into(), advisories: vec![crate::Advisory { id: FIRST.into(), state: crate::State::Draft, cve: Some(cve.into()), ..crate::Advisory::default() }], ..crate::Advisories::default() };
            inputs(&releases, &patches, Some(&branches));
            give(crate::ADVISORIES.0, "", Given::Loaded(serde_json::to_string(&advisories).unwrap()));
            said(&releases, &now())
        };
        assert_eq!(with_cve("CVE-2099-0001"), "");
        assert!(with_cve("CVE-2099-0002").contains(" names CVE-2099-0001, which is not of this release"));
    }

    #[test]
    fn a_set_with_a_patch_that_names_no_advisory_or_has_no_description_is_not_ready() {
        let with = |body: &str, changelog: &[&str], change: &dyn Fn(&mut Releases, &mut Branches)| {
            let (mut releases, mut patches, mut branches) = known();
            releases.changelog = changelog.iter().map(|path| path.to_string()).collect();
            patches.lines[1].patches[0].text = format!("From {} Mon Sep 17 00:00:00 2001\nSubject: [PATCH] Fix\n\n{body}", "f".repeat(40));
            change(&mut releases, &mut branches);
            stopped(&releases, &patches, Some(&branches))
        };
        let same = |_: &mut Releases, _: &mut Branches| {};
        assert_eq!(with(&format!("Why.\n\nFixes {FIRST}\n---\n"), &[], &same), "");
        // It says which of them it is, and of which commit.
        let described = "Commit fffffff (“Fix”) has no description";
        for body in [format!("Fixes {FIRST}\n---\n"), format!("Fixes {FIRST}\n\nSigned-off-by: Someone <someone@example.org>\n---\n")] {
            let said = with(&body, &[], &same);
            assert!(said.contains(described) && !said.contains("names no advisory") && said.matches("\n- release/v1.2, 000").count() == 1, "{said}");
        }
        let said = with("Why.\n---\n", &[], &same);
        assert!(said.contains("Commit fffffff (“Fix”) names no advisory") && !said.contains("has no description"), "{said}");
        assert!(with("\n---\n", &[], &same).contains("Commit fffffff (“Fix”) names no advisory and has no description"));
        assert!(with("GHSA-xxxx-xxxx-xxxx\n---\n", &[], &same).contains("names GHSA-xxxx-xxxx-xxxx, which is not of this release and does not name GHSA-aaaa-aaaa-aaaa and has no description"));
        // What it names is under its message.
        let said = with("Why.\n---\n\ndiff --git a/a b/a\n+++ b/a\n+GHSA-xxxx-xxxx-xxxx\n", &[], &same);
        assert!(said.contains("names GHSA-xxxx-xxxx-xxxx, which is not of this release and does not name GHSA-aaaa-aaaa-aaaa") && !said.contains("names no advisory"), "{said}");
        // One of two that it fixes.
        let both = |releases: &mut Releases, branches: &mut Branches| {
            releases.releases[0].advisories.push(crate::releases::Entry { ghsa: "GHSA-cccc-cccc-cccc".into(), ..Default::default() });
            branches.branches[1].commits[0].fixes.push(crate::branches::Placed { release: "2099-01".into(), at: 1, ghsa: "GHSA-cccc-cccc-cccc".into() });
        };
        assert!(with(&format!("Why.\n\nFixes {FIRST}\n---\n"), &[], &both).contains("Commit fffffff (“Fix”) does not name GHSA-cccc-cccc-cccc"));
        // Its line in the changelog names it too.
        let body = format!("Why.\n---\n\ndiff --git a/changes.yaml b/changes.yaml\n+++ b/changes.yaml\n+{FIRST}\n");
        assert_eq!(with(&body, &["changes.yaml"], &same), "");
        assert!(with(&body, &[], &same).contains("names no advisory"));
    }

    #[test]
    fn a_set_that_may_not_have_the_fix_is_not_ready() {
        let (releases, mut patches, mut branches) = known();
        add(&mut patches, &mut branches, "b", None);
        branches.branches[1].commits[1].subject = "Revert the fix".into();
        assert!(stopped(&releases, &patches, Some(&branches)).contains(&format!("Whether the fix of {FIRST} is still there is not known. Patch 2, “Revert the fix”, is no fix")));
        // One that undoes it says so too, in its own row.
        let (_, mut patches, mut branches) = known();
        add(&mut patches, &mut branches, "b", Some(("2099-02", SECOND)));
        branches.branches[1].commits[0].fixes[0].release = "2099-01".into();
        let mut releases = releases;
        let second = releases.releases[1].advisories.remove(0);
        releases.releases[0].advisories.push(second);
        patches.lines[1].patches[1].text = text_of(&"b".repeat(40), "Other", &format!("{SECOND}\n\nThis reverts {FIRST}."));
        branches.branches[1].commits[1].subject = "Other".into();
        let said = stopped(&releases, &patches, Some(&branches));
        assert!(said.matches("\n- release/v1.2, 000").count() == 2 && said.contains(&format!("It says “This reverts {FIRST}.”, which reverts a fix before it")), "{said}");
    }

    #[test]
    fn each_line_has_a_directory_of_its_own() {
        assert_eq!(dirs(&["main", "release/v1.2", "release/v1.1"]), ["main", "1.2", "1.1"]);
        assert_eq!(dirs(&["main", "release/v1.2", "lts/v1.2", "lts/v1.3"]), ["main", "release-v1.2", "lts-v1.2", "1.3"]);
        assert_eq!(dirs(&["main", "Main"]), ["main", "Main-2"]);
        assert_eq!(dirs(&["a/b", "a-b", "a-b-2", "README.md"]), ["a-b", "a-b-2", "a-b-2-2", "README.md-2"]);
        // Those that would still share one are not ready.
        let with = |name: &str, other: &str| {
            let (mut releases, mut patches, mut branches) = known();
            releases.releases.iter_mut().for_each(|release| release.branches = vec![name.into(), other.into()]);
            for (at, name) in [(1, name), (2, other)] {
                if at == 2 {
                    (patches.lines, branches.branches) = (vec![patches.lines[0].clone(), patches.lines[1].clone(), patches.lines[1].clone()], vec![branches.branches[0].clone(), branches.branches[1].clone(), branches.branches[1].clone()]);
                }
                (patches.lines[at].line, branches.branches[at].line) = (name.into(), name.into());
            }
            stopped(&releases, &patches, Some(&branches))
        };
        assert_eq!(with("release/v1.2", "lts/v1.2"), "");
        assert!(with("a/b", "a-b").contains("a/b and a-b would have the same directory, a-b, so that of the second is a-b-2."));
        assert!(with("release/x", "Release/X").contains("would have the same directory"));
        assert!(with("release/v1.2", "README.md").contains("README.md: its directory would have the name of the README, so it is README.md-2."));
        // Their files are apart.
        let lines = [line("release/v1.2", &[("0001-a.patch", "From a\n")]), line("lts/v1.2", &[("0001-a.patch", "From b\n")])];
        let files = files(&Settings::default(), &Release::default(), &lines.iter().collect::<Vec<_>>(), ("p", "p.zip"), "");
        let paths: std::collections::BTreeSet<&str> = files.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(paths.len(), files.len());
        assert!(files.iter().any(|(path, text)| path == "p/lts-v1.2/README.md" && text.contains("git am --keep-cr p/lts-v1.2/*.patch")));
    }

    #[test]
    fn a_part_of_a_name_is_safe_only_as_it_is_written() {
        for (part, is) in [("pre1", true), ("a.b_c-d", true), ("", false), ("-x", false), (".x", false), ("a/b", false), ("a b", false), ("é", false)] {
            assert_eq!(safe(part), is, "{part}");
        }
        // With a name that cannot be, there is no download, and it says so.
        let (releases, patches, branches) = known();
        let evidence = inputs(&releases, &patches, Some(&branches));
        let shown = |suffix: &str| format!("{:?}", shown(&releases, &evidence, &Chosen { suffix: suffix.into(), ..Chosen::default() }).1);
        assert!(shown("x").contains("Download patch set") && !shown("-x").contains("Download patch set") && shown("-x").contains("The suffix can only have"));
    }

    #[test]
    fn the_readme_says_what_the_release_lacks() {
        // It is the same as the release's page says.
        let (releases, patches, branches) = known();
        let shown = |releases: &Releases, change: &dyn Fn(&mut crate::Advisories), ci: &str| {
            let advisory = |id: &str| crate::Advisory { id: id.into(), state: crate::State::Draft, ..crate::Advisory::default() };
            let mut advisories = crate::Advisories { schema: crate::SCHEMA, unpublished: true, generated: NOW.into(), advisories: vec![advisory(FIRST), advisory(SECOND)], ..crate::Advisories::default() };
            change(&mut advisories);
            let mut branches = branches.clone();
            for branch in &mut branches.branches {
                let tip = branch.commits[0].sha.clone();
                (branch.checks, branch.checked, branch.tip) = (Some(ci.into()), Some(tip.clone()), Some(tip));
            }
            inputs(releases, &patches, Some(&branches));
            give(crate::ADVISORIES.0, "", Given::Loaded(serde_json::to_string(&advisories).unwrap()));
            let labels = serde_json::json!({"schema": crusti_sdk::labels::SCHEMA, "generated": NOW, "given": [{"kind": crate::ADVISORY, "id": FIRST, "label": "issues"}]});
            give(crusti_sdk::core::LABELS, "", Given::Loaded(labels.to_string()));
            let evidence = now();
            assert_eq!(said(releases, &evidence), "");
            let vetted = vet(releases, &releases.releases[0], &evidence);
            reasons(releases, &releases.releases[0], &evidence, &vetted).join("\n")
        };
        let nothing = |_: &mut crate::Advisories| {};
        for (state, why) in [(crate::State::Closed, "was closed"), (crate::State::Withdrawn, "was withdrawn"), (crate::State::Published, "is already public"), (crate::State::Triage, "not accepted yet")] {
            let said = shown(&releases, &|of| of.advisories[0].state = state, "success");
            assert!(said.contains(why) && said.contains(FIRST) && !said.contains(SECOND), "{said}");
        }
        assert!(shown(&releases, &nothing, "failure").contains("CI failing"));
        assert!(!shown(&releases, &nothing, "success").contains("CI failing"));
        assert!(shown(&releases, &|of| { of.advisories.remove(0); }, "success").contains("It is not in the collected advisories"));
        assert!(shown(&releases, &|of| of.generated = "2099-01-01T00:00:00Z".into(), "success").contains("security/advisories.json was last collected 4 days ago"));
        let with = |change: &dyn Fn(&mut Releases)| {
            let mut releases = releases.clone();
            change(&mut releases);
            shown(&releases, &nothing, "success")
        };
        assert!(with(&|of| of.review_issues = vec!["issues".into()]).contains("Issues found (issues)"));
        assert!(with(&|of| of.releases[0].problems = vec!["Entry 2 has no advisory, so it is left out.".into()]).contains("Entry 2 has no advisory, so it is left out."));
        assert!(with(&|of| of.releases[0].target = Some("2099-01-04".into())).contains("It is late: it was expected on 2099-01-04."));
    }

    #[test]
    fn what_is_not_ready_is_said_once_and_the_worst_first() {
        let (releases, patches, mut branches) = known();
        branches.branches[0].behind = 3;
        (branches.branches[0].upstream, branches.branches[0].checks) = ("base/main".into(), Some("failure".into()));
        let advisories = crate::Advisories { schema: crate::SCHEMA, unpublished: true, generated: NOW.into(), advisories: vec![crate::Advisory { id: FIRST.into(), state: crate::State::Published, ..crate::Advisory::default() }], ..crate::Advisories::default() };
        inputs(&releases, &patches, Some(&branches));
        give(crate::ADVISORIES.0, "", Given::Loaded(serde_json::to_string(&advisories).unwrap()));
        let lines = || reasons(&releases, &releases.releases[0], &now(), &Vetted::default());
        // One line for the advisory, and one for each branch.
        let found = lines();
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found[0].starts_with(FIRST) && found[0].matches("is already public").count() == 1 && found[0].matches("It has no CVSS score").count() == 1, "{found:?}");
        // That it is behind is not red, and is said if nothing is.
        assert!(found[1].contains("CI failing") && !found[1].contains("3 behind"), "{found:?}");
        branches.branches[0].checks = None;
        inputs(&releases, &patches, Some(&branches));
        assert_eq!(lines().concat().matches("3 behind base/main").count(), 1);
    }

    #[test]
    fn a_release_that_is_out_has_no_set_and_one_with_no_fix_there_is_not_ready() {
        let (releases, patches, branches) = known();
        // One that is out shares its branches with the next, whose patches are not named either.
        let mut out = releases.clone();
        out.releases[0].released = Some("2099-01-20".into());
        let said = stopped(&out, &patches, Some(&branches));
        assert!(said.starts_with("This release is out"), "{said}");
        let mut none = releases.clone();
        none.releases[0].advisories.clear();
        assert!(stopped(&none, &patches, Some(&branches)).contains("This release has no advisories"));
        // Its one fix is on neither branch: what is there is the other release's.
        let mut other = branches.clone();
        for branch in &mut other.branches {
            branch.commits[0].fixes = vec![crate::branches::Placed { release: "2099-02".into(), at: 0, ghsa: SECOND.into() }];
            branch.commits[0].ids = Some(vec![SECOND.into()]);
        }
        assert!(stopped(&releases, &patches, Some(&other)).contains("main: none of the release's fixes are on it"));
        // That is said once, and not of each fix too.
        assert!(!texts(&releases, &patches, &other).iter().any(|text| text.contains("not on the branch")));
    }

    #[test]
    fn a_fix_that_is_not_there_yet_is_said() {
        let (mut releases, patches, branches) = known();
        releases.releases[0].advisories.push(crate::releases::Entry { ghsa: "GHSA-cccc-cccc-cccc".into(), ..Default::default() });
        assert_eq!(stopped(&releases, &patches, Some(&branches)), "");
        // Once, at the advisory, with each line that does not have it.
        let texts = texts(&releases, &patches, &branches);
        assert_eq!(texts.iter().filter(|text| text.contains("not on the branch") || text.contains("GHSA-cccc-cccc-cccc")).collect::<Vec<_>>(), ["GHSA-cccc-cccc-cccc: fix: no pull request. main: not on the branch. release/v1.2: not on the branch."], "{texts:?}");
    }

    /// Why the first release's patch set is not complete.
    fn texts(releases: &Releases, patches: &Patches, branches: &Branches) -> Vec<String> {
        let advisory = |id: &str| crate::Advisory { id: id.into(), state: crate::State::Draft, ..crate::Advisory::default() };
        let advisories = crate::Advisories { schema: crate::SCHEMA, unpublished: true, generated: NOW.into(), advisories: vec![advisory(FIRST), advisory(SECOND), advisory("GHSA-cccc-cccc-cccc")], ..crate::Advisories::default() };
        let mut releases = releases.clone();
        releases.checks = serde_json::from_value(serde_json::json!([{"check": "fix"}])).unwrap();
        inputs(&releases, patches, Some(branches));
        give(crate::ADVISORIES.0, "", Given::Loaded(serde_json::to_string(&advisories).unwrap()));
        reasons(&releases, &releases.releases[0], &now(), &vet(&releases, &releases.releases[0], &now()))
    }

    #[test]
    fn what_is_wrong_with_a_patch_is_said_of_it_alone() {
        let count = |texts: &[String], words: &str| texts.iter().map(|text| text.matches(words).count()).sum::<usize>();
        // Two patches to fold.
        let (releases, mut patches, mut branches) = known();
        add(&mut patches, &mut branches, "b", Some(("2099-01", FIRST)));
        let said = texts(&releases, &patches, &branches);
        assert!(count(&said, "Fold them into one") == 1 && !said.iter().any(|why| why.starts_with(FIRST)), "{said:?}");
        // One that is undone, by a patch that is no fix.
        let (releases, mut patches, mut branches) = known();
        add(&mut patches, &mut branches, "b", None);
        patches.lines[1].patches[1].text = text_of(&"b".repeat(40), "Other", &format!("This reverts {FIRST}."));
        let said = texts(&releases, &patches, &branches);
        assert!(count(&said, "is reverted by one after it") == 1 && count(&said, "a later patch reverts it") == 0 && count(&said, "Fixes that a later patch reverts") == 0 && count(&said, "for no release") == 1 && !said.iter().any(|why| why.starts_with(FIRST)), "{said:?}");
        // The patches are of other commits than the branch.
        let (releases, mut patches, branches) = known();
        patches.lines[1].tip = Some("c".repeat(40));
        assert_eq!(count(&texts(&releases, &patches, &branches), "have different commits of it"), 1);
    }

    #[test]
    fn a_name_too_long_to_save_is_refused() {
        let release = Release { slug: "2099-01".into(), ..Release::default() };
        let of = |length: usize| names(&Settings::default(), &release, &Chosen { name: "a".repeat(length), stamp: false, ..Chosen::default() }, "0", true);
        let (_, longest) = of(crusti_sdk::file::NAME_MOST - "patches-.zip".len()).unwrap();
        assert_eq!(crusti_sdk::file::name(&longest), longest);
        assert!(of(crusti_sdk::file::NAME_MOST - "patches-.zip".len() + 1).unwrap_err().contains("at most 128"));
    }

    #[test]
    fn a_readme_with_a_command_of_its_own_is_not_said_to_be_checked() {
        let with = |readme: &str| Settings { readme: readme.into(), ..Settings::default() };
        assert!(Settings::default().checked(true) && with("Run {apply}").checked(true) && with(&format!("Run {APPLY}")).checked(true));
        // A command of the settings' own is checked if it does what the checked one does.
        let applying = |apply: &str, cr: bool| Settings { apply: apply.into(), flat: true, ..with("Run {apply}") }.checked(cr);
        assert!(applying("git am ../patches/{version}/*patch", false) && applying("git am --keep-cr ../p/{version}/*.patch", true) && applying("  ", true));
        // The path is to where it unpacks: into a directory of its name unless it is flat.
        let nested = |apply: &str| Settings { apply: apply.into(), ..with("Run {apply}") }.checked(false);
        assert!(nested("git am ../patches/{dir}/{version}/*patch") && nested("git am {dir}/{version}/*.patch") && !nested("git am ../patches/{version}/*patch"));
        assert!(applying("git am {dir}/{version}/*.patch", false) && !applying("git am ../{dir}/{version}/*.patch", false));
        for apply in ["git am ../patches/{version}/*patch", "git am -3 x/{version}/*.patch", "git am x/{version}/*.diff", "git am {version}/*.patch", "git am $(rm)/{version}/*.patch", "git apply x/{version}/*.patch", "git am --keep-cr\nx/{version}/*.patch", "git am --keep-cr #/{version}/*.patch", "git am --keep-cr !!/{version}/*.patch", "git am --keep-cr --directory=x/{version}/*.patch", "git am --keep-cr 'x/{version}/*.patch", "git am\t--keep-cr x/{version}/*.patch"] {
            assert!(!applying(apply, true), "{apply}");
        }
        for other in ["Run git am {dir}/{version}/*.patch", "Nothing", "{apply} or git am -3 x", "{apply}, or patch -p1"] {
            assert!(!with(other).checked(true), "{other}");
            let (mut releases, patches, branches) = known();
            releases.patch_set = Some(with(other));
            let shown = format!("{:?}", shown(&releases, &inputs(&releases, &patches, Some(&branches)), &Chosen::default()).1);
            assert!(shown.contains("a command of its own, which was not checked"), "{shown}");
        }
    }

    #[test]
    fn the_dialog_says_each_branch_tip_it_is_built_from() {
        let (releases, mut patches, branches) = known();
        for line in &mut patches.lines {
            line.branch = format!("fixes/{}", line.line);
        }
        let shown = format!("{:?}", shown(&releases, &inputs(&releases, &patches, Some(&branches)), &Chosen::default()).1);
        assert!(shown.contains("Check that each branch is still at it"), "{shown}");
        for line in &patches.lines {
            assert!(shown.contains(&format!("/tree/fixes/{}\"", line.line)), "{shown}");
            if let Some(tip) = &line.tip {
                assert!(shown.contains(&format!("/commit/{tip}")), "{shown}");
            }
        }
    }

    #[test]
    fn a_patch_set_is_ready_only_if_it_can_be_named() {
        let (mut releases, patches, branches) = known();
        let evidence = inputs(&releases, &patches, Some(&branches));
        let (first, then) = shown(&releases, &evidence, &Chosen::default());
        assert_eq!(ready(&releases, &releases.releases[0].clone(), &evidence), first == then);
        releases.patch_set = Some(Settings { prefix: "two words".into(), ..Settings::default() });
        let evidence = inputs(&releases, &patches, Some(&branches));
        assert!(!ready(&releases, &releases.releases[0].clone(), &evidence));
    }

    #[test]
    fn the_email_attaches_the_patch_set_as_it_is_named() {
        let (mut releases, patches, branches) = known();
        releases.email = Some(crate::email::Settings { attach: true, ..crate::email::Settings::default() });
        inputs(&releases, &patches, Some(&branches));
        let advisories = crate::Advisories { advisories: releases.releases.iter().flat_map(|release| &release.advisories).map(|entry| crate::Advisory { id: entry.ghsa.clone(), ..crate::Advisory::default() }).collect(), schema: crate::SCHEMA, unpublished: true, generated: NOW.into(), ..crate::Advisories::default() };
        give(crate::ADVISORIES.0, "", Given::Loaded(serde_json::to_string(&advisories).unwrap()));
        let chosen = Chosen { release: "2099-01".into(), suffix: "pre1".into(), ..Chosen::default() };
        // The dialog names it, and its download asks for it so.
        let shown = format!("{:?}", crate::email::dialog(&releases, &releases.releases[0], &Evidence::of(&Inputs::at(NOW)), &chosen, true));
        assert!(shown.contains("Attached: ") && shown.contains("patches-2099-01.pre1") && shown.contains("Suffix"), "{shown}");
        // Before the email is made, the fields and a press, and no download.
        let first = format!("{:?}", crate::email::dialog(&releases, &releases.releases[0], &Evidence::of(&Inputs::at(NOW)), &chosen, false));
        assert!(first.contains("Suffix") && first.contains("Attached: ") && first.contains("Generate email") && !first.contains("Download"), "{first}");
        // A name that cannot be used is said, with no press or download until it is changed.
        let bad = format!("{:?}", crate::email::dialog(&releases, &releases.releases[0], &Evidence::of(&Inputs::at(NOW)), &Chosen { suffix: "a b".into(), ..chosen.clone() }, true));
        assert!(bad.contains("Problem") && bad.contains("Suffix") && !bad.contains("Generate") && !bad.contains("Download"), "{bad}");
        // With the patch set's own download, and what it is built from, as it has no dialog of its own.
        assert!(shown.contains("Download the patch set") && shown.contains("patch-set-tips") && shown.contains("\"patch-set\""), "{shown}");
        let Some(Saved::File(file)) = crate::email::build(&Message { args: serde_json::to_value(&chosen).unwrap(), now: NOW.into() }) else { panic!() };
        let text = format!("{:?}", file.text);
        assert!(text.contains("multipart/mixed") && text.contains("filename=") && text.contains("patches-2099-01.pre1"), "{text}");
    }

    #[test]
    fn the_email_waits_for_the_patch_set_and_says_if_there_is_none() {
        let (mut releases, patches, branches) = known();
        releases.email = Some(crate::email::Settings { attach: true, ..crate::email::Settings::default() });
        let advisories = crate::Advisories { advisories: releases.releases.iter().flat_map(|release| &release.advisories).map(|entry| crate::Advisory { id: entry.ghsa.clone(), ..crate::Advisory::default() }).collect(), schema: crate::SCHEMA, unpublished: true, generated: NOW.into(), ..crate::Advisories::default() };
        let given = |patches: Given| {
            inputs(&releases, &Patches::default(), Some(&branches));
            give(PATCHES.0, "", patches);
            give(crate::ADVISORIES.0, "", Given::Loaded(serde_json::to_string(&advisories).unwrap()));
        };
        let digest = releases.digest();
        let loaded = Given::Loaded(serde_json::to_string(&Patches { releases: digest, ..patches.clone() }).unwrap());
        // The text waits for the patches too, as whether it is complete depends on them.
        for text in [false, true] {
            let asked = Message { args: serde_json::json!({"release": "2099-01", "as": if text { "text" } else { "eml" }}), now: NOW.into() };
            given(loaded.clone());
            assert!(crate::email::build(&asked).is_some());
            given(Given::Loading);
            assert!(crate::email::build(&asked).is_none(), "{text}");
        }
        // With no patches, the dialog says why, and has no fields, name or download for them.
        given(Given::Missing);
        let shown = format!("{:?}", crate::email::dialog(&releases, &releases.releases[0], &Evidence::of(&Inputs::at(NOW)), &Chosen::default(), true));
        assert!(!shown.contains("Attached: ") && !shown.contains("Suffix") && !shown.contains("Download the patch set") && shown.contains("Download as .eml"), "{shown}");
    }

    #[test]
    fn a_press_waits_for_the_files() {
        let (releases, patches, branches) = known();
        for kind in [crate::releases::RELEASES.0, crate::branches::BRANCHES.0, PATCHES.0] {
            inputs(&releases, &patches, Some(&branches));
            let asked = press(serde_json::json!({"release": "2099-01"}));
            assert!(matches!(build(&asked), Some(Saved::File(_))));
            crusti_sdk::data::give(kind, "", crusti_sdk::data::Given::Loading);
            assert!(build(&asked).is_none(), "{kind}");
        }
    }

    #[test]
    fn a_press_builds_the_archive_from_the_loaded_files() {
        let (releases, patches, branches) = known();
        inputs(&releases, &patches, Some(&branches));
        // Without the advisories it is not ready.
        let message = press;
        let asked = serde_json::json!({"release": "2099-01", "suffix": "post1"});
        let Some(Saved::File(file)) = build(&message(asked)) else { panic!() };
        assert_eq!((file.name.as_str(), file.mime.as_str()), ("patches-2099-01.post1-not-ready.zip", "application/zip"));
        let bad = build(&message(serde_json::json!({"release": "2099-01", "suffix": "../x"})));
        assert!(matches!(bad, Some(Saved::Error(problem)) if problem.starts_with("The suffix")));
        let Some(Saved::File(stamped)) = build(&message(serde_json::json!({"release": "2099-01", "name": "2401", "prefix": "p"}))) else { panic!() };
        assert_eq!(stamped.name, format!("p-2401.{}-not-ready.zip", seconds("2099-01-05T18:00:00Z")));
        let Some(Saved::File(plain)) = build(&message(serde_json::json!({"release": "2099-01", "stamp": false}))) else { panic!() };
        assert_eq!(plain.name, "patches-2099-01-not-ready.zip");
    }

    /// What a press gives of a release that everything is done for, after a change, with what the
    /// dialog shows as it opens and once it is asked for the patch set anyway.
    fn pressed(change: &dyn Fn(&mut Releases, &mut Patches, &mut Branches, &mut crate::Advisories)) -> ((View, View), Option<Saved>) {
        let (mut releases, mut patches, mut branches) = known();
        for branch in &mut branches.branches {
            let tip = branch.commits[0].sha.clone();
            (branch.checks, branch.checked, branch.tip) = (Some("success".into()), Some(tip.clone()), Some(tip));
        }
        releases.checks = serde_json::from_value(serde_json::json!([{"check": "lines"}])).unwrap();
        releases.review_issues = vec!["issues".into()];
        let mut advisories = crate::Advisories { schema: crate::SCHEMA, unpublished: true, generated: NOW.into(), advisories: vec![crate::Advisory { id: FIRST.into(), state: crate::State::Draft, ..crate::Advisory::default() }], ..crate::Advisories::default() };
        change(&mut releases, &mut patches, &mut branches, &mut advisories);
        inputs(&releases, &patches, Some(&branches));
        give(crate::ADVISORIES.0, "", Given::Loaded(serde_json::to_string(&advisories).unwrap()));
        let labels = serde_json::json!({"schema": crusti_sdk::labels::SCHEMA, "generated": NOW, "given": [{"kind": crate::ADVISORY, "id": SECOND, "label": "issues"}]});
        give(crusti_sdk::core::LABELS, "", Given::Loaded(labels.to_string()));
        let chosen = Chosen { release: "2099-01".into(), stamp: false, ..Chosen::default() };
        (shown(&releases, &now(), &chosen), build(&press(serde_json::to_value(&chosen).unwrap())))
    }

    #[test]
    fn a_set_that_is_not_complete_is_made_if_it_is_asked_for() {
        let ((first, then), Some(Saved::File(file))) = pressed(&|_, _, _, _| {}) else { panic!() };
        assert!(first == then && format!("{first:?}").contains("text: \"Download patch set\""), "{first:?}");
        assert!(file.name == "patches-2099-01.zip" && readme(&file).starts_with("# 2099 January\n\nUnpack this with `unzip patches-2099-01.zip`."), "{}", file.name);
        let ask = ask("Generate patch set anyway");
        // The same but for the archive's name.
        let normal = |view: &View| format!("{view:?}").replace("-not-ready", "");
        let complete = normal(&first);
        // Whatever it is that is not done, it is said once, and only in the README.
        type Change = fn(&mut Releases, &mut Patches, &mut Branches, &mut crate::Advisories);
        let changes: [(Change, &str); 6] = [
            (|releases, _, _, _| releases.releases[0].problems.push("Entry 2 has no advisory, so it is left out.".into()), "Entry 2 has no advisory"),
            (|releases, _, _, _| releases.releases[0].target = Some("2099-01-04".into()), "It is late"),
            (|_, _, branches, _| branches.branches[0].checks = Some("failure".into()), "CI failing"),
            (|_, _, _, advisories| advisories.advisories[0].state = crate::State::Published, "already public"),
            (|_, patches, _, _| patches.lines[0].applies = false, "they are not shown to apply on a public commit"),
            (|_, patches, branches, _| { add(patches, branches, "b", Some(("2099-01", FIRST))); branches.branches[1].tip = Some("b".repeat(40)); branches.branches[1].checked = Some("b".repeat(40)); }, "Fold them into one"),
        ];
        for (change, why) in changes {
            let ((first, then), Some(Saved::File(file))) = pressed(&change) else { panic!("{why}") };
            let readme = readme(&file);
            assert_eq!(first, ask, "{why}");
            assert!(normal(&then) == complete || why.starts_with("Fold"), "{why}: {then:?}");
            assert!(file.name == "patches-2099-01-not-ready.zip" && readme.starts_with("# Not ready\n") && readme.contains("\n# 2099 January\n"), "{why}: {readme}");
            assert_eq!(readme.matches(why).count(), 1, "{readme}");
        }
        // An issue that a review found is no different.
        let ((first, _), Some(Saved::File(file))) = pressed(&|releases, patches, branches, advisories| {
            releases.releases[0].advisories[0].ghsa = SECOND.into();
            advisories.advisories[0].id = SECOND.into();
            for at in 0..2 {
                patches.lines[at].patches[0].text = patches.lines[at].patches[0].text.replace(FIRST, SECOND);
                branches.branches[at].commits[0].fixes[0].ghsa = SECOND.into();
            }
        }) else { panic!() };
        assert!(first == ask && readme(&file).matches("Issues found (issues)").count() == 1, "{}", readme(&file));
    }

    #[test]
    fn a_set_has_what_there_is_and_there_is_none_of_nothing() {
        // One line has no patches, or is not there: the set has the other, and says so.
        let changes: [fn(&mut Patches); 2] = [|patches| patches.lines[0].patches.clear(), |patches| { patches.lines.remove(0); }];
        for change in changes {
            let (_, Some(Saved::File(file))) = pressed(&|_, patches, _, _| change(patches)) else { panic!() };
            let files = unzip(&crusti_sdk::file::decode(file.base64.as_deref().unwrap()).unwrap());
            assert!(files[0].1.contains("main") && files[0].1.matches("not in the patch set.").count() == 1, "{files:?}");
            assert!(files.iter().all(|(path, _)| !path.contains("/main/")) && files.iter().any(|(path, _)| path.ends_with("/1.2/0001-f.patch")), "{files:?}");
        }
        let ((first, then), Some(Saved::Error(why))) = pressed(&|_, patches, _, _| patches.lines.iter_mut().for_each(|line| line.patches.clear())) else { panic!() };
        assert_eq!(why, "security/patches.json has no patches of this release's branches.");
        assert!(first == then && first == [Node::note(why)]);
        // Nor without the file, or if it cannot be read.
        let (releases, patches, branches) = known();
        for given in [Given::Missing, Given::Unreadable, Given::Failed, Given::Loaded("{".into())] {
            inputs(&releases, &patches, Some(&branches));
            give(PATCHES.0, "", given);
            let why = said(&releases, &now());
            assert!(why.contains("patches") && !why.contains('\n'), "{why}");
        }
    }

    #[test]
    fn a_time_is_read_as_seconds() {
        assert_eq!((seconds("1970-01-01T00:00:00Z"), seconds("2000-03-01T01:02:03Z"), seconds("nonsense")), (0, 951_872_523, 0));
    }
}
