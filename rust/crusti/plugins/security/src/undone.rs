//! Which of a branch's commits a later one takes out. A commit undoes one before it on the branch
//! only if a word for that, such as `Reverts`, is right before what that one is called: its sha,
//! its pull request, its advisory or its quoted title. That has the forms that `git revert` and the
//! forges write. Anything else that a message says of other commits says nothing here.

use crate::branches::{Commit, same, same_sha};

/// What a message calls another commit.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Named {
    Sha(String),
    /// A pull request, and its repository as `owner/name`, if that is said.
    Pull(Option<String>, u64),
    Id(String),
    /// A title, as `nested` has it.
    Title((usize, String)),
}

/// What a commit's message says that it undoes, each with the words that say so.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Undoes(Vec<(Vec<Named>, String)>);

/// Words for undoing, as right before what is undone. `Reapply` is how git calls the revert of a
/// revert.
const UNDOING: &[&[&str]] = &[
    &["revert"], &["reverts"], &["reverting"], &["reverted"],
    &["undo"], &["undoes"], &["undoing"], &["undid"],
    &["rollback"], &["rollbacks"], &["backout"], &["backouts"],
    &["back", "out"], &["backs", "out"], &["backing", "out"], &["backed", "out"],
    &["roll", "back"], &["rolls", "back"], &["rolling", "back"], &["rolled", "back"],
    &[REAPPLY],
];
const REAPPLY: &str = "reapply";

/// Words that say before one of those that it is not so, as `n't` does, and those of two words.
const NOT: &[&str] = &["not", "never", "cannot", "nor", "neither", "without"];
const NOT_AS: &[(&str, &str)] = &[("instead", "of"), ("rather", "than"), ("no", "longer"), ("no", "need"), ("no", "reason")];

/// What can be between the two, as in `must not be used to revert`. After any other word it is of
/// something else: `It did not help so revert #12`.
const BETWEEN: &[&str] = &["be", "used", "to", "by", "meant", "intended", "supposed", "going", "necessary", "itself", "actually", "yet", "ever"];

/// Words before `#12 is reverted` that say that it may not be.
const IF: &[&str] = &["if", "when", "once", "unless", "before", "until"];

/// Before `reverted` and the like, these make it what happened to something else, or which it is, as
/// in `the reverted #12`.
const BEING: &[&str] = &["the", "is", "was", "are", "were", "be", "been", "being"];

/// What can be around a name that is no part of it.
const BEFORE: &[char] = &['[', '<', '`', '*', '_'];
const AFTER: &[char] = &['.', ',', ';', ':', '!', '?', ')', ']', '>', '`', '*', '_'];

/// A word of a message.
struct Word<'a> {
    text: &'a str,
    /// The first of its line, and then whether the line is one of a list, and after an empty one.
    first: bool,
    bullet: bool,
    apart: bool,
    /// Whether a sentence starts with it, whatever the one before it ends with: in a list, after an
    /// empty line, and around a line such as `Risk: none`.
    starts: bool,
    /// How far in its line is.
    indent: usize,
}

impl Word<'_> {
    /// It in lower case, without what is around it.
    fn bare(&self) -> String {
        self.text.trim_start_matches(['(', '[', '*', '_']).trim_end_matches(AFTER).to_lowercase().replace('’', "'")
    }
}

/// Whether a line is one such as `Docs Changes: no` or a trailer.
fn is_field(line: &str) -> bool {
    line.split_once(':').is_some_and(|(key, value)| {
        let words = key.split(' ').count();
        (value.is_empty() || value.starts_with(char::is_whitespace)) && words <= 4 && key.starts_with(|c: char| c.is_ascii_uppercase()) && key.chars().all(|c| c.is_alphanumeric() || " -_".contains(c))
    })
}

/// The words of a message, without what makes a line one of a list or a quote.
fn words(text: &str) -> Vec<Word<'_>> {
    let mut words = Vec::new();
    let (mut apart, mut field) = (false, false);
    for whole in text.lines() {
        let line = whole.trim_start_matches(|c: char| c.is_whitespace() || c == '>');
        let number = line.trim_start_matches(|c: char| c.is_ascii_digit());
        let item = line.strip_prefix(['-', '*', '+', '•']).or_else(|| number.strip_prefix(['.', ')']).filter(|_| number.len() < line.len())).filter(|rest| rest.starts_with(char::is_whitespace));
        let after = std::mem::replace(&mut field, is_field(line));
        let mut first = true;
        for text in item.unwrap_or(line).split_whitespace() {
            let bullet = first && item.is_some();
            words.push(Word { text, first, bullet, apart: first && apart, starts: first && (apart || bullet || after || field), indent: whole.len() - line.len() });
            first = false;
        }
        apart = first;
    }
    words
}

