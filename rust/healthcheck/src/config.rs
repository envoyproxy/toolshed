use crate::duration;
use crate::probe::Probe;
use crate::trust;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(1);
/// Longer than any health probe should wait, and short enough that a
/// deadline can always be computed from it.
const MAX_TIMEOUT: Duration = Duration::from_secs(3600);
/// More config than any image needs, and little enough to read at once.
const MAX_CONFIG: u64 = 1024 * 1024;
/// How far a chain of `check:` references may run. Evaluating one recurses.
const MAX_REFERENCES: usize = 64;

fn check_timeout(timeout: Duration, at: &str) -> Result<(), String> {
    if timeout.is_zero() || timeout > MAX_TIMEOUT {
        return Err(format!("{at}timeout must be more than 0 and at most 1h"));
    }
    Ok(())
}

/// Whether to require that the caller cannot modify the config file.
#[derive(Clone, Copy, PartialEq)]
pub enum Trust {
    Enforce,
    Skip,
}

#[derive(Debug)]
pub enum Node {
    All(Vec<Node>),
    /// At least `min` children pass.
    Any {
        min: usize,
        nodes: Vec<Node>,
    },
    Not(Box<Node>),
    Ref(String),
    Probe {
        probe: Box<Probe>,
        timeout: Duration,
    },
}

#[derive(Debug)]
pub struct Config {
    pub allow_remote: bool,
    pub checks: BTreeMap<String, Node>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    #[serde(default)]
    allow_remote: bool,
    #[serde(default, with = "duration::option")]
    timeout: Option<Duration>,
    #[serde(deserialize_with = "in_order")]
    checks: Vec<(String, RawNode)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNode {
    all: Option<Vec<RawNode>>,
    any: Option<Vec<RawNode>>,
    not: Option<Box<RawNode>>,
    check: Option<String>,
    process: Option<crate::probe::process::Process>,
    file: Option<crate::probe::file::File>,
    tcp: Option<crate::probe::tcp::Tcp>,
    unix: Option<crate::probe::unix::Unix>,
    http: Option<crate::probe::http::Http>,
    listening: Option<crate::probe::listening::Listening>,
    tls: Option<crate::probe::tls::Tls>,
    min: Option<usize>,
    #[serde(default, with = "duration::option")]
    timeout: Option<Duration>,
}

impl Config {
    pub fn load(path: &Path, trust: Trust) -> Result<Config, String> {
        let at = |e: String| format!("{}: {e}", path.display());
        let mut file = match trust {
            Trust::Enforce => trust::open(path),
            Trust::Skip => trust::open_file(path),
        }
        .map_err(at)?;
        let mut text = String::new();
        file.by_ref()
            .take(MAX_CONFIG + 1)
            .read_to_string(&mut text)
            .map_err(|e| at(e.to_string()))?;
        if text.len() as u64 > MAX_CONFIG {
            return Err(at("larger than 1MiB".to_string()));
        }
        Config::parse(&text).map_err(at)
    }

