//! Reading a checkout's bazel modules: each `MODULE.bazel` file's `module`, `bazel_dep` and
//! override calls, and the checkout's list of its dependencies.
//!
//! A `MODULE.bazel` file is Starlark. Only the calls are read, as far as they are written out:
//! an argument that is a string is taken, and any other, such as a name or an expression, is
//! taken as not given, but for `True`. A version kept in a variable is not followed: it is
//! shown as not known.

use super::{Bazel, Listed, Module, Pin, SCHEMA};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The calls of a module file that are read.
const CALLS: [&str; 6] = ["module", "bazel_dep", "single_version_override", "local_path_override", "git_override", "archive_override"];

/// The overrides that take a module from elsewhere than a registry, and what that is called
/// (`Pin::source`).
const SOURCES: [(&str, &str); 3] = [("local_path_override", "local"), ("git_override", "git"), ("archive_override", "archive")];

/// The file that lists the checkout's dependencies, from its top.
pub const LISTED: &str = "bazel/deps.yaml";

/// A call in a module file: what is called, and its arguments by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Call {
    pub called: String,
    pub args: Vec<(String, Value)>,
}

/// The value of an argument, as far as it is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Str(String),
    True,
    /// Anything else: a name, a number, a list, an expression.
    Other,
}

impl Call {
    /// The argument of this name, if it is given as a string.
    pub fn arg(&self, name: &str) -> Option<&str> {
        self.args.iter().find_map(|(named, value)| match value {
            Value::Str(value) if named == name => Some(value.as_str()),
            _ => None,
        })
    }

    /// Whether the argument of this name is given as `True`.
    pub fn is_true(&self, name: &str) -> bool {
        self.args.iter().any(|(named, value)| named == name && *value == Value::True)
    }
}

/// A piece of Starlark.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Name(String),
    Str(String),
    Punct(char),
    /// A number or anything else that is not one of the above.
    Other,
}

/// The tokens of Starlark text, without its comments.
fn tokens(text: &str) -> Vec<Token> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let char = chars[at];
        if char == '#' {
            while at < chars.len() && chars[at] != '\n' {
                at += 1;
            }
        } else if char.is_whitespace() || char == '\\' {
            at += 1;
        } else if char == '"' || char == '\'' {
            let (string, after) = string(&chars, at);
            tokens.push(Token::Str(string));
            at = after;
        } else if char.is_alphabetic() || char == '_' {
            let start = at;
            while at < chars.len() && (chars[at].is_alphanumeric() || chars[at] == '_') {
                at += 1;
            }
            // A raw or bytes string is a prefix and then a string.
            let name: String = chars[start..at].iter().collect();
            if at < chars.len() && (chars[at] == '"' || chars[at] == '\'') && matches!(name.as_str(), "r" | "b" | "rb" | "br") {
                let (string, after) = string(&chars, at);
                tokens.push(Token::Str(string));
                at = after;
            } else {
                tokens.push(Token::Name(name));
            }
        } else if "()[]{},=.".contains(char) {
            tokens.push(Token::Punct(char));
            at += 1;
        } else {
            // Anything else, such as a number or an operator, up to what starts another token.
            at += 1;
            while at < chars.len() && !chars[at].is_whitespace() && !chars[at].is_alphabetic() && chars[at] != '_' && !"()[]{},=.#\"'\\".contains(chars[at]) {
                at += 1;
            }
            tokens.push(Token::Other);
        }
    }
    tokens
}

/// The string that starts at `at`, which is its quote, and where it ends. Escapes are kept as
/// their character, as no version or name has one. A string that is not closed runs to the end.
fn string(chars: &[char], at: usize) -> (String, usize) {
    let quote = chars[at];
    let triple = chars.get(at + 1) == Some(&quote) && chars.get(at + 2) == Some(&quote);
    let mut at = at + if triple { 3 } else { 1 };
    let mut string = String::new();
    while at < chars.len() {
        let char = chars[at];
        if char == '\\' {
            if let Some(&next) = chars.get(at + 1) {
                string.push(next);
            }
            at += 2;
            continue;
        }
        if char == quote && (!triple || (chars.get(at + 1) == Some(&quote) && chars.get(at + 2) == Some(&quote))) {
            return (string, at + if triple { 3 } else { 1 });
        }
        if char == '\n' && !triple {
            return (string, at);
        }
        string.push(char);
        at += 1;
    }
    (string, at)
}