/// What a whole word calls a commit by, if it does.
fn name(word: &str) -> Option<Named> {
    let word = word.trim_start_matches(BEFORE);
    // The text of a Markdown link.
    let word = word.split_once("](").map_or(word, |(text, _)| text).trim_end_matches(AFTER);
    if let Some(id) = crate::linked::ids_in(word).first() {
        // Alone, or as the last of a link.
        return (word.len() == id.len() || (word.contains("://") && word.len() == word.rfind('/')? + 1 + id.len())).then(|| Named::Id(id.clone()));
    }
    if let Some((_, link)) = word.split_once("://") {
        let parts: Vec<&str> = link.split(['/', '?', '#']).collect();
        let [_, owner, repo, kind, which, ..] = parts.as_slice() else { return None };
        return match *kind {
            "pull" => Some(Named::Pull(Some(format!("{owner}/{repo}")), which.parse().ok()?)),
            "commit" => Some(*which).filter(|sha| crate::message::is_sha(sha)).map(|sha| Named::Sha(sha.into())),
            _ => None,
        };
    }
    if crate::message::is_sha(word) {
        return Some(Named::Sha(word.into()));
    }
    let start = |with: &str| word.get(..with.len()).filter(|start| start.eq_ignore_ascii_case(with)).map(|_| &word[with.len()..]);
    let (repo, number) = match start("gh-").or_else(|| start("pr#")) {
        Some(number) => ("", number),
        None => word.split_once('#')?,
    };
    let number = Some(number).filter(|number| number.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()?;
    match repo.split('/').collect::<Vec<_>>().as_slice() {
        [""] => Some(Named::Pull(None, number)),
        [owner, name] if !owner.is_empty() && !name.is_empty() => Some(Named::Pull(Some(repo.into()), number)),
        _ => None,
    }
}

/// The name that starts at a word, and how many words it has.
fn named(words: &[Word]) -> Option<(Named, usize)> {
    let word = words.first()?;
    // `pull request #11`, `PR #11` and `commit 0123456`.
    let of_pull = word.text.eq_ignore_ascii_case("pull") && words.get(1).is_some_and(|next| ["request", "requests"].contains(&next.text.to_lowercase().as_str()));
    if let Some(pull @ Named::Pull(None, _)) = words.get(2).filter(|_| of_pull).and_then(|next| name(next.text)) {
        return Some((pull, 3));
    }
    let next = words.get(1).and_then(|next| name(next.text));
    match (word.text.to_lowercase().as_str(), next) {
        ("pr" | "prs", Some(pull @ Named::Pull(None, _))) => return Some((pull, 2)),
        ("commit" | "commits", Some(sha @ Named::Sha(_))) => return Some((sha, 2)),
        _ => {}
    }
    if let Some(name) = name(word.text) {
        return Some((name, 1));
    }
    // A quoted title, to the first quote that closes it and not one in it.
    let open = word.text.chars().next().filter(|open| "\"“'‘`".contains(*open))?;
    let mut title = String::new();
    for (at, word) in words.iter().enumerate().take_while(|(at, word)| *at == 0 || !word.apart) {
        title = format!("{title} {}", word.text);
        let end = title.trim_end_matches(['.', ',', ';', ':', '!', '?', ')']);
        let inside = end.trim_start().strip_prefix(open).and_then(|rest| rest.strip_suffix(['"', '”', '\'', '’', '`']));
        if let Some(inside) = inside.filter(|inside| !inside.is_empty() && inside.matches('"').count() % 2 == 0) {
            return Some((Named::Title(nested(inside)), at + 1));
        }
    }
    None
}

/// How many words there are of what can be before several names in one word, as `PRs`.
fn before_several(words: &[Word]) -> usize {
    let is = |at: usize, of: &[&str]| words.get(at).is_some_and(|word| of.contains(&word.text.to_lowercase().as_str()));
    if is(0, &["pull"]) && is(1, &["request", "requests"]) { 2 } else { usize::from(is(0, &["pr", "prs", "commit", "commits"])) }
}

/// The names that start at a word, and how many words they have: one, or more with only a comma
/// between them, as `#11,#12`.
fn several(words: &[Word]) -> Option<(Vec<Named>, usize)> {
    let at = before_several(words);
    let parts: Vec<&str> = words.get(at)?.text.split(',').filter(|part| !part.is_empty()).collect();
    if parts.len() > 1
        && let Some(names) = parts.into_iter().map(name).collect()
    {
        return Some((names, at + 1));
    }
    named(words).map(|(name, length)| (vec![name], length))
}

/// The names of a list that starts at a word, such as `#11, #12 and #13`, and how many words it has.
fn list(words: &[Word]) -> (Vec<Named>, usize) {
    let (mut names, mut at, mut end) = (Vec::new(), 0, 0);
    while let Some((more, length)) = several(&words[at..]) {
        names.extend(more);
        end = at + length;
        let and = words.get(end).is_some_and(|word| ["and", "&", "+"].contains(&word.text));
        if !and && !words[end - 1].text.ends_with(',') {
            break;
        }
        at = end + usize::from(and);
    }
    (names, end)
}

/// The words before one in its sentence, the last first.
fn before<'a>(words: &'a [Word], at: usize) -> impl Iterator<Item = String> + 'a {
    (1..=at).rev().take_while(|at| !words[*at].starts && !words[at - 1].text.ends_with(['.', ',', ';', ':', '!', '?', ')'])).map(|at| words[at - 1].bare())
}

