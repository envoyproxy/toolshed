//! `security check-public <dir>`: whether a directory can be published, as far as the security
//! plugin's files go. Run it on what is about to be uploaded to a public place, before it is.
//!
//! It looks at every file in the directory and all those under it, and at what is linked to from
//! there. Everything at any depth under a directory named `security`, in any case, is the
//! plugin's. Of that, only `advisories.json` can be public, and only if it is byte for byte what
//! `security advisories` writes without `--unpublished`. Every other file, whatever it is called,
//! fails if it is marked as unpublished, or names a kind of thing of this plugin that has a
//! label, as that names an advisory.
//!
//! If there is none of the plugin's data and no `labels.json`, it fails, as it was most likely
//! given the wrong directory, unless it is given `--allow-none`.
//!
//! What is JSON is read for its keys and values, so a text in it can mention the mark, as a title
//! that says `unpublished: true` does. But each text and key in it, once decoded, fails if it has
//! exactly what the commands write, `"unpublished":true` or `"kind":"security/` with no spaces:
//! then it has some of a file of theirs, as a log that is in a report can. Anything else is
//! searched as text, and fails if it so much as quotes the mark.
//!
//! It says which files fail and why, and never what is in them. It cannot see into archives or
//! compressed files, or text in another encoding, such as UTF-16, and what is written in a field
//! that can be public is not judged. Each file is read whole into memory.

use crate::{ADVISORY, Advisories, cli, plain};
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use std::collections::BTreeSet;
use std::fmt::Formatter;
use std::path::{Path, PathBuf};

/// A directory to look in: how it was reached, what it is, and whether it is the plugin's.
struct Left {
    shown: PathBuf,
    real: PathBuf,
    ours: bool,
}

/// Checks the directory. Returns how many files were checked, or which fail. `allow_none` is
/// whether there may be nothing of the plugin's.
pub fn check(dir: &Path, allow_none: bool) -> Result<String, String> {
    let top = std::fs::canonicalize(dir).ok().filter(|top| top.is_dir()).ok_or_else(|| format!("{} is not a directory that can be read", dir.display()))?;
    let ours = [dir, &top].iter().any(|dir| dir.file_name().is_some_and(is_ours));
    let (mut left, mut seen) = (vec![Left { shown: dir.to_path_buf(), real: top.clone(), ours }], BTreeSet::new());
    let (mut files, mut expected, mut problems) = (BTreeSet::new(), BTreeSet::new(), Vec::new());
    while let Some(Left { shown, real, ours }) = left.pop() {
        // A directory can have more than one name, by links to it. It is looked at once as the
        // plugin's and once as not, so that what it is does not depend on which is found first.
        // This also ends a link from a directory to one it is in.
        if !seen.insert((real.clone(), ours)) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&real).and_then(|entries| entries.collect::<Result<Vec<_>, _>>()) else {
            problems.push((shown, "cannot be read"));
            continue;
        };
        for entry in entries {
            let (name, path) = (entry.file_name(), shown.join(entry.file_name()));
            // A link that leads nowhere fails, as what it would be published as is not known.
            let Ok(real) = std::fs::canonicalize(entry.path()) else {
                problems.push((path, "cannot be read"));
                continue;
            };
            // Where a link leads to counts as well: below the top directory, or anywhere.
            let within = real.strip_prefix(&top).unwrap_or(&real);
            if real.is_dir() {
                let ours = ours || is_ours(&name) || within.iter().any(is_ours);
                left.push(Left { shown: path, real, ours });
                continue;
            }
            let ours = ours || within.parent().is_some_and(|dirs| dirs.iter().any(is_ours));
            if ours || name == "labels.json" {
                expected.insert(real.clone());
            }
            if let Err(why) = file(&name.to_string_lossy(), &real, ours) {
                problems.push((path, why));
            }
            files.insert(real);
        }
    }
    if !problems.is_empty() {
        problems.sort();
        let said: Vec<String> = problems.iter().map(|(path, why)| format!("{} {why}", plain(Some(&path.to_string_lossy()), 300))).collect();
        return Err(format!("not to be published: {}", said.join("; ")));
    }
    if expected.is_empty() && !allow_none {
        return Err(format!("{} has no data of the security plugin and no labels.json, so nothing was checked: give the directory that has the site's data, or --allow-none if there is to be none", dir.display()));
    }
    Ok(format!("{} files looked at, {} of them of the security plugin or labels: none is marked as unpublished or labels an advisory\n", files.len(), expected.len()))
}