/// The calls of `CALLS` in Starlark text, in order, with their arguments by name. A call that
/// is not closed is left out.
pub fn calls(text: &str) -> Vec<Call> {
    let tokens = tokens(text);
    let mut calls = Vec::new();
    let mut at = 0;
    while at + 1 < tokens.len() {
        let called = match (&tokens[at], &tokens[at + 1]) {
            (Token::Name(name), Token::Punct('(')) if CALLS.contains(&name.as_str()) && (at == 0 || tokens[at - 1] != Token::Punct('.')) => name.clone(),
            _ => {
                at += 1;
                continue;
            }
        };
        match arguments(&tokens, at + 2) {
            Some((args, after)) => {
                calls.push(Call { called, args });
                at = after;
            }
            None => break,
        }
    }
    calls
}

/// The arguments by name of a call whose arguments start at `at`, and where the call ends.
fn arguments(tokens: &[Token], mut at: usize) -> Option<(Vec<(String, Value)>, usize)> {
    let mut args = Vec::new();
    loop {
        // An argument: a name, `=` and a value, or a value alone, which is not taken.
        let named = match (tokens.get(at)?, tokens.get(at + 1)) {
            (Token::Punct(')'), _) => return Some((args, at + 1)),
            (Token::Name(name), Some(Token::Punct('='))) => {
                at += 2;
                Some(name.clone())
            }
            _ => None,
        };
        let start = at;
        let mut depth = 0usize;
        loop {
            match tokens.get(at)? {
                Token::Punct('(' | '[' | '{') => depth += 1,
                Token::Punct(')' | ']' | '}') if depth > 0 => depth -= 1,
                Token::Punct(',' | ')') if depth == 0 => break,
                _ => {}
            }
            at += 1;
        }
        if let Some(name) = named {
            let value = match &tokens[start..at] {
                [Token::Str(value)] => Value::Str(value.clone()),
                [Token::Name(name)] if name == "True" => Value::True,
                _ => Value::Other,
            };
            args.push((name, value));
        }
        if tokens[at] == Token::Punct(',') {
            at += 1;
        }
    }
}

/// What the list of dependencies has of each, as far as it is read. Anything else in it is
/// not read.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Entry {
    /// The module's name, where the list has it by another, such as its repository's.
    apparent_name: String,
    project_name: String,
    project_url: String,
    release_date: String,
    use_category: Vec<String>,
}

/// The modules of module files, each as its path and its text, with the list of
/// dependencies, if there is one, as its text.
///
/// The modules of the repository itself, as the files name them (`module`), and those an
/// override takes from a path, git or an archive, are from no registry, so they have no version
/// that counts (`Pin::source`). The list of dependencies has each by its module's name, or by
/// another name with the module's as its `apparent_name`.
pub fn modules(files: &[(String, String)], listed: Option<&str>) -> Result<Vec<Module>, String> {
    let entries: BTreeMap<String, Entry> = match listed {
        Some(text) => serde_yaml::from_str(text).map_err(|problem| format!("{LISTED} could not be read: {problem}"))?,
        None => BTreeMap::new(),
    };
    let mut listed: BTreeMap<&str, &Entry> = entries.iter().map(|(name, entry)| (name.as_str(), entry)).collect();
    for entry in entries.values().filter(|entry| !entry.apparent_name.is_empty()) {
        listed.entry(entry.apparent_name.as_str()).or_insert(entry);
    }
    let read: Vec<(&String, Vec<Call>)> = files.iter().map(|(file, text)| (file, calls(text))).collect();
    let own: Vec<&str> = read.iter().flat_map(|(_, calls)| calls.iter().filter(|call| call.called == "module").filter_map(|call| call.arg("name"))).collect();
    let mut modules: BTreeMap<String, Module> = BTreeMap::new();
    for (file, calls) in &read {
        let mut pins: BTreeMap<String, Pin> = BTreeMap::new();
        let mut depended: Vec<String> = Vec::new();
        for call in calls {
            let named = match call.called.as_str() {
                "module" => continue,
                "bazel_dep" => "name",
                _ => "module_name",
            };
            let Some(name) = call.arg(named).filter(|name| !name.is_empty()) else { continue };
            let pin = pins.entry(name.to_string()).or_insert_with(|| Pin { file: (*file).clone(), ..Pin::default() });
            let version = call.arg("version").filter(|version| !version.is_empty()).map(String::from);
            match call.called.as_str() {
                // A module depended on more than once keeps the first version written as a
                // string, and is only for development if each is.
                "bazel_dep" => {
                    let first = !depended.iter().any(|already| already == name);
                    if pin.version.is_none() {
                        pin.version = version;
                    }
                    pin.dev = call.is_true("dev_dependency") && (first || pin.dev);
                    depended.push(name.to_string());
                }
                "single_version_override" => pin.overridden = version,
                called => pin.source = SOURCES.iter().find(|(of, _)| *of == called).map(|(_, source)| source.to_string()),
            }
        }
        for (name, mut pin) in pins {
            if pin.source.is_none() && own.contains(&name.as_str()) {
                pin.source = Some("local".into());
            }
            modules.entry(name.clone()).or_insert_with(|| Module { name, ..Module::default() }).pins.push(pin);
        }
    }
    for module in modules.values_mut() {
        module.listed = listed.get(module.name.as_str()).map(|entry| Listed {
            project: entry.project_name.clone(),
            url: entry.project_url.clone(),
            released: entry.release_date.clone(),
            categories: entry.use_category.clone(),
        });
    }
    Ok(modules.into_values().collect())
}