/// Whether what is right before a word for undoing says that it is not done. That it can be, or has
/// to be, is taken for that it is: asking about one that is not costs less than missing one that is.
fn denied(words: &[Word], at: usize) -> bool {
    let mut before = before(words, at).peekable();
    while let Some(word) = before.next() {
        let word = word.as_str();
        if NOT.contains(&word) || word.ends_with("n't") || before.peek().is_some_and(|first| NOT_AS.contains(&(first, word))) {
            return true;
        }
        if !BETWEEN.contains(&word) {
            return false;
        }
    }
    false
}

/// Whether what is right before a name that `is reverted` says that it may not be.
fn may_be(words: &[Word], at: usize) -> bool {
    before(words, at).find(|word| !["or", "and", "pr", "pull", "request", "requests"].contains(&word.as_str()) && name(word).is_none()).is_some_and(|word| IF.contains(&word.as_str()))
}

/// How many words there are of `the following commits:` or `commits:`, if that is what is there.
fn heading(words: &[Word]) -> usize {
    let is = |at: usize, of: &[&str]| words.get(at).is_some_and(|word| of.contains(&word.bare().as_str()));
    let ends = |at: usize| words[at].text.ends_with(':');
    let following = if is(0, &["the"]) && is(1, &["following"]) { 2 } else { 0 };
    if following > 0 && ends(1) {
        return following;
    }
    let pull = is(following, &["pull"]) && is(following + 1, &["request", "requests"]);
    let kind = if pull { 2 } else { usize::from(is(following, &["commit", "commits", "pr", "prs", "patch", "patches"])) };
    if kind > 0 && (following > 0 || ends(kind - 1)) { following + kind } else { following }
}

impl Undoes {
    pub fn of(message: &str) -> Undoes {
        let words = words(message);
        let mut found = Vec::new();
        let mut add = |names: Vec<Named>, from: usize, to: usize| {
            if !names.is_empty() {
                let start = (0..=from).rev().find(|at| words[*at].first).unwrap_or(from);
                found.push((names, shown(&words[start..to].iter().map(|word| word.text).collect::<Vec<_>>().join(" "))));
            }
        };
        for at in 0..words.len() {
            // `#11 was reverted`.
            if let Some((name, length)) = named(&words[at..]) {
                let after: Vec<String> = words[at + length..].iter().take(2).map(Word::bare).collect();
                if !may_be(&words, at) && matches!(after.iter().map(String::as_str).collect::<Vec<_>>().as_slice(), ["is" | "was", "reverted"]) && !words[at + length - 1].text.ends_with(['.', ',', ';', ':']) {
                    add(vec![name], at, at + length + 2);
                }
            }
            let Some(undoing) = UNDOING.iter().find(|of| of.iter().enumerate().all(|(next, word)| words.get(at + next).is_some_and(|found| found.bare() == *word))) else { continue };
            let mut start = at + undoing.len();
            // Anything else that ends it ends what it says too.
            if words[start - 1].text.ends_with(['.', ',', ';', '!', '?', ')']) || denied(&words, at) {
                continue;
            }
            if !words[start - 1].text.ends_with(':') {
                start += heading(&words[start..]);
            }
            let colon = words[start - 1].text.ends_with(':');
            let Some(next) = words.get(start).filter(|next| !next.apart || colon) else { continue };
            // `#12 was reverted` says nothing of what is after it, but for a list.
            let done = undoing[0].ends_with("ed") && before(&words, at).next().is_some_and(|word| BEING.contains(&word.as_str()));
            if done && !(colon && next.bullet) {
                continue;
            }
            if !next.bullet {
                let (mut names, length) = list(&words[start..]);
                if undoing == &[REAPPLY] {
                    // It takes out the revert of that title.
                    names = names.into_iter().filter_map(|name| if let Named::Title((times, title)) = name { Some(Named::Title((times + 1, title))) } else { None }).collect();
                }
                add(names, at, start + length);
                continue;
            }
            // A list below it, with what each line starts with. It ends at a line that is neither one
            // of it nor goes on with one: further in, or in lower case and no heading.
            let mut indent = next.indent;
            for (item, word) in words.iter().enumerate().skip(start).filter(|(_, word)| word.first) {
                if word.bullet {
                    indent = word.indent;
                    let (names, length) = list(&words[item..]);
                    add(names, at, item + length);
                    continue;
                }
                let last = words[item + 1..].iter().position(|word| word.first).map_or(words.len(), |next| item + 1 + next) - 1;
                let goes_on = !word.apart && word.text.starts_with(char::is_lowercase) && !words[last].text.ends_with(':');
                if word.indent <= indent && !goes_on {
                    break;
                }
            }
        }
        Undoes(found)
    }
}