    pub fn parse(text: &str) -> Result<Config, String> {
        // Whatever file is named gets this far, and what is said about it
        // is shown to whoever named it. Until it is seen to be a config,
        // that is only where it stopped being YAML, never what it holds.
        // Counted first, and only then held: what is wrong with it
        // otherwise is for the reading below to say.
        let count = Count::default();
        let counted = serde::de::DeserializeSeed::deserialize(
            Counted(&count),
            serde_yaml::Deserializer::from_str(text),
        );
        if counted.is_err() && count.over() {
            return Err(TOO_MANY.to_string());
        }
        let document: serde_yaml::Value = serde_yaml::from_str(text).map_err(|e| {
            // Repeated keys are caught here: a map of checks would
            // otherwise quietly keep the last of them.
            let what = if e.to_string().contains("duplicate entry") {
                "a key is repeated"
            } else {
                "not valid YAML"
            };
            match e.location() {
                Some(at) => format!("{what}, at line {} column {}", at.line(), at.column()),
                None => what.to_string(),
            }
        })?;
        if !document
            .as_mapping()
            .is_some_and(|top| top.contains_key("checks"))
        {
            return Err("not a healthcheck config: no checks".to_string());
        }
        plain(&document)?;
        // Nor is what does not fit the shape of a config quoted: only
        // where it is.
        // (What kind of thing, serde says only in words that have the
        // file's own among them, which are not to be gone by.)
        let raw: RawConfig = serde_yaml::from_str(text).map_err(|e| {
            let what = "not as a config should be";
            match e.location() {
                Some(at) => format!("{what}, at line {} column {}", at.line(), at.column()),
                None => what.to_string(),
            }
        })?;
        let timeout = raw.timeout.unwrap_or(DEFAULT_TIMEOUT);
        check_timeout(timeout, "")?;
        // What is wrong with a check is said of it by its place, counting
        // from the first as written, and never by its name or by anything
        // it holds: the file may yet prove not to be a config at all.
        let mut checks = BTreeMap::new();
        let mut places = BTreeMap::new();
        for (index, (name, node)) in raw.checks.into_iter().enumerate() {
            let at = format!("check {}", index + 1);
            if name == "list" || name.starts_with('-') {
                return Err(format!(
                    "{at}: it cannot be named list, or begin with a dash"
                ));
            }
            let node = build(node, timeout, &at)?;
            places.insert(name.clone(), at);
            checks.insert(name, node);
        }
        let config = Config {
            allow_remote: raw.allow_remote,
            checks,
        };
        let mut resolved = BTreeMap::new();
        for (name, node) in &config.checks {
            if !resolved.contains_key(name.as_str()) {
                let at = &places[name];
                let mut stack = vec![name.as_str()];
                let depth = config.resolve(at, &places, node, &mut stack, &mut resolved)?;
                resolved.insert(name.as_str(), depth);
            }
        }
        Ok(config)
    }

    /// Check every `check:` reference resolves, none is cyclic, and no chain
    /// of them is too long to follow. Returns how many references deep
    /// `node` goes. A check is walked once: `resolved` holds the depth of
    /// those already known to be sound.
    fn resolve<'a>(
        &'a self,
        origin: &str,
        places: &BTreeMap<String, String>,
        node: &'a Node,
        stack: &mut Vec<&'a str>,
        resolved: &mut BTreeMap<&'a str, usize>,
    ) -> Result<usize, String> {
        match node {
            Node::All(nodes) | Node::Any { nodes, .. } => {
                let mut deepest = 0;
                for node in nodes {
                    deepest = deepest.max(self.resolve(origin, places, node, stack, resolved)?);
                }
                Ok(deepest)
            }
            Node::Not(inner) => self.resolve(origin, places, inner, stack, resolved),
            Node::Probe { .. } => Ok(0),
            Node::Ref(name) => {
                let target = self
                    .checks
                    .get(name)
                    .ok_or(format!("{origin}: it refers to a check that is not there"))?;
                if stack.contains(&name.as_str()) {
                    return Err(format!(
                        "{origin}: it refers to itself, directly or through others"
                    ));
                }
                let too_deep = || format!("{origin}: more than {MAX_REFERENCES} checks deep");
                let below = match resolved.get(name.as_str()) {
                    Some(depth) => *depth,
                    None => {
                        // This walk recurses too, so it stops here as well.
                        if stack.len() > MAX_REFERENCES {
                            return Err(too_deep());
                        }
                        stack.push(name);
                        // What is wrong beneath is wrong with the check
                        // it is found in, not the one that led there.
                        let depth = self.resolve(&places[name], places, target, stack, resolved)?;
                        stack.pop();
                        resolved.insert(name, depth);
                        depth
                    }
                };
                if below >= MAX_REFERENCES {
                    return Err(too_deep());
                }
                Ok(below + 1)
            }
        }
    }
}

/// Read a mapping as its entries in the order they are written.
fn in_order<'de, D, V>(deserializer: D) -> Result<Vec<(String, V)>, D::Error>
where
    D: serde::Deserializer<'de>,
    V: Deserialize<'de>,
{
    struct InOrder<V>(std::marker::PhantomData<V>);

    impl<'de, V: Deserialize<'de>> serde::de::Visitor<'de> for InOrder<V> {
        type Value = Vec<(String, V)>;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a mapping")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut entries = Vec::new();
            while let Some(entry) = map.next_entry()? {
                entries.push(entry);
            }
            Ok(entries)
        }
    }

    deserializer.deserialize_map(InOrder(std::marker::PhantomData))
}

/// Most values (keys, scalars, lists and maps, each counted wherever it is
/// used) that a config may come to.
const MAX_VALUES: usize = 100_000;
/// And most text among them, likewise counted at each use: no more than
/// the file itself may be.
const MAX_TEXT: usize = MAX_CONFIG as usize;

