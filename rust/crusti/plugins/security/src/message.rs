//! Whether a commit message has a description: whether its body says anything of the change. What
//! only says where the change is from, who signed it, or which advisory it fixes does not.

use crate::linked::ids_in;

/// The words of a line that only refers to something, as `See also: <link>` does.
const REFERRING: [&str; 39] = [
    "address", "addresses", "addressed", "advisories", "advisory", "also", "and", "bug", "close", "closed", "closes", "cve", "fix", "fixed", "fixes", "fixing", "for", "ghsa", "in", "issue", "link", "of", "part", "ref", "reference",
    "references", "refs", "related", "resolve", "resolved", "resolves", "security", "see", "the", "this", "to", "url", "with", "from",
];

/// Whether the body of a commit message describes the change. Lines that are the title again,
/// trailers, where it was picked or backported from, and references alone do not count. Any other
/// text does, however short.
pub fn describes(title: &str, body: &str) -> bool {
    let title = crate::branches::same(title);
    let mut trailing = false;
    for line in body.lines() {
        // A trailer can go on over lines that are indented.
        if trailing && line.starts_with([' ', '\t']) && !line.trim().is_empty() {
            continue;
        }
        let line = line.trim();
        trailing = is_trailer(line);
        if trailing || is_picked(line) || crate::branches::same(line) == title {
            continue;
        }
        if !only_refers(after_backport(line)) {
            return true;
        }
    }
    false
}

/// Whether a line is a trailer that says who or what had a part in the commit:
/// `Signed-off-by: ...` and the like, or `Fixes: <commit> ("<its title>")`.
fn is_trailer(line: &str) -> bool {
    let Some((key, value)) = line.split_once(':') else { return false };
    let key = key.to_ascii_lowercase();
    let named = key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && (key.ends_with("-by") || ["cc", "change-id", "commit-id", "reviewed-on"].contains(&key.as_str()));
    named || (key == "fixes" && value.split_whitespace().next().is_some_and(is_sha) && (value.contains("(\"") || value.split_whitespace().count() == 1))
}

pub(crate) fn is_sha(word: &str) -> bool {
    (7..=40).contains(&word.len()) && word.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether a line says only which commit this was picked from, as `git cherry-pick -x` writes it.
fn is_picked(line: &str) -> bool {
    let line = line.trim_matches(['(', ')', '.']).to_ascii_lowercase().replace("cherry-picked", "cherry picked");
    line.strip_prefix("cherry picked from commit ").is_some_and(|commit| is_sha(commit.trim()))
}

/// A line without the sentence that says which pull request this is a backport of, if it starts
/// with one: what is left is what follows it on the line.
fn after_backport(line: &str) -> &str {
    let start = "backport of ";
    let backport = line.get(..start.len()).is_some_and(|said| said.eq_ignore_ascii_case(start)) && line[start.len()..].split_whitespace().next().is_some_and(|of| is_reference(of) || of.contains("://"));
    if backport { line.split_once(". ").map_or("", |(_, rest)| rest) } else { line }
}

/// Whether a word is a pull request or issue, as `#12` or `acme/widget#12`, or has an advisory's id.
pub(crate) fn is_reference(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '#');
    let number = word.rsplit_once('#').is_some_and(|(_, number)| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()));
    number || !ids_in(word).is_empty()
}

/// Whether a line has nothing but references: advisories, issues and links, in plain text,
/// Markdown or RST, with words such as `Fixes`. So does one with no words, and one that only
/// starts a list of them, as `Fixes:`.
pub(crate) fn only_refers(line: &str) -> bool {
    let (mut text, mut rest, mut refers) = (String::new(), line, false);
    // A link's address says nothing. What the link is called can.
    while let Some(at) = rest.find("https://").into_iter().chain(rest.find("http://")).min() {
        text.push_str(&rest[..at]);
        text.push(' ');
        rest = &rest[at..];
        rest = &rest[rest.find(|c: char| c.is_whitespace() || ")>]\"'`".contains(c)).unwrap_or(rest.len())..];
        refers = true;
    }
    text.push_str(rest);
    let mut words = false;
    for word in text.split(|c: char| c.is_whitespace() || "()[]<>`\"',;".contains(c)) {
        let bare = word.trim_matches(|c: char| !c.is_alphanumeric());
        if is_reference(word) {
            refers = true;
        } else if !bare.is_empty() {
            words = true;
            if !REFERRING.contains(&bare.to_lowercase().as_str()) {
                return false;
            }
        }
    }
    refers || !words || line.ends_with(':')
}