/// A sentence as it is shown: cut, if it is long.
fn shown(text: &str) -> String {
    const MOST: usize = 100;
    if text.chars().count() > MOST { text.chars().take(MOST).collect::<String>().trim_end().to_string() + "…" } else { text.to_string() }
}

/// A title as how many times over it takes out the commit whose title it quotes, and that title.
/// `Reapply "..."` is what takes out `Revert "..."`, so it is two.
fn nested(title: &str) -> (usize, String) {
    let mut title = same(title);
    let mut times = 0;
    loop {
        let inside = |start: &str| title.strip_prefix(start).and_then(|rest| rest.strip_suffix('"')).map(same);
        let (more, inner) = match (inside("revert \""), inside("reapply \"")) {
            (Some(inner), _) => (1, inner),
            (_, Some(inner)) => (2, inner),
            _ => return (times, title),
        };
        (times, title) = (times + more, inner);
    }
}

/// How a commit stands at the end of the branch, and what it says of those before it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Standing {
    /// The commit that took it out, if it is not there any more.
    pub out: Option<usize>,
    /// Whether it takes one before it out, or puts one back.
    pub takes: bool,
    /// What it says that shows that.
    pub said: Vec<String>,
    /// Whether it says that of any before it, also if that is out already.
    pub names: bool,
}

/// How each commit of a branch stands, given in order, each with the pull requests that it is of,
/// in the repository with this name.
pub fn still(commits: &[Commit], pulls: &[Vec<u64>], repo: &str) -> Vec<Standing> {
    let titles: Vec<(usize, String)> = commits.iter().map(|commit| nested(&commit.subject)).collect();
    let mut standing = vec![Standing::default(); commits.len()];
    let mut there = vec![true; commits.len()];
    // What each commit takes out.
    let mut of: Vec<Vec<usize>> = vec![Vec::new(); commits.len()];
    for (at, commit) in commits.iter().enumerate() {
        let find = |name: &Named, there: &[bool]| -> Vec<usize> {
            let is = |before: &usize| match name {
                Named::Sha(sha) => same_sha(&sha.to_ascii_lowercase(), &commits[*before].sha),
                Named::Pull(of, number) => of.as_ref().is_none_or(|of| of.eq_ignore_ascii_case(repo)) && pulls[*before].contains(number),
                Named::Id(id) => commits[*before].fixes.iter().any(|fixes| fixes.ghsa == *id) || commits[*before].cves.contains(id),
                Named::Title(title) => titles[*before] == *title,
            };
            let mut found: Vec<usize> = (0..at).filter(is).collect();
            // Of more with one title it is the last that is there.
            if let (Named::Title(_), Some(last)) = (name, found.iter().copied().rfind(|before| there[*before]).or(found.last().copied())) {
                found = vec![last];
            }
            found
        };
        // The title quotes what the message names by its sha, so it is only for if that has none.
        for says in [&commit.undoes, &Undoes::of(&commit.subject)] {
            if standing[at].names {
                break;
            }
            for (names, text) in &says.0 {
                for target in names.iter().flat_map(|name| find(name, &there)) {
                    standing[at].names = true;
                    if there[target] && !of[at].contains(&target) {
                        of[at].push(target);
                        if !standing[at].said.contains(text) {
                            standing[at].said.push(text.clone());
                        }
                    }
                }
            }
        }
        standing[at].takes = !of[at].is_empty();
        for target in of[at].clone() {
            flip(target, &of, &mut there);
        }
        for before in 0..at {
            standing[before].out = if there[before] { None } else { standing[before].out.or(Some(at)) };
        }
    }
    standing
}

/// Takes a commit out, or puts it back, and the other way round what it takes out itself.
fn flip(at: usize, of: &[Vec<usize>], there: &mut [bool]) {
    there[at] = !there[at];
    for target in &of[at] {
        flip(*target, of, there);
    }
}

#[cfg(test)]
mod tests {
    use super::{still as both, *};
    use crate::branches::Placed;