/// Whether a directory of this name is the plugin's.
fn is_ours(name: &std::ffi::OsStr) -> bool {
    name.eq_ignore_ascii_case("security")
}

/// Whether a file can be published.
fn file(name: &str, path: &Path, ours: bool) -> Result<(), &'static str> {
    // Reading what is not a file, such as a pipe, might never end.
    if !path.is_file() {
        return Err("is not a file");
    }
    let text = std::fs::read(path).map_err(|_| "cannot be read")?;
    // JSON is read for what it says. Anything else is searched as text.
    let says = match serde_json::from_slice::<Says>(&text) {
        Ok(says) => says,
        Err(_) => Says::of_text(&text),
    };
    if says.unpublished {
        return Err("is marked as unpublished");
    }
    if says.labelled {
        return Err("has labels of advisories");
    }
    if ours { advisories(name, &text) } else { Ok(()) }
}

/// A file of the plugin's data: just what `security advisories` writes of those published.
fn advisories(name: &str, text: &[u8]) -> Result<(), &'static str> {
    if name != "advisories.json" {
        return Err("is not one that can be public, whatever it says");
    }
    let given: Advisories = serde_json::from_slice(text).map_err(|_| "is not a file of advisories")?;
    let other = "is not just what `security advisories` writes of published advisories";
    if given.unpublished || !given.unreadable.is_empty() || !given.advisories.iter().all(|advisory| advisory.public()) {
        return Err(other);
    }
    // Written again from what is public of it, it must be the same, to the byte: the parser
    // passes over a field that it does not know.
    let public = Advisories { advisories: given.advisories.into_iter().map(|advisory| advisory.public_part()).collect(), ..given };
    if cli::written(&public).is_ok_and(|public| public.as_bytes() == text) { Ok(()) } else { Err(other) }
}

/// What a file says that cannot be public.
#[derive(Default)]
struct Says {
    /// That it, or any part of it, is unpublished.
    unpublished: bool,
    /// A kind of thing of the plugin, as a label has it.
    labelled: bool,
    /// The text it is, or `true`, if it is just that: what a key is looked at for.
    just: String,
}

impl Says {
    /// What a text that is not JSON says, wherever in it, as YAML or as JSON that is cut short
    /// or is in something else.
    fn of_text(text: &[u8]) -> Says {
        // In lower case and without backslashes, so that what is escaped in a string is found.
        let bare: Vec<u8> = text.iter().filter(|b| **b != b'\\').map(u8::to_ascii_lowercase).collect();
        // A wasm file is of the site, or of a plugin, and has the kind in its code.
        let named = !text.starts_with(b"\0asm") && find(&bare, ADVISORY.as_bytes()).next().is_some();
        Says { unpublished: keyed(&bare, "unpublished", "true"), labelled: named || keyed(&bare, "kind", KIND), just: String::new() }
    }

    /// What a string in some JSON says, a key or a value: that it has the marks just as the
    /// commands write them, and, if it is itself a JSON object or list, what that says.
    fn of_string(text: &str) -> Says {
        let mut says = Says { unpublished: text.contains(WRITTEN.0), labelled: text.contains(WRITTEN.1), just: text.to_ascii_lowercase() };
        if text.trim_start().starts_with(['{', '['])
            && let Ok(within) = serde_json::from_str::<Says>(text)
        {
            says.add(&within);
        }
        says
    }

    /// Adds what a part of it says.
    fn add(&mut self, part: &Says) {
        self.unpublished |= part.unpublished;
        self.labelled |= part.labelled;
    }
}

/// What the kinds of the plugin start with.
const KIND: &str = "security/";

/// The marks just as the commands write them (`cli::written`).
const WRITTEN: (&str, &str) = ("\"unpublished\":true", "\"kind\":\"security/");

/// Read from the whole of some JSON, each key as it comes, so that one that is given twice is
/// seen both times. A string that is itself a JSON object or list is read as well.
impl<'de> Deserialize<'de> for Says {
    fn deserialize<D: Deserializer<'de>>(json: D) -> Result<Says, D::Error> {
        json.deserialize_any(Reader)
    }
}

