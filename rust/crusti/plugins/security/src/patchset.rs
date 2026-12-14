//! The patches on each branch that a release is made from, as `patches.json` has them.
//! `security patches` writes them (`patches`), and the pages read from each whether its commit
//! names the advisory that it fixes, and whether its message has a description.

use crate::branches::{Branch, same_sha};
use crate::undone::Undoes;
use crusti_sdk::model::{Files, Kind, Named};
use serde::{Deserialize, Serialize};

/// The data kind of the patches file.
pub const PATCHES: Kind = Kind("security/patches");
/// The path of the file under the site's data.
pub const PATCHES_FILES: Files = Files { at: "security/patches", named: Named::One };
/// The file's schema version. Bump it when the format changes.
pub const SCHEMA: u32 = 2;
/// The command that applies a line's patches, with `{dir}` and `{version}` for the directory they
/// are in. `security patches` runs it to check them. `--keep-cr` is for files with CRLF line ends,
/// which `git am` would otherwise change or fail on.
pub const APPLY: &str = "git am --keep-cr {dir}/{version}/*.patch";

/// The command that applies the patches in a directory.
pub fn applying(dir: &str, version: &str) -> String {
    APPLY.replace("{dir}", dir).replace("{version}", version)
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
    /// is not text is not read.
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

/// The directory for a line's patches: the version at the end of a release branch (`1.2` for
/// `release/v1.2`), or the line itself with `/` as `-`.
pub fn version(line: &str) -> String {
    let tail = line.rsplit('/').next().unwrap_or(line);
    match tail.strip_prefix('v') {
        Some(version) if !version.is_empty() && version.chars().all(|c| c.is_ascii_digit() || c == '.') => version.into(),
        _ => line.replace('/', "-"),
    }
}

/// Whether a line's patches are the branch's commits, all of them and in order.
pub fn same_commits(line: &Line, branch: &Branch) -> bool {
    branch.ahead == branch.commits.len() as u64
        && branch.commits.len() == line.patches.len()
        && line.patches.iter().zip(&branch.commits).all(|(patch, commit)| patch.sha().is_some_and(|sha| same_sha(&sha, &commit.sha)))
        && branch.commits.last().is_none_or(|commit| line.tip.as_deref().is_some_and(|tip| same_sha(tip, &commit.sha)))
        && branch.tip.as_deref().is_none_or(|tip| line.tip.as_deref().is_some_and(|of| same_sha(tip, of)))
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn what_is_in_a_file_that_is_not_text_is_not_read() {
        let diff = |inside: &str| format!("---\n a.bin | Bin 0 -> 9 bytes\n 1 file changed, 0 insertions(+), 0 deletions(-)\n\ndiff --git a/a.bin b/a.bin\nnew file mode 100644\n{inside}\n");
        let patch = made("Subject: [PATCH] Fix", "Why.\n", &diff("GIT binary patch\nliteral 9\nGHSA-xxxx-xxxx-xxxx\n"));
        assert!(patch.reveals().is_empty());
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
}