    /// Which of some commits are still there.
    fn there(commits: &[Commit]) -> Vec<bool> {
        both(commits, &vec![Vec::new(); commits.len()], "acme/widget").into_iter().map(|standing| standing.out.is_none()).collect()
    }

    fn sha(at: usize) -> String {
        format!("{at:x}").repeat(40)
    }

    /// Commits with these titles and bodies.
    fn commits(said: &[(&str, &str)]) -> Vec<Commit> {
        said.iter().enumerate().map(|(at, (title, body))| Commit { sha: sha(at + 1), subject: title.to_string(), undoes: Undoes::of(body), ..Commit::default() }).collect()
    }

    fn titled(titles: &[&str]) -> Vec<bool> {
        there(&commits(&titles.iter().map(|title| (*title, "")).collect::<Vec<_>>()))
    }

    #[test]
    fn a_chain_of_reverts_is_gone_through_in_order() {
        assert_eq!(titled(&["Fix", "Other"]), [true, true]);
        assert_eq!(titled(&["Fix", "Revert \"Fix\""]), [false, true]);
        assert!(titled(&["Fix", "Revert \"Fix\"", "Reapply \"Fix\""])[0]);
        assert!(titled(&["Fix", "Revert \"Fix\"", "Revert \"Revert \"Fix\"\""])[0]);
        assert!(!titled(&["Fix", "Revert \"Fix\"", "Reapply \"Fix\"", "Revert \"Reapply \"Fix\"\""])[0]);
        assert!(!titled(&["Fix", "Revert \"Fix\"", "Revert \"Revert \"Fix\"\"", "Revert \"Revert \"Revert \"Fix\"\"\""])[0]);
        assert!(titled(&["Fix", "Revert \"Fix\"", "Reapply \"Fix\"", "Revert \"Reapply \"Fix\"\"", "Reapply \"Reapply \"Fix\"\""])[0]);
        // Taken out and put back over again, and as merged by a forge.
        assert!(!titled(&["Fix (#1)", "Revert \"Fix (#1)\" (#2)", "Reapply \"Fix (#1)\" (#3)", "revert \"fix\" (#4)"])[0]);
        // One that landed again is another.
        assert_eq!(titled(&["Fix", "Revert \"Fix\"", "Fix"]), [false, true, true]);
        assert_eq!(titled(&["Fix", "Revert \"Fix\"", "Fix", "Revert \"Fix\""]), [false, true, false, true]);
        // Two of the same title, each taken out.
        assert_eq!(titled(&["Fix", "Fix", "Revert \"Fix\"", "Revert \"Fix\""]), [false, false, true, true]);
        // Nothing is there to put back.
        assert_eq!(titled(&["Fix", "Reapply \"Fix\""]), [true, true]);
        // Which one took it out is told, also of one that was put back and taken out again.
        let out = |titles: &[&str]| both(&commits(&titles.iter().map(|title| (*title, "")).collect::<Vec<_>>()), &vec![Vec::new(); titles.len()], "")[0].out;
        assert_eq!((out(&["Fix", "Revert \"Fix\"", "Other"]), out(&["Fix", "Revert \"Fix\"", "Reapply \"Fix\"", "Revert \"Reapply \"Fix\"\""])), (Some(1), Some(3)));
    }

    #[test]
    fn a_revert_is_by_the_commit_it_names() {
        for title in ["revert: Fix", "[v1.2] Revert \"Fix\"", "Undo the fix", "Something else", "Revert \"A title that is cut…"] {
            assert_eq!(there(&commits(&[("Fix", ""), ("Other", ""), (title, &format!("Why.\n\nThis reverts commit {}.", sha(1)))])), [false, true, true], "{title}");
            assert!(there(&commits(&[("Fix", ""), (title, &format!("This reverts commit {}.", &sha(1)[..9])), ("Reapply it", &format!("This reverts commit {}.", sha(2)))]))[0], "{title}");
        }
        // The title that is quoted counts if the sha is of another branch, and not if it is of this.
        assert_eq!(there(&commits(&[("Fix", ""), ("Revert \"Fix\"", &format!("This reverts commits {} and {}.", sha(8), sha(9)))])), [false, true]);
        assert_eq!(there(&commits(&[("Fix", ""), ("Fix", ""), ("Revert \"Fix\"", &format!("This reverts commit {}.", sha(1)))])), [false, true, true]);
        // It names two, or one that is out already.
        assert_eq!(there(&commits(&[("Fix", ""), ("Other", ""), ("Take both out", &format!("This reverts commit {}.\nThis reverts commit {}.", sha(1), sha(2)))])), [false, false, true]);
        assert_eq!(there(&commits(&[("Fix", ""), ("Revert \"Fix\"", ""), ("Other", &format!("Reverts {}.", sha(1)))])), [false, true, true]);
    }