struct Reader;

impl<'de> Visitor<'de> for Reader {
    type Value = Says;

    fn expecting(&self, to: &mut Formatter) -> std::fmt::Result {
        to.write_str("JSON")
    }

    fn visit_unit<E>(self) -> Result<Says, E> {
        Ok(Says::default())
    }

    fn visit_bool<E>(self, is: bool) -> Result<Says, E> {
        Ok(Says { just: is.to_string(), ..Says::default() })
    }

    fn visit_i64<E>(self, _: i64) -> Result<Says, E> {
        Ok(Says::default())
    }

    fn visit_u64<E>(self, _: u64) -> Result<Says, E> {
        Ok(Says::default())
    }

    fn visit_f64<E>(self, _: f64) -> Result<Says, E> {
        Ok(Says::default())
    }

    fn visit_str<E>(self, text: &str) -> Result<Says, E> {
        Ok(Says::of_string(text))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Says, A::Error> {
        let mut says = Says::default();
        while let Some(part) = list.next_element::<Says>()? {
            says.add(&part);
        }
        Ok(says)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut object: A) -> Result<Says, A::Error> {
        let mut says = Says::default();
        while let Some((key, value)) = object.next_entry::<String, Says>()? {
            says.add(&value);
            says.add(&Says::of_string(&key));
            says.unpublished |= key.eq_ignore_ascii_case("unpublished") && value.just == "true";
            says.labelled |= key.eq_ignore_ascii_case("kind") && value.just.starts_with(KIND);
        }
        Ok(says)
    }
}

/// Where a text has some other one.
fn find<'a>(text: &'a [u8], what: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    text.windows(what.len()).enumerate().filter(move |(_, window)| *window == what).map(|(at, _)| at)
}

/// Whether a text has a key with a value that starts so, as JSON or YAML writes it.
fn keyed(text: &[u8], key: &str, value: &str) -> bool {
    let quoted = |text: &[u8]| text.iter().take_while(|b| b.is_ascii_whitespace() || matches!(b, b'"' | b'\'')).count();
    find(text, key.as_bytes()).any(|at| {
        let rest = &text[at + key.len()..];
        let Some(rest) = rest[quoted(rest)..].strip_prefix(b":") else { return false };
        rest[quoted(rest)..].starts_with(value.as_bytes())
    })
}