#[derive(Default)]
struct Count {
    values: std::cell::Cell<usize>,
    text: std::cell::Cell<usize>,
}

impl Count {
    fn over(&self) -> bool {
        self.values.get() > MAX_VALUES || self.text.get() > MAX_TEXT
    }
}

/// Counts the values of a document as they are read, keeping none of them,
/// and stops at more than `MAX_VALUES`, or more than `MAX_TEXT` in them. Each use of an anchor is all of
/// what it marks over again, so a small file can stand for one too large
/// to hold: that is found out here, before anything is made of it.
struct Counted<'a>(&'a Count);

impl<'de> serde::de::DeserializeSeed<'de> for Counted<'_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl Counted<'_> {
    fn one<E: serde::de::Error>(&self) -> Result<(), E> {
        self.text(0)
    }

    fn text<E: serde::de::Error>(&self, length: usize) -> Result<(), E> {
        self.0.values.set(self.0.values.get() + 1);
        self.0.text.set(self.0.text.get().saturating_add(length));
        if self.0.over() {
            return Err(E::custom(TOO_MANY));
        }
        Ok(())
    }
}

const TOO_MANY: &str = "more values than a config may have";

impl<'de> serde::de::Visitor<'de> for Counted<'_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("any value")
    }

    fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<(), E> {
        self.one()
    }

    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<(), E> {
        self.one()
    }

    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<(), E> {
        self.one()
    }

    fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<(), E> {
        self.one()
    }

    fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<(), E> {
        self.text(text.len())
    }

    fn visit_bytes<E: serde::de::Error>(self, bytes: &[u8]) -> Result<(), E> {
        self.text(bytes.len())
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<(), E> {
        self.one()
    }

    fn visit_none<E: serde::de::Error>(self) -> Result<(), E> {
        self.one()
    }

    fn visit_some<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        self.one()?;
        while seq.next_element_seed(Counted(self.0))?.is_some() {}
        Ok(())
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        self.one()?;
        while map.next_key_seed(Counted(self.0))?.is_some() {
            map.next_value_seed(Counted(self.0))?;
        }
        Ok(())
    }

    // A tagged value: counted for what it holds, and refused for its tag
    // once it is known not to be too much to look at.
    fn visit_enum<A: serde::de::EnumAccess<'de>>(self, data: A) -> Result<(), A::Error> {
        use serde::de::VariantAccess;
        self.one()?;
        let (_, variant) = data.variant::<serde::de::IgnoredAny>()?;
        variant.newtype_variant_seed(Counted(self.0))
    }
}

/// Check a document uses only what a config has a use for. A key that is
/// not text (`1`, `true`) would be read as the text of it, and so as the
/// same key as one that is (`"1"`): one of the two would be lost without a
/// word. A tag would be read past as if it were not there.
fn plain(value: &serde_yaml::Value) -> Result<(), String> {
    use serde_yaml::Value;
    match value {
        Value::Mapping(entries) => entries.iter().try_for_each(|(key, value)| {
            if !key.is_string() {
                return Err("keys must be text: quote those that are not".to_string());
            }
            plain(value)
        }),
        Value::Sequence(values) => values.iter().try_for_each(plain),
        Value::Tagged(_) => Err("YAML tags are not supported".to_string()),
        _ => Ok(()),
    }
}