/// The module files of a checkout, by their paths from its top, root first, then in order.
/// Directories that bazel makes (`bazel-*`), hidden ones, and links are not looked in.
pub fn module_files(checkout: &Path) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    let mut directories = vec![PathBuf::new()];
    while let Some(directory) = directories.pop() {
        let entries = std::fs::read_dir(checkout.join(&directory)).map_err(|problem| format!("{} could not be read: {problem}", checkout.join(&directory).display()))?;
        for entry in entries {
            let entry = entry.map_err(|problem| format!("{} could not be read: {problem}", checkout.join(&directory).display()))?;
            let name = entry.file_name().to_string_lossy().to_string();
            let kind = entry.file_type().map_err(|problem| format!("{} could not be read: {problem}", entry.path().display()))?;
            if kind.is_dir() && !name.starts_with('.') && !name.starts_with("bazel-") {
                directories.push(directory.join(&name));
            } else if kind.is_file() && name == "MODULE.bazel" {
                found.push(directory.join(&name).to_string_lossy().to_string());
            }
        }
    }
    found.sort_by_key(|path| (path != "MODULE.bazel", path.clone()));
    Ok(found)
}

/// The bazel modules of a checkout, collected at `now`.
pub fn collect(checkout: &Path, now: &str) -> Result<Bazel, String> {
    let paths = module_files(checkout)?;
    if paths.is_empty() {
        return Err(format!("{} has no MODULE.bazel file", checkout.display()));
    }
    let read = |path: &str| std::fs::read_to_string(checkout.join(path)).map_err(|problem| format!("{path} could not be read: {problem}"));
    let files = paths.iter().map(|path| Ok((path.clone(), read(path)?))).collect::<Result<Vec<_>, String>>()?;
    let listed = checkout.join(LISTED).is_file().then(|| read(LISTED)).transpose()?;
    Ok(Bazel { schema: SCHEMA, collected: now.to_string(), files: paths, modules: modules(&files, listed.as_deref())? })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = r#"module(name = "proxy", version = "1.0.0-dev")

# The modules it needs.
bazel_dep(name = "abseil-cpp", version = "20260817.0")
bazel_dep(
    # Wrapped, with the name second.
    version = '1.84.0',
    name = "grpc",
    repo_name = "com_github_grpc_grpc",
)
bazel_dep(name = "rules_python", version = "1.6.0", dev_dependency = True)
bazel_dep(name = "zlib", version = ZLIB_VERSION)
bazel_dep(name = "boringssl", version = "0.20261208.0")
single_version_override(
    module_name = "boringssl",
    version = "0.20261208.0",
    patches = ["//bazel:boringssl.patch", "//bazel:more.patch"],
)
single_version_override(module_name = "grpc", version = "1.83.0")
"#;

    const MOBILE: &str = r#"bazel_dep(name = "abseil-cpp", version = "20260526.0")
bazel_dep(name = "proxy", version = "")
local_path_override(module_name = "proxy", path = "..")
ext.bazel_dep(name = "not-read", version = "9")
"#;

    const LISTED_TEXT: &str = r#"abseil-cpp:
  project_name: "Abseil"
  project_url: "https://abseil.io/"
  release_date: "2026-08-18"
  use_category:
  - dataplane_core
  - controlplane
  license: "Apache-2.0"
grpc:
  project_name: "gRPC"
  release_date: "2026-12-02"
"#;

    #[test]
    fn calls_are_read_however_they_are_written() {
        let calls = calls(ROOT);
        assert_eq!(calls.len(), 8);
        assert_eq!(calls[0].arg("name"), Some("proxy"));
        assert_eq!(calls[2], Call { called: "bazel_dep".into(), args: vec![("version".into(), Value::Str("1.84.0".into())), ("name".into(), Value::Str("grpc".into())), ("repo_name".into(), Value::Str("com_github_grpc_grpc".into()))] });
        // A version that is a name is not taken, nor is a list.
        assert_eq!(calls[4].arg("version"), None);
        assert_eq!(calls[4].args[1], ("version".into(), Value::Other));
        assert_eq!(calls[6].arg("patches"), None);
        assert!(calls[3].is_true("dev_dependency"));
    }

    #[test]
    fn comments_and_strings_do_not_make_calls() {
        let text = "# bazel_dep(name = \"commented\", version = \"1\")\nx = \"bazel_dep(name = 'quoted')\"\nbazel_dep(name = \"real\", version = \"2\")\n";
        assert_eq!(calls(text), vec![Call { called: "bazel_dep".into(), args: vec![("name".into(), Value::Str("real".into())), ("version".into(), Value::Str("2".into()))] }]);
    }

    #[test]
    fn what_is_neither_a_name_nor_a_string_does_not_hide_a_call() {
        let called = |text: &str| calls(text).into_iter().map(|call| call.arg("name").unwrap_or_default().to_string()).collect::<Vec<_>>();
        assert_eq!(called(";bazel_dep(name = \"a\");1+bazel_dep(name = \"b\")\n-bazel_dep(name = \"c\")"), ["a", "b", "c"]);
    }

    #[test]
    fn a_call_that_is_not_closed_is_left_out() {
        assert_eq!(calls("bazel_dep(name = \"a\", version = \"1\")\nbazel_dep(name = \"b\",\n"), vec![Call { called: "bazel_dep".into(), args: vec![("name".into(), Value::Str("a".into())), ("version".into(), Value::Str("1".into()))] }]);
    }

    #[test]
    fn modules_are_collected_from_each_file_with_what_is_listed() {
        let files = [("MODULE.bazel".to_string(), ROOT.to_string()), ("mobile/MODULE.bazel".to_string(), MOBILE.to_string())];
        let modules = modules(&files, Some(LISTED_TEXT)).unwrap();
        let names: Vec<&str> = modules.iter().map(|module| module.name.as_str()).collect();
        assert_eq!(names, ["abseil-cpp", "boringssl", "grpc", "proxy", "rules_python", "zlib"]);
        let abseil = &modules[0];
        assert_eq!(abseil.pins, [Pin { file: "MODULE.bazel".into(), version: Some("20260817.0".into()), ..Pin::default() }, Pin { file: "mobile/MODULE.bazel".into(), version: Some("20260526.0".into()), ..Pin::default() }]);
        assert_eq!(abseil.listed, Some(Listed { project: "Abseil".into(), url: "https://abseil.io/".into(), released: "2026-08-18".into(), categories: vec!["dataplane_core".into(), "controlplane".into()] }));
        assert_eq!(abseil.mismatch().as_deref(), Some("The files pin different versions: 20260817.0, 20260526.0."));
        let grpc = &modules[2];
        assert_eq!(grpc.pins[0].used(), Some("1.83.0"));
        assert_eq!(grpc.mismatch().as_deref(), Some("MODULE.bazel asks for 1.84.0 and overrides it with 1.83.0."));
        assert_eq!(modules[1].mismatch(), None);
        assert_eq!(modules[1].pins[0].overridden.as_deref(), Some("0.20261208.0"));
        // The repository's own module, from a path, has no version, and disagrees with nothing.
        assert_eq!(modules[3].pins[0].source.as_deref(), Some("local"));
        assert_eq!(modules[3].pinned(), ["local"]);
        assert_eq!(modules[3].mismatch(), None);
        assert!(modules[4].pins[0].dev);
        // A version in a variable is not known.
        assert_eq!(modules[5].pins[0], Pin { file: "MODULE.bazel".into(), ..Pin::default() });
        assert!(modules[5].pins[0].unknown());
        assert_eq!(modules[5].pinned(), ["?"]);
        assert_eq!(modules[5].listed, None);
    }

    #[test]
    fn a_module_from_a_path_or_git_disagrees_with_none() {
        let root = "module(name = \"proxy\")\nbazel_dep(name = \"api\", version = \"1.0\")\nbazel_dep(name = \"fmt\", version = \"12.2.1\")\ngit_override(module_name = \"fmt\", remote = \"https://example.com/fmt.git\", commit = \"abc\")\n";
        let api = "module(name = \"api\", version = \"2.0\")\n";
        let mobile = "bazel_dep(name = \"proxy\", version = \"9\")\nbazel_dep(name = \"api\", version = \"3.0\")\nbazel_dep(name = \"fmt\", version = \"11.0\")\n";
        let files = [("MODULE.bazel".to_string(), root.to_string()), ("api/MODULE.bazel".to_string(), api.to_string()), ("mobile/MODULE.bazel".to_string(), mobile.to_string())];
        let modules = modules(&files, None).unwrap();
        let (api, fmt, proxy) = (&modules[0], &modules[1], &modules[2]);
        // The repository's own modules are its own, whatever version a file asks for.
        assert_eq!((api.pinned(), api.mismatch()), (vec!["local".to_string()], None));
        assert_eq!((proxy.pinned(), proxy.mismatch()), (vec!["local".to_string()], None));
        // One file takes it from git, so only the other's version counts.
        assert_eq!(fmt.pins[0].source.as_deref(), Some("git"));
        assert_eq!((fmt.pinned(), fmt.mismatch()), (vec!["11.0".to_string(), "git".to_string()], None));
    }

    #[test]
    fn a_variable_version_is_shown_beside_those_known() {
        let files = [("MODULE.bazel".to_string(), "bazel_dep(name = \"zlib\", version = \"1.3\")\n".to_string()), ("mobile/MODULE.bazel".to_string(), "bazel_dep(name = \"zlib\", version = ZLIB)\n".to_string())];
        let modules = modules(&files, None).unwrap();
        assert_eq!(modules[0].pinned(), ["1.3", "?"]);
        assert_eq!(modules[0].versions(), ["1.3"]);
        assert_eq!(modules[0].mismatch(), None);
    }

    #[test]
    fn a_version_not_given_is_not_known_but_one_an_override_gives_is() {
        let text = "bazel_dep(name = \"jq\")\nsingle_version_override(module_name = \"re2\", version = \"2025.11.05\")\nsingle_version_override(module_name = \"pcre\", patches = [\"//:pcre.patch\"])\nbazel_dep(name = \"fmt\")\nsingle_version_override(module_name = \"fmt\", version = \"12.2.1\")\n";
        let modules = modules(&[("MODULE.bazel".to_string(), text.to_string())], None).unwrap();
        let pinned: Vec<(&str, Vec<String>)> = modules.iter().map(|module| (module.name.as_str(), module.pinned())).collect();
        assert_eq!(pinned, [("fmt", vec!["12.2.1".to_string()]), ("jq", vec!["?".to_string()]), ("pcre", vec!["?".to_string()]), ("re2", vec!["2025.11.05".to_string()])]);
    }

    #[test]
    fn a_module_depended_on_twice_keeps_the_first_version_written_as_a_string() {
        let text = "bazel_dep(name = \"fmt\", version = FMT)\nbazel_dep(name = \"fmt\", version = \"12.2.1\", dev_dependency = True)\nbazel_dep(name = \"fmt\", version = \"11.0\", dev_dependency = True)\nbazel_dep(name = \"zlib\", version = \"1.3\", dev_dependency = True)\nbazel_dep(name = \"zlib\", version = \"1.3\")\nbazel_dep(name = \"jq\", dev_dependency = True)\nbazel_dep(name = \"jq\", version = \"1.8\", dev_dependency = True)\n";
        let modules = modules(&[("MODULE.bazel".to_string(), text.to_string())], None).unwrap();
        let [fmt, jq, zlib] = modules.as_slice() else { panic!("{modules:?}") };
        // The first version written as a string, and not only for development, as one is not.
        assert_eq!(fmt.pins, [Pin { file: "MODULE.bazel".into(), version: Some("12.2.1".into()), ..Pin::default() }]);
        assert!(!zlib.pins[0].dev);
        assert_eq!(jq.pins, [Pin { file: "MODULE.bazel".into(), version: Some("1.8".into()), dev: true, ..Pin::default() }]);
    }

    #[test]
    fn the_list_has_some_modules_by_another_name() {
        // As Envoy's has them: by the repository's name, with the module's as `apparent_name`,
        // and some by the module's name with another as `apparent_name`.
        let listed = "abseil-cpp:\n  project_name: \"Abseil\"\n  apparent_name: abseil_cpp\nbenchmark:\n  project_name: \"Benchmark\"\n  apparent_name: google_benchmark\nboost:\n  project_name: \"Boost\"\n  apparent_name: boost.headers\nmsgpack-cxx:\n  project_name: \"msgpack\"\n  apparent_name: msgpack-c\nmsgpack-c:\n  project_name: \"msgpack for C\"\n";
        let text = "bazel_dep(name = \"abseil-cpp\", version = \"1\")\nbazel_dep(name = \"google_benchmark\", version = \"1\")\nbazel_dep(name = \"boost.headers\", version = \"1\")\nbazel_dep(name = \"msgpack-c\", version = \"1\")\nbazel_dep(name = \"abseil_cpp\", version = \"1\")\n";
        let modules = modules(&[("MODULE.bazel".to_string(), text.to_string())], Some(listed)).unwrap();
        let project = |name: &str| modules.iter().find(|module| module.name == name).and_then(|module| module.listed.as_ref()).map(|listed| listed.project.clone());
        assert_eq!(project("abseil-cpp").as_deref(), Some("Abseil"));
        assert_eq!(project("google_benchmark").as_deref(), Some("Benchmark"));
        assert_eq!(project("boost.headers").as_deref(), Some("Boost"));
        // A module the list has by its own name is not taken for another's.
        assert_eq!(project("msgpack-c").as_deref(), Some("msgpack for C"));
        assert_eq!(project("abseil_cpp").as_deref(), Some("Abseil"));
    }

    #[test]
    fn a_list_that_cannot_be_read_is_said() {
        let problem = modules(&[], Some("- not\n- a map\n")).unwrap_err();
        assert!(problem.starts_with("bazel/deps.yaml could not be read: "), "{problem}");
    }

    #[test]
    fn a_checkout_is_collected_from_its_module_files() {
        let checkout = std::env::temp_dir().join(format!("crusti-deps-{}", std::process::id()));
        let write = |path: &str, text: &str| {
            let path = checkout.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("MODULE.bazel", ROOT);
        write("mobile/MODULE.bazel", MOBILE);
        write("bazel/deps.yaml", LISTED_TEXT);
        // What bazel makes, and hidden directories, are not looked in.
        write("bazel-out/MODULE.bazel", "bazel_dep(name = \"made\", version = \"1\")");
        write(".cache/MODULE.bazel", "bazel_dep(name = \"hidden\", version = \"1\")");
        let collected = collect(&checkout, "2099-01-02T03:04:05Z");
        let empty = collect(&checkout.join("mobile/nothing"), "2099-01-02T03:04:05Z");
        std::fs::remove_dir_all(&checkout).unwrap();
        let collected = collected.unwrap();
        assert_eq!(collected.schema, SCHEMA);
        assert_eq!(collected.collected, "2099-01-02T03:04:05Z");
        assert_eq!(collected.files, ["MODULE.bazel", "mobile/MODULE.bazel"]);
        assert_eq!(collected.modules.len(), 6);
        assert_eq!(collected.modules[3].pinned(), ["local"]);
        assert!(empty.is_err());
    }
}