    /// Whether the second of two fixes undoes the first, with this in its message.
    fn undoes(title: &str, body: &str) -> bool {
        let mut commits = commits(&[("Check the length of a header", ""), (title, body)]);
        (commits[0].fixes, commits[1].fixes) = (vec![Placed { ghsa: "GHSA-aaaa-aaaa-aaaa".into(), ..Placed::default() }], vec![Placed { ghsa: "GHSA-bbbb-bbbb-bbbb".into(), ..Placed::default() }]);
        commits[0].cves = vec!["CVE-2099-1234".into()];
        let standing = both(&commits, &[vec![11], vec![20]], "acme/widget-fixes");
        assert_eq!((standing[0].out.is_some(), standing[1].said.is_empty()), (standing[1].takes, !standing[1].takes));
        standing[1].takes
    }

    #[test]
    fn a_word_for_undoing_right_before_what_an_earlier_one_is_called_undoes_it() {
        let blocks = [
            "Reverts #11", "revert #11.", "Reverting #11", "Undo #11", "Undoes #11, as it is slow.", "Back out #11", "Backs out #11", "Roll back #11", "Rolls back #11", "REVERTS #11", "Reverts: #11", "**Reverts** #11",
            "Reverts PR #11", "Reverts PR#11", "Reverts pr #11", "Reverts GH-11", "Reverts acme/widget-fixes#11", "Reverts Acme/Widget-Fixes#11.", "Reverts https://forge.example/acme/widget-fixes/pull/11",
            "Reverts pull request #11", "Reverts pull request #11.", "Reverts Pull Request #11", "This reverts pull\nrequest #11.", "Reverts pull requests #11 and #12", "Reverts pull requests #12, #13 and #11", "Reverts pull request #12 and pull request #11",
            "Reverts pull requests:\n- #12\n- #11", "Reverts the following pull requests:\n- #11", "Pull request #11 was reverted",
            "Reverts https://forge.example/acme/widget-fixes/pull/11/files.", "Reverts [#11](https://forge.example/acme/widget-fixes/pull/11)", "Reverts `#11`",
            "Reverts GHSA-aaaa-aaaa-aaaa.", "Reverts CVE-2099-1234", "Reverts https://forge.example/acme/widget/security/advisories/GHSA-aaaa-aaaa-aaaa",
            "This reverts commit 1111111111111111111111111111111111111111.", "Reverts 1111111", "Reverts https://forge.example/acme/widget-fixes/commit/1111111111",
            "This reverts\ncommit 1111111111111111111111111111111111111111.", "This reverts commit\n1111111111111111111111111111111111111111.", "This reverts commit 1111111111, reversing\nchanges made to abcdef0123.",
            "Revert \"Check the length of a header\"", "Revert \"Check the length of a header (#11)\"", "Undo “Check the length of a header”.", "Revert 'Check the length of a header'", "Back out `Check the length of a header`",
            "Revert\n\"Check the length\nof a header\"", "* Revert \"Check the length of a header\"", "> Revert \"Check the length of a header\"", "1. Revert \"Check the length of a header\"",
            "Reverts #12 and #11.", "Reverts #12, #11", "Reverts #12, #13, and #11", "Reverts #12 & #11", "Reverts \"Another\" and \"Check the length of a header\"", "This reverts commits 9999999999 and 1111111111.",
            "This reverts:\n- #12\n- #11", "This reverts:\n\n* #12 (the first try)\n* #11 (the second)", "Reverts\n- #11", "Reverts:\n  1. #12, which goes\n     on here\n  2. \"Check the length of a header\"", "This reverts:\n#11",
            "#11 is reverted.", "#11 was reverted, as it is slow.", "PR #11 was reverted", "\"Check the length of a header\" was reverted.", "GHSA-aaaa-aaaa-aaaa is reverted here.",
            "This is not slow. Reverts #11", "It does not fix it, so revert #11.", "The reader can be slow; undo #11",
        ];
        for body in blocks {
            assert!(undoes("Limit the body", body), "{body}");
            assert!(undoes("Limit the body", &format!("The body has no limit.\n\n{body}\n\nSigned-off-by: Someone <someone@example.com>")), "{body}");
            // So does its title.
            assert!(body.contains('\n') || undoes(body, ""), "{body}");
        }
    }