fn build(raw: RawNode, default_timeout: Duration, at: &str) -> Result<Node, String> {
    if raw.min.is_some() && raw.any.is_none() {
        return Err(format!("{at}: min is only valid with any"));
    }
    let children = |nodes: Vec<RawNode>, key: &str| -> Result<Vec<Node>, String> {
        if nodes.is_empty() {
            return Err(format!("{at}.{key}: must not be empty"));
        }
        nodes
            .into_iter()
            .enumerate()
            .map(|(i, n)| build(n, default_timeout, &format!("{at}.{key}[{i}]")))
            .collect()
    };

    let mut kinds = Vec::new();
    if let Some(nodes) = raw.all {
        kinds.push(Node::All(children(nodes, "all")?));
    }
    if let Some(nodes) = raw.any {
        let nodes = children(nodes, "any")?;
        let min = raw.min.unwrap_or(1);
        if min == 0 || min > nodes.len() {
            return Err(format!("{at}: min must be between 1 and {}", nodes.len()));
        }
        kinds.push(Node::Any { min, nodes });
    }
    if let Some(inner) = raw.not {
        let inner = build(*inner, default_timeout, &format!("{at}.not"))?;
        kinds.push(Node::Not(Box::new(inner)));
    }
    if let Some(name) = raw.check {
        kinds.push(Node::Ref(name));
    }
    if !kinds.is_empty() && raw.timeout.is_some() {
        return Err(format!("{at}: timeout is only valid on a probe"));
    }
    let timeout = raw.timeout.unwrap_or(default_timeout);
    check_timeout(timeout, &format!("{at}: "))?;
    let probes = [
        raw.process.map(Probe::Process),
        raw.file.map(Probe::File),
        raw.tcp.map(Probe::Tcp),
        raw.unix.map(Probe::Unix),
        raw.http.map(Probe::Http),
        raw.listening.map(Probe::Listening),
        raw.tls.map(Probe::Tls),
    ];
    for probe in probes.into_iter().flatten() {
        probe.validate().map_err(|e| format!("{at}: {e}"))?;
        kinds.push(Node::Probe {
            probe: Box::new(probe),
            timeout,
        });
    }
    if kinds.len() != 1 {
        return Err(format!(
            "{at}: expected exactly one of all, any, not, check, process, file, tcp, unix, http, listening, tls"
        ));
    }
    Ok(kinds.remove(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(text: &str) -> String {
        Config::parse(text).unwrap_err()
    }

    fn timeout_of(node: &Node) -> Duration {
        match node {
            Node::Probe { timeout, .. } => *timeout,
            other => panic!("expected a probe, got {other:?}"),
        }
    }

    #[test]
    fn parses_a_full_config() {
        let config = Config::parse(
            r#"
timeout: 2s
checks:
  started:
    process: {exe: /usr/local/bin/envoy}
  ready:
    all:
      - check: started
      - file: {path: /run/health.sock, type: socket}
      - any:
          - tcp: {port: 10000}
          - http: {unix: /run/health.sock, path: /ready, status: [200, 204]}
            timeout: 500ms
          - listening: {udp: 53, address: 10.0.0.5}
        min: 1
      - not:
          file: {path: /run/draining}
"#,
        )
        .unwrap();
        assert!(!config.allow_remote);
        assert_eq!(
            timeout_of(&config.checks["started"]),
            Duration::from_secs(2)
        );
        let Node::All(nodes) = &config.checks["ready"] else {
            panic!("expected all")
        };
        assert_eq!(nodes.len(), 4);
        let Node::Any { min, nodes } = &nodes[2] else {
            panic!("expected any")
        };
        assert_eq!(*min, 1);
        assert_eq!(nodes.len(), 3);
        assert_eq!(timeout_of(&nodes[0]), Duration::from_secs(2));
        assert_eq!(timeout_of(&nodes[1]), Duration::from_millis(500));
    }

    #[test]
    fn timeout_defaults_to_a_second() {
        let config = Config::parse("checks: {a: {tcp: {port: 1}}}").unwrap();
        assert_eq!(timeout_of(&config.checks["a"]), Duration::from_secs(1));
    }

    #[test]
    fn rejects_invalid_nodes() {
        assert!(err("checks: {a: {}}").contains("exactly one of"));
        assert!(err("checks: {a: {tcp: {port: 1}, unix: {path: /x}}}").contains("exactly one of"));
        assert!(err("checks: {a: {all: []}}").contains("must not be empty"));
        assert!(err("checks: {a: {tcp: {port: 1}, min: 1}}").contains("min is only valid"));
        assert!(err("checks: {a: {any: [{tcp: {port: 1}}], min: 2}}").contains("min must be"));
        assert!(err("checks: {a: {all: [{tcp: {port: 1}}], timeout: 1s}}").contains("timeout"));
        assert!(err("checks: {a: {tcp: {port: 1}, timeout: 0s}}").contains("timeout"));
        assert!(err("{timeout: 0s, checks: {a: {tcp: {port: 1}}}}").contains("timeout"));
        assert!(err("{timeout: 2h, checks: {a: {tcp: {port: 1}}}}").contains("at most 1h"));
        assert!(
            err("checks: {a: {tcp: {port: 1}, timeout: 10000000000000000000s}}")
                .contains("check 1: timeout")
        );
        assert!(Config::parse("{timeout: 1h, checks: {a: {tcp: {port: 1}}}}").is_ok());
        // What does not fit the shape is said by place alone: what kind of
        // thing it is cannot be told apart from what the file says.
        assert_eq!(
            err("checks: {a: {tcp: {port: 1}, bogus: 1}}"),
            "not as a config should be, at line 1 column 30"
        );
        for bad in [
            "checks: {a: {tcp: {port: 1}, attempts: 3}}",
            "checks: {a: {exec: {command: id}}}",
            "checks: {a: {tcp: {port: many}}}",
            "checks: {a: {tcp: {port: 70000}}}",
            "checks: {a: {tcp: {}}}",
            "checks: {a: {tcp: {port: 1}, timeout: soon}}",
            "checks: {a: {tcp: {port: 1}, timeout: 'unknown field'}}",
            "checks: {'missing field': {tcp: {port: many}}}",
            "checks: {a: {file: {path: /x, type: pipe}}}",
            "checks: {a: {listening: {tcp: 1, address: here}}}",
        ] {
            assert!(
                err(bad).starts_with("not as a config should be, at line 1"),
                "{bad}"
            );
        }
        assert!(err("checks: {list: {tcp: {port: 1}}}").starts_with("check 1: it cannot be named"));
        assert!(err("checks: {-x: {tcp: {port: 1}}}").starts_with("check 1: it cannot be named"));
        assert!(err("checks: {a: {process: {}}}").starts_with("check 1: process: "));
        // By its place as written, whatever order the names sort in.
        let second =
            "checks:\n  zz: {tcp: {port: 1}}\n  aa: {all: [{tcp: {port: 1}}, {any: []}]}\n";
        assert_eq!(err(second), "check 2.all[1].any: must not be empty");
    }

    #[test]
    fn rejects_bad_references() {
        assert_eq!(
            err("checks: {a: {check: b}}"),
            "check 1: it refers to a check that is not there"
        );
        assert_eq!(
            err("checks: {a: {check: a}}"),
            "check 1: it refers to itself, directly or through others"
        );
        assert!(
            err("checks: {a: {all: [{check: b}]}, b: {not: {check: a}}}")
                .contains("refers to itself")
        );
    }

    #[test]
    fn what_is_wrong_with_a_reference_is_said_of_the_check_it_is_in() {
        let err = |yaml: &str| Config::parse(yaml).unwrap_err();
        assert_eq!(
            err("checks: {a: {check: z}, z: {check: nope}}"),
            "check 2: it refers to a check that is not there"
        );
        // `a` only leads to those that go round.
        assert!(
            err("checks: {a: {check: b}, b: {check: c}, c: {check: b}}").starts_with("check 3:")
        );
    }

    #[test]
    fn a_file_that_stands_for_too_much_is_refused_unbuilt() {
        // Anchors are a way of writing the same thing twice, and allowed.
        Config::parse("checks: {a: &a {tcp: {port: 1}}, b: *a}").unwrap();
        Config::parse("checks: {\"a\": {process: {\"cmdline\":\"run &bg\"}}}").unwrap();
        // A thousand of a thousand, in a few kilobytes.
        let wide = vec!["x"; 1000].join(",");
        let many = vec!["*a"; 1000].join(",");
        for bomb in [
            format!("a: &a [{wide}]\nchecks: [{many}]\n"),
            format!("a: &a [{wide}]\nchecks: !tagged [{many}]\n"),
            format!("a: &a [{wide}]\nb: \"q\n  \"\nc: {{\"k\":[{many}]}}\n"),
            // Few values, and each of them long.
            format!("a: &a \"{}\"\nchecks: [{many}]\n", "x".repeat(4096)),
            format!("? &a \"{}\"\n: 1\nchecks: [{many}]\n", "x".repeat(4096)),
        ] {
            let started = std::time::Instant::now();
            assert_eq!(Config::parse(&bomb).unwrap_err(), TOO_MANY);
            assert!(started.elapsed() < std::time::Duration::from_secs(5));
        }
        // As many as may be, and one more.
        let most = |n: usize| {
            format!(
                "x: [{}]\nchecks: {{a: {{tcp: {{port: 1}}}}}}",
                vec!["1"; n].join(",")
            )
        };
        // The document, `x`, its list, `checks`, and the 8 values of it.
        assert!(Config::parse(&most(MAX_VALUES - 11)).is_err_and(|e| e != TOO_MANY));
        assert_eq!(Config::parse(&most(MAX_VALUES - 10)).unwrap_err(), TOO_MANY);
    }

    #[test]
    fn deep_shared_references_load_quickly() {
        // Each check references its predecessor twice: 2^60 paths.
        let mut yaml = "checks:\n  c00: {tcp: {port: 1}}\n".to_string();
        for i in 1..=60 {
            let prev = i - 1;
            yaml +=
                &format!("  c{i:02}: {{all: [{{check: c{prev:02}}}, {{check: c{prev:02}}}]}}\n");
        }
        let start = std::time::Instant::now();
        Config::parse(&yaml).unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn rejects_a_chain_of_references_too_long_to_follow() {
        // Each check refers to the one before it. Named in ascending order
        // they are loaded leaf first, in descending order root first.
        let chain = |length: usize, ascending: bool| {
            let name = |i: usize| {
                if ascending {
                    format!("c{i:04}")
                } else {
                    format!("c{:04}", 9999 - i)
                }
            };
            let mut yaml = format!("checks:\n  {}: {{tcp: {{port: 1}}}}\n", name(0));
            for i in 1..length {
                yaml += &format!("  {}: {{not: {{check: {}}}}}\n", name(i), name(i - 1));
            }
            Config::parse(&yaml)
        };
        for ascending in [true, false] {
            // The last of N checks is N - 1 references deep.
            assert!(chain(MAX_REFERENCES + 1, ascending).is_ok());
            for length in [MAX_REFERENCES + 2, 5000] {
                let err = chain(length, ascending).unwrap_err();
                assert!(err.contains("checks deep"), "{err}");
            }
        }
    }

    #[test]
    fn says_nothing_of_a_file_that_is_not_a_config() {
        // Things a caller might point it at to have them read back.
        const MARKER: &str = "zq9marker";
        let files = [
            "zq9marker",
            "SOME_SETTING=zq9marker\nOTHER_SETTING=zq9marker",
            "setting: zq9marker",
            "[zq9marker, zq9marker]",
            "zq9marker: [unclosed",
            "{zq9marker: 1, zq9marker: 2}",
            "-----BEGIN PRIVATE KEY-----\nzq9marker\n-----END PRIVATE KEY-----",
            "\"zq9marker",
            "zq9marker: &a [*a, *b]",
        ];
        for (case, file) in files.iter().enumerate() {
            let said = err(file);
            assert!(!said.contains(MARKER), "case {case}");
        }
        assert_eq!(
            err("setting: zq9marker"),
            "not a healthcheck config: no checks"
        );
        assert!(err("a: [unclosed").starts_with("not valid YAML, at line "));
        // Having `checks` at the top does not make it one either.
        let shaped = [
            "checks: zq9marker",
            "checks: [zq9marker]",
            "checks: {a: zq9marker}",
            "checks: {a: {zq9marker: 1}}",
            "checks: {a: {tcp: zq9marker}}",
            "checks: {a: {tcp: {port: zq9marker}}}",
            "checks: {a: {tcp: {port: 1}, timeout: zq9marker}}",
            "checks: {a: {file: {path: /x, type: zq9marker}}}",
            "checks: {a: {http: {port: 1, method: zq9marker}}}",
            "checks: {a: {http: {port: 1, status: zq9marker}}}",
            "checks: {a: {http: {port: 1, tls: zq9marker}}}",
            "checks: {a: {listening: {tcp: 1, address: zq9marker}}}",
            "{checks: {a: {tcp: {port: 1}}}, zq9marker: 1}",
            "{checks: {a: {tcp: {port: 1}}}, timeout: zq9marker}",
            "{checks: {a: {tcp: {port: 1}}}, allow_remote: zq9marker}",
        ];
        // Nor does having the whole shape of one, and being wrong in what
        // it says: neither a name nor a value is repeated.
        let wrong = [
            "checks: {zq9marker: {}}",
            "checks: {zq9marker: {tcp: {port: 1}, unix: {path: /x}}}",
            "checks: {-zq9marker: {tcp: {port: 1}}}",
            "checks: {a: {check: zq9marker}}",
            "checks: {zq9marker: {check: zq9marker}}",
            "checks: {zq9marker: {all: []}}",
            "checks: {zq9marker: {tcp: {port: 1}, min: 1}}",
            "checks: {zq9marker: {tcp: {port: 0}}}",
            "checks: {a: {tcp: {host: zq9marker/x, port: 1}}}",
            "checks: {a: {file: {path: zq9marker}}}",
            "checks: {a: {unix: {path: zq9marker}}}",
            "checks: {a: {process: {name: zq9markerzq9marker}}}",
            "checks: {a: {process: {exe: zq9marker}}}",
            "checks: {a: {process: {pidfile: zq9marker}}}",
            "checks: {a: {http: {port: 1, path: zq9marker}}}",
            "checks: {a: {http: {port: 1, headers: {zq9 marker: x}}}}",
            "checks: {a: {http: {port: 1, headers: {Host: zq9marker}}}}",
            "checks: {a: {http: {port: 1, headers: {Content-Length: zq9marker}}}}",
            "checks: {a: {http: {port: 1, headers: {x: \"zq9marker\\n\"}}}}",
            "checks: {a: {http: {port: 1, authority: \"zq9marker\\n\"}}}",
            "checks: {a: {http: {port: 1, websocket: true, headers: {Sec-WebSocket-zq9marker: x}}}}",
            "checks: {a: {http: {port: 1, tls: {server_name: \"zq9 marker\"}}}}",
            "checks: {a: {http: {port: 1, tls: {ca: zq9marker}}}}",
            "checks: {a: {tls: {port: 1, ca: zq9marker}}}",
            "checks: {a: {listening: {unix: zq9marker}}}",
        ];
        for (case, file) in wrong.iter().enumerate() {
            let said = err(file);
            assert!(!said.contains("zq9"), "wrong case {case}: {said}");
            assert!(said.starts_with("check 1"), "wrong case {case}: {said}");
        }
        for (case, file) in shaped.iter().enumerate() {
            let said = err(file);
            assert!(!said.contains(MARKER), "shaped case {case}");
            assert!(
                said.contains(", at line 1 column "),
                "shaped case {case}: {said}"
            );
        }
    }

    #[test]
    fn rejects_keys_that_would_collide_and_tags() {
        // As text both of these are the check "1": one would be lost.
        let colliding = "checks:\n  1: {tcp: {port: 1}}\n  \"1\": {tcp: {port: 2}}\n";
        assert!(err(colliding).starts_with("keys must be text"));
        assert!(err("checks: {true: {tcp: {port: 1}}}").starts_with("keys must be text"));
        assert!(
            err("checks: {a: {http: {port: 1, headers: {1: x}}}}").starts_with("keys must be text")
        );
        assert!(Config::parse("checks: {\"1\": {tcp: {port: 1}}}").is_ok());
        assert_eq!(
            err("checks: {a: {tcp: !secret {port: 1}}}"),
            "YAML tags are not supported"
        );
    }

    #[test]
    fn rejects_a_repeated_check() {
        let twice = "checks:\n  a: {tcp: {port: 1}}\n  a: {tcp: {port: 2}}\n";
        assert!(
            err(twice).starts_with("a key is repeated"),
            "{}",
            err(twice)
        );
        let nested = "checks: {a: {tcp: {port: 1, port: 2}}}";
        assert!(
            err(nested).starts_with("a key is repeated"),
            "{}",
            err(nested)
        );
    }

    #[test]
    fn loads_only_a_regular_file_of_sane_size() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("c.yaml");
        std::fs::write(&path, "checks: {a: {tcp: {port: 1}}}").unwrap();
        assert!(Config::load(&path, Trust::Skip).is_ok());

        let padding = "#".repeat(MAX_CONFIG as usize);
        std::fs::write(
            &path,
            format!("checks: {{a: {{tcp: {{port: 1}}}}}}\n{padding}"),
        )
        .unwrap();
        assert!(
            Config::load(&path, Trust::Skip)
                .unwrap_err()
                .contains("1MiB")
        );

        let err = Config::load(dir.path(), Trust::Skip).unwrap_err();
        assert!(err.contains("not a regular file"), "{err}");
        assert!(Config::load(&dir.path().join("none"), Trust::Skip).is_err());
    }

    #[test]
    fn shared_references_are_not_cycles() {
        Config::parse(
            "checks: {a: {tcp: {port: 1}}, b: {all: [{check: a}, {check: a}]}, c: {all: [{check: a}, {check: b}]}}",
        )
        .unwrap();
    }
}