#[cfg(test)]
mod tests {
    use crate::cli::run;
    use crate::tests::{FORGE, given};
    use serde_json::json;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};

    const LABELS: &str = r#"{"schema": 1, "labels": [], "given": [{"kind": "tasks/task", "id": "T-1", "label": "ok"}]}"#;
    const LABELLED: &str = r#"{"given": [{"kind": "security/advisory", "id": "GHSA-abcd-1234-wxyz", "label": "ok"}]}"#;

    /// A directory of its own for a test, removed after it.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("crusti-check-public-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("site")).unwrap();
            Dir(dir)
        }

        fn at(&self, name: &str) -> PathBuf {
            self.0.join("site").join(name)
        }

        fn put(&self, name: &str, text: impl AsRef<[u8]>) {
            std::fs::create_dir_all(self.at(name).parent().unwrap()).unwrap();
            std::fs::write(self.at(name), text).unwrap();
        }

        fn check(&self) -> Result<String, String> {
            check(&self.0.join("site"), &[])
        }

        /// Fails if a file does not fail the check, alone and for this, or if what is in it is
        /// said. Leaves the directory without it.
        fn fails(&self, name: &str, text: impl AsRef<[u8]>, why: &str) {
            self.put(name, text);
            let problem = self.check().expect_err(name);
            assert!(problem.contains(&format!("{name} {why}")) && !problem.contains("SECRET") && !problem.contains("GHSA"), "{name}: {problem}");
            std::fs::remove_file(self.at(name)).unwrap();
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn check(dir: &Path, more: &[&str]) -> Result<String, String> {
        let args: Vec<String> = [&["check-public", dir.to_str().unwrap()], more].concat().iter().map(|arg| arg.to_string()).collect();
        run(&args, "".as_bytes(), "now")
    }

    /// What `security advisories` writes of a published advisory.
    fn advisories(more: &[&str]) -> String {
        let mut published = given();
        (published["state"], published["published_at"]) = (json!("published"), json!("2099-02-01T00:00:00Z"));
        let args: Vec<String> = [&["advisories", "--repo", "acme/widget", "--forge", FORGE], more].concat().iter().map(|arg| arg.to_string()).collect();
        run(&args, published.to_string().as_bytes(), "now").unwrap()
    }

    #[test]
    fn only_the_public_advisories_as_they_are_written_pass() {
        let dir = Dir::new("written");
        dir.put("labels.json", LABELS);
        dir.put("security/advisories.json", advisories(&[]));
        let said = dir.check().unwrap();
        assert!(said.starts_with("2 files looked at, 2 of them"), "{said}");
        let (public, marked) = (advisories(&[]), advisories(&["--unpublished"]));
        let just = "is not just what";
        for (text, why) in [
            (marked.clone(), "is marked as unpublished"),
            (marked.replace("\"unpublished\":true", "\"unpublished\":false"), just),
            (public.replace("\"described\":true", "\"described\":true,\"description\":\"SECRET\""), just),
            // A field given twice.
            (public.replace("\"summary\":", "\"summary\":\"SECRET\",\"summary\":"), "is not a file of advisories"),
            (public.replace("\"advisories\":", "\"advisories\":[{\"summary\":\"SECRET\"}],\"advisories\":"), "is not a file of advisories"),
            // Not as it is written, so not known to be what the command wrote.
            (public.replace(",\"repo\"", ", \"repo\""), just),
            // A draft, with only what may be shown of those published.
            (public.replace("\"state\":\"published\"", "\"state\":\"draft\""), just),
            (public.replace("\"published\":\"2099-02-01T00:00:00Z\"", "\"published\":null"), just),
            (public.replace("\"unreadable\":[]", "\"unreadable\":[\"GHSA-abcd-1234-wxyz\"]"), just),
            ("SECRET".to_string(), "is not a file of advisories"),
            (String::new(), "is not a file of advisories"),
        ] {
            assert_ne!(text, public);
            dir.fails("security/advisories.json", text, why);
        }
    }

    #[test]
    fn everything_under_the_plugins_directory_is_its_own() {
        let dir = Dir::new("own");
        dir.put("labels.json", LABELS);
        for name in ["security/linked.json", "security/releases.json", "security/branches.json", "security/patches.json", "security/other.json", "security/advisories.json.new", "security/a/b/other.json", "Security/other.json", "x/SECURITY/y/index.html"] {
            dir.fails(name, r#"{"unpublished": false}"#, "is not one that can be public");
        }
        dir.put("a/Security/b/advisories.json", advisories(&[]));
        assert!(dir.check().is_ok());
        // Given the plugin's own directory.
        dir.put("security/linked.json", "{}");
        assert!(check(&dir.at("security"), &[]).unwrap_err().contains("linked.json is not one that can be public"));
    }

    #[test]
    fn whatever_it_is_called_what_is_marked_or_labels_an_advisory_fails() {
        let dir = Dir::new("marked");
        dir.put("labels.json", LABELS);
        let marked = advisories(&["--unpublished"]);
        for name in ["advisories.json", "old-security/advisories.json", "advisories.json.bak", "data/x", "plugin.wasm"] {
            dir.fails(name, &marked, "is marked as unpublished");
        }
        // Cut short, spaced, escaped, in a string, in YAML, and in what is wasm.
        for text in [&marked[..marked.len() / 2], "{\"Unpublished\" :\n true}", r#"{"\u0075npublished": true}"#, r#"{"file": "{\"unpublished\": true}"}"#, "unpublished: true\n", "\0asm\"unpublished\":true"] {
            dir.fails("x", text, "is marked as unpublished");
        }
        let labels = "has labels of advisories";
        for name in ["labels.json", "Labels.json", "labels-old.json", "labels.json.bak"] {
            dir.fails(name, LABELLED, labels);
            dir.put("labels.json", LABELS);
        }
        // Any kind of the plugin, the first of two that are given, escaped, in YAML and in wasm.
        for text in [r#"{"given": [{"kind": "security/advisories"}]}"#, r#"{"given": [{"kind": "security/x"}], "given": []}"#, r#"{"kind": "security\/advisory"}"#, r#"{"k\u0069nd": "security/advisory"}"#, "- kind: security/advisory\n", "\0asm\"kind\":\"security/advisory\""] {
            dir.fails("x", text, labels);
        }
        for text in ["- kind: &of security/advisory\n", "security/advisory,GHSA-abcd-1234-wxyz\n", "Kind: Security/Other\n", r#"file: "{\"kind\": \"security\/other\"}""#] {
            dir.fails("x", text, labels);
        }
        for text in ["Unpublished: True\n", r#"file: "{\"unpublished\": true}""#] {
            dir.fails("x", text, "is marked as unpublished");
        }
        // What a site has of its own passes: a plugin's code, the path of a public file, and a
        // label that can be put on an advisory but is on none.
        dir.put("plugin.wasm", "\0asm security/advisory security/advisories unpublished");
        dir.put("manifest.json", r#"{"files": {"security/advisories.json": "x"}}"#);
        dir.put("labels.json", r#"{"labels": [{"name": "ok", "on": ["security/advisory"]}], "given": []}"#);
        assert!(dir.check().is_ok(), "{:?}", dir.check());
    }

    #[test]
    fn json_is_read_for_its_keys_and_not_its_texts() {
        let dir = Dir::new("json");
        dir.put("labels.json", LABELS);
        for text in [
            r#"{"commits": [{"title": "Say unpublished: true in the docs"}, {"title": "\"unpublished\": true, \"kind\": \"security/advisory\""}]}"#,
            r#"["unpublished", true, "kind", "security/advisory", {"unpublished": false}, {"unpublished": null}, {"unpublished": 1}, {"unpublished": [true]}]"#,
            r#"{"kind": "insecurity/advisory", "on": "security/advisory", "security/advisory": -1.5}"#,
            r#""unpublished: true""#,
        ] {
            dir.put("report.json", text);
            assert!(dir.check().is_ok(), "{text}: {:?}", dir.check());
        }
        // At any depth, given twice, in either order, and in JSON that is in a string.
        for text in [
            r#"[0, {"a": [{"b": {"unpublished": true}}]}]"#,
            r#"{"unpublished": true, "unpublished": false}"#,
            r#"{"unpublished": false, "unpublished": true}"#,
            r#"{"a": {"unpublished": true}, "a": {}}"#,
            r#"{"unpublished": "True"}"#,
            r#"{"a": " [{\"unpublished\": true}]"}"#,
        ] {
            dir.fails("report.json", text, "is marked as unpublished");
        }
        for text in [r#"{"a": [{"kind": "security/x", "kind": "tasks/task"}]}"#, r#"{"a": [{"Kind": "Security/advisory"}]}"#, r#"{"a": "{\"kind\": \"security/advisory\"}"}"#] {
            dir.fails("report.json", text, "has labels of advisories");
        }
        // What is not JSON all through is text, and one that quotes the mark fails.
        for text in ["{\"a\": 1}\n{\"unpublished\": true}\n", "{\"unpublished\": true} x", "Such a file says `unpublished: true`."] {
            dir.fails("report.json", text, "is marked as unpublished");
        }
        let deep = format!("{}{{\"unpublished\": true}}{}", "[".repeat(500), "]".repeat(500));
        dir.fails("report.json", deep, "is marked as unpublished");
    }

    #[test]
    fn what_the_commands_write_is_found_in_a_text_in_json() {
        let dir = Dir::new("within");
        dir.put("labels.json", LABELS);
        // A report with a log of what a command wrote, whole, cut short, or in JSON in that.
        let made = advisories(&["--unpublished"]);
        let log = format!("2099-01-01T00:00:00Z + cat advisories.json\n{made}done\n");
        let cut = format!("...{}", &made[made.find("\"unpublished\"").unwrap()..][..30]);
        for log in [log.clone(), cut, json!({"log": log}).to_string()] {
            dir.fails("report.json", json!({"jobs": [{"name": "data", "log": log}]}).to_string(), "is marked as unpublished");
            dir.fails("report.json", json!({"jobs": {&log: 1}}).to_string(), "is marked as unpublished");
        }
        let given = format!("wrote {LABELLED}").replace("\": ", "\":");
        dir.fails("report.json", json!({"log": &given}).to_string(), "has labels of advisories");
        dir.fails("report.json", json!({&given: null}).to_string(), "has labels of advisories");
        // A text that only speaks of it passes.
        for text in ["Set unpublished: true in the config", "Write \"unpublished\": true to the file", "\"unpublished\":false", "\"kind\": \"security/advisory\""] {
            dir.put("report.json", json!({"commits": [{"title": text, text: 1}]}).to_string());
            assert!(dir.check().is_ok(), "{text}: {:?}", dir.check());
        }
    }

    #[test]
    fn links_are_followed_and_every_name_counts() {
        // Which of two names is found first depends on the file system, so each is tried as
        // both, with names on either side of it.
        for other in ["a", "data", "old", "x1", "zzzz"] {
            let dir = Dir::new(&format!("names-{other}"));
            dir.put("../outside/linked.json", "{}");
            for name in [other, "security"] {
                symlink("../outside", dir.at(name)).unwrap();
            }
            let problem = dir.check().unwrap_err();
            assert!(problem.contains("security/linked.json is not one that can be public"), "{other}: {problem}");
        }
        let dir = Dir::new("links");
        dir.put("labels.json", LABELS);
        // To what is marked, to what is the plugin's by its real name alone, and to nothing.
        dir.put("../outside/x.json", advisories(&["--unpublished"]));
        dir.put("../security/y/linked.json", "{}");
        for (to, name, why) in [("../../outside/x.json", "data/x.json", "data/x.json is marked"), ("../../security/y", "data/y", "data/y/linked.json is not one"), ("../../security/y/linked.json", "data/z.json", "data/z.json is not one"), ("nowhere", "data/w.json", "data/w.json cannot be read"), ("/dev/null", "data/v.json", "data/v.json is not a file")] {
            std::fs::create_dir_all(dir.at("data")).unwrap();
            symlink(to, dir.at(name)).unwrap();
            let problem = dir.check().unwrap_err();
            assert!(problem.contains(why), "{problem}");
            std::fs::remove_file(dir.at(name)).unwrap();
        }
        // A directory's own place counts for what it links to, and so does that of the one given.
        dir.put("plain/f.json", "{}");
        assert!(dir.check().is_ok());
        std::fs::create_dir_all(dir.at("security")).unwrap();
        symlink("../plain", dir.at("security/in")).unwrap();
        assert!(dir.check().unwrap_err().contains("security/in/f.json is not one"));
        std::fs::remove_file(dir.at("security/in")).unwrap();
        std::fs::remove_file(dir.at("../security/y/linked.json")).unwrap();
        symlink("../../site/plain/f.json", dir.at("../security/y/f.json")).unwrap();
        symlink("../../security/y", dir.at("data/y")).unwrap();
        assert!(dir.check().unwrap_err().contains("data/y/f.json is not one"));
        std::fs::remove_file(dir.at("data/y")).unwrap();
        symlink("security", dir.at("../named")).unwrap();
        dir.put("../security/linked.json", "{}");
        assert!(check(&dir.at("../named"), &[]).unwrap_err().contains("linked.json is not one"));
        // A link to a directory it is in ends.
        symlink("..", dir.at("data/up")).unwrap();
        assert!(dir.check().is_ok());
    }

    #[test]
    fn nothing_to_check_fails_unless_it_is_said() {
        let dir = Dir::new("none");
        dir.put("index.html", "<p>");
        assert!(dir.check().unwrap_err().contains("nothing was checked"));
        assert!(check(&dir.0.join("site"), &["--allow-none"]).unwrap().starts_with("1 files looked at, 0 of them"));
        // It allows nothing else.
        dir.put("x.json", r#"{"unpublished": true}"#);
        assert!(check(&dir.0.join("site"), &["--allow-none"]).unwrap_err().contains("is marked as unpublished"));
        assert!(check(&dir.at("nowhere"), &["--allow-none"]).unwrap_err().contains("is not a directory"));
        assert!(check(&dir.0, &["--other"]).unwrap_err().starts_with("usage"));
    }
}