    #[test]
    fn it_is_undone_in_any_form_and_whatever_is_said_before_that() {
        let blocks = [
            // What is denied is something else.
            "Docs Changes: no\n\nThis reverts commit 1111111111111111111111111111111111111111.", "Docs Changes: no\nReverts #11", "Tested: not\nReverts #11", "Release Notes: never\nRevert #11", "It is not\n\nReverts #11", "- It is not\n- Reverts #11",
            "It did not help so revert #11.", "It did not help. Revert #11.", "It is no use, reverts #11", "This does not only fix it but reverts #11", "Not only reverts #11 but adds a test", "There is no other way, so this undoes #11.", "Instead revert #11", "No: revert #11",
            // Other forms.
            "Reverted #11", "Undoing #11", "Undid #11", "Backed out #11", "Backing out #11", "Rolled back #11", "Rolling back #11", "We reverted #11.", "This has reverted PR #11", "Reverted \"Check the length of a header\"",
            // Lists.
            "Reverts PRs #11 and #12", "Reverts PRs #12 and #11", "Reverts PRs #12, #11", "Reverts commits:\n- 9999999999\n- 1111111111", "Reverts commits:\n\n* 1111111111", "Reverts PRs:\n- #11", "Reverts the following:\n- #12\n- #11",
            "This reverts the following:\n\n- #11", "Reverts the following commits:\n- 1111111111", "Reverts the following PRs:\n- #12\n- #11", "Reverts the following patches:\n- \"Check the length of a header\"", "Reverts the following: #12, #11", "Reverted the following PRs:\n- #11",
            "The following were reverted:\n- #11", "Reverts:\n- #12\n\n- #11", "Reverts:\n- #12, which goes\non here\n- #11", "Reverts:\n- #12\n\n  It was slow:\n\n- #11", "Reverts:\n- #12\n  - #11",
            // It is done, or may be.
            "Revert #11", "This is to revert #11.", "This is done to revert #11", "In order to revert #11, the reader is reset too.", "We had to revert #11.", "It is easy: revert #11.", "If it is slow, #11 is reverted.", "If it breaks #11 is reverted.", "As #11 was reverted, this goes too.",
            "If #12 is slow, revert #11", "It did not help so revert #11.", "We should not have had to revert #11.", "Rollback #11", "Rollbacks #11", "Backout #11.", "Backouts #11", "Rollback: #11",
            "Reverts #12,#11", "Reverts #11,#12.", "Reverts #12,#13, #11", "Reverts #12,#13 and #11", "Reverts PRs #12,#11", "Reverts pull requests #12,#11", "Reverts commits 9999999999,1111111111.", "This reverts:\n- #12,#11",
            // That it can be done, or has to be, may be why it is.
            "It broke a client, so we need to revert #11.", "We want to revert #11.", "It is easier to revert #11 than to fix it.", "Makes it safe to revert #11 later.", "It is easy to revert #11 then.", "This makes it possible to roll back #11.",
            "Says how to undo #11.", "To be able to back out #11, this is apart.", "If you want to revert #11, set the guard.", "You need to revert #11 first to take this out.",
            // Some of it is taken out, or it may be said of what is done all the same.
            "This does not fully revert #11.", "This doesn't completely undo #11.", "We should not have to revert #11.",
            "It is safe.\nTo revert #11 is all that this does.",
        ];
        for body in blocks {
            assert!(undoes("Limit the body", body), "{body}");
            assert!(undoes("Limit the body", &format!("The body has no limit.\n\n{body}\n\nSigned-off-by: Someone <someone@example.com>")), "{body}");
            assert!(body.contains('\n') || undoes(body, ""), "{body}");
        }
        let not = [
            "This does not revert #11", "This doesn't undo #11", "This never reverts #11", "This no longer reverts #11", "It is not meant to undo #11", "It does not\nrevert #11.", "We have not reverted #11.", "There is no need to revert #11.", "Instead of undoing #11, limit it.",
            "If #11 is reverted, this has to go too.", "Once #11 is reverted, this can be too.", "This has to go when PR #11 is reverted.", "This has to go when pull request #11 is reverted.", "This does not revert pull request #11.", "Reverts pull request #12 (see #11)", "Reverts the pull of #11", "Follow-up to pull request #11", "Pull request #11 was rolled back", "#11 was rolled back", "#11 has been reverted", "Keep this unless #11 is reverted.", "Keep it until #12 or #11 is reverted.", "It was slow before #11 was reverted.",
            "It is not necessary to revert #11.", "It isn't necessary to undo #11.", "Reverts #12,which broke #11", "Reverts #12,#13 (see #11)", "The rollback of #12 broke #11",
            "Reverts:\n- #12\nSee:\n- #11", "Reverts:\n- #12\n\nSee:\n\n- #11", "Reverts:\n- #12\nSee also\n- #11", "Reverts:\n- #12\nsee:\n- #11", "Reverts the following:\n- #12\n\n## See\n- #11", "  Reverts:\n  - #12\n  See:\n  - #11",
            "#12 was reverted\n#11 stays", "#12 is reverted\n- #11 is not", "Reverts the following change of #11.", "Reverts commits of #11", "This lands the reverted #11 again.", "Reverts PRs", "Reverts the following:",
        ];
        for body in not {
            assert!(!undoes("Limit the body", body), "{body}");
            assert!(!undoes("Limit the body", &format!("The body has no limit.\n\n{body}\n\nSigned-off-by: Someone <someone@example.com>")), "{body}");
            assert!(body.contains('\n') || !undoes(body, ""), "{body}");
        }
    }