#[cfg(test)]
mod tests {
    use super::*;

    const TITLE: &str = "widget: check the length of a header";

    #[test]
    fn what_only_refers_is_no_description() {
        let url = "https://forge.example/acme/widget/security/advisories/GHSA-abcd-1234-wxyz";
        for body in [
            "".to_string(),
            "\n  \n\t\n".into(),
            // The title again.
            TITLE.into(),
            format!("{TITLE} (#12)"),
            // Trailers.
            "Signed-off-by: Someone <someone@example.com>".into(),
            "Co-authored-by: Someone <someone@example.com>\nReviewed-by: Other\nCc: Third <third@example.com>\nChange-Id: I0123456789".into(),
            "Reported-by: Someone with a long name\n  who goes on over the line\nSigned-off-by: Other".into(),
            "Fixes: 0123456789ab (\"widget: read a header\")".into(),
            "Fixes: 0123456789ab".into(),
            // Where it is from.
            "(cherry picked from commit 0123456789abcdef0123456789abcdef01234567)".into(),
            "(Cherry-picked from commit 0123456)".into(),
            "Backport of #12".into(),
            "Backport of #12 to release/v1.2.".into(),
            "Backport of acme/widget#12 (widget: check it) to the 1.2 branch".into(),
            "Backport of https://forge.example/acme/widget/pull/12 to release/v1.2".into(),
            // References.
            format!("Fix: [GHSA-abcd-1234-wxyz]({url})"),
            "Fixes GHSA-abcd-1234-wxyz".into(),
            "This fixes ghsa-abcd-1234-wxyz and CVE-2099-12345.".into(),
            format!("Fixes: {url}"),
            format!("`GHSA-abcd-1234-wxyz <{url}>`_"),
            format!("Fixes `GHSA-abcd-1234-wxyz <{url}>`__."),
            format!(".. _GHSA-abcd-1234-wxyz: {url}"),
            format!("[GHSA-abcd-1234-wxyz]: {url}"),
            format!("[Security advisory]({url})"),
            format!("<{url}>"),
            "forge.example/acme/widget/security/advisories/GHSA-abcd-1234-wxyz".into(),
            format!("Fixes:\n\n- {url}\n- CVE-2099-12345\n"),
            format!("Fixes [GHSA-abcd-1234-wxyz]\n({url})"),
            "Closes #12, acme/widget#13".into(),
            "---\n***".into(),
            // All of them at once.
            format!("{TITLE}\n\nFixes: {url}\n\nBackport of #12 to release/v1.2\n\n(cherry picked from commit 0123456789)\n\nSigned-off-by: Someone <someone@example.com>\n"),
        ] {
            assert!(!describes(TITLE, &body), "{body}");
        }
    }

    #[test]
    fn any_real_text_is_a_description() {
        for body in [
            "A header can be too long.",
            "Why not.",
            "見出しの長さを調べる",
            "Fixes GHSA-abcd-1234-wxyz, where a long header is read past its end.",
            "Fixes: https://forge.example/a by checking the length first",
            "[A long header is read past its end](https://forge.example/acme/widget/issues/12)",
            "Fix the reader",
            "Fixes the advisory",
            "Note: the length is in bytes.",
            "Read-only: the widget is not changed",
            "Fixes: deadbeef is now written as text",
            "Backport of the reader",
            "Backport of #12. The reader moved, so this checks it there.",
            "(cherry picked from commit 0123456789, without its tests)",
            "    if length > most { return }",
            "Signed-off-by: Someone <someone@example.com>\n\nThe length is checked first.",
            "Signed-off-by: Someone\nThe length is checked first.",
        ] {
            assert!(describes(TITLE, body), "{body}");
        }
    }
}