    #[test]
    fn anything_else_undoes_nothing() {
        let not = [
            // Another, or one of another repository.
            "Reverts #12 (see #11)", "Reverts #12", "Reverts #12, which broke #11", "Reverts #12 and fixes #11", "Reverts other/fixes#11", "Reverts acme/widget#11", "Reverts widget-fixes#11", "Reverts fixes#11",
            "Reverts https://forge.example/other/fixes/pull/11", "Reverts https://forge.example/acme/widget-fixes/issues/11", "Reverts #110", "Reverts #11's limit", "Reverts #20", "Reverts GHSA-bbbb-bbbb-bbbb.",
            "Reverts GHSA-cccc-cccc-cccc, see GHSA-aaaa-aaaa-aaaa", "This reverts commit 9999999999999999999999999999999999999999.", "This reverts:\n- #12 (see #11)\n- #13\n\n#11 stays.", "Revert \"Something else\"",
            // A title that has the other's in it, or is in it.
            "Revert \"Check the length of a header in the reader\"", "Revert \"Do not check the length of a header\"", "Revert \"Check the length\"", "Revert \"Revert \"Check the length of a header\"\"", "Revert check the length of a header",
            "Reapply \"Check the length of a header\"", "Revert \"Follow up to \"Check the length of a header\" again\"",
            // It is said not to.
            "This does not revert #11", "This doesn't revert #11.", "This doesn’t undo #11", "It must not be used to revert #11.", "Never revert #11", "This cannot roll back #11.", "Rather than revert #11, check it twice.",
            "Check it twice instead of reverting #11.", "Without reverting #11, the limit is lower.",
            // Other words, or others in between.
            "#11 is removed.", "Remove the limit that #11 added.", "Removes #11", "Drops #11", "Disables #11", "Takes #11 out.", "Reverts the change in #11.", "Reverts part of #11", "Partial revert of #11", "Rollback of #11",
            "#11 can be reverted.", "The limit of #11, was reverted.", "#11 was not reverted", "Undo the limit (#11)", "Reverts, with regret, #11.", "This change is easy to revert\n\n- #11 is not",
            "Reverts the previous commit.", "This reverts the fix.", "Reverted.", "Revert", "Undo.", "Roll back the mutations when the check is denied.", "It reverts to the old limit.", "Undo the encoding of the path, then sign.",
            "Restores the limit from before #11.", "Fixes #11", "Backport of #11 to release/v1.2.", "Fixes: 1111111111 (\"Check the length of a header\")", "",
            // The next fix of the same thing.
            "Follow-up to #11, which removed the old reader.", "Follow-up to GHSA-aaaa-aaaa-aaaa, which can be reverted by the guard `widget.length`.", "This goes with \"Check the length of a header\" and removes the old path.",
            "#11 checks one header. This checks all, and removes the limit that #11 added.", "Completes the fix in #11: the guard that reverts it now covers trailers too.",
            "After #11 a trailer could still be too long. The old behaviour can be temporarily reverted by setting `widget.length` to false.", "As in #11, the guard undoes the check when it is off.",
            "See #11. If this is slow, revert by setting the guard to false.", "The check of #11 (1111111111) was dropped when the reader was reset. Keep it.", "Second part of GHSA-aaaa-aaaa-aaaa.\n\nThe first, #11, disabled the old reader. This one deletes it.",
            "Like #11, this can be rolled back with the guard.", "The test of #11 fails without this, as the state was reverted too early.",
        ];
        for body in not {
            assert!(!undoes("Limit the body", body), "{body}");
            assert!(!undoes("Limit the body", &format!("The body has no limit.\n\n{body}\n\nSigned-off-by: Someone <someone@example.com>")), "{body}");
            assert!(body.contains('\n') || !undoes(body, ""), "{body}");
        }
    }

    #[test]
    fn what_shows_it_is_quoted_once_and_cut() {
        let said = |body: &str| both(&commits(&[("Fix", ""), ("Other", body)]), &[vec![11], Vec::new()], "acme/widget").pop().unwrap().said;
        assert_eq!(said("Why.\n\nThis reverts:\n- #12\n- #11 and more\n\nAlso reverts #11."), ["This reverts: #12 #11"]);
        assert_eq!(said(&format!("{} reverts #11", "very".repeat(40)))[0].chars().count(), 101);
    }
}
