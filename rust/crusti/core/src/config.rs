//! Where what the pages are of is, as whoever serves the site says, in a `config.json` beside
//! it:
//!
//! ```json
//! {"data": "data/", "bucket": "<bucket>", "title": "Our CI", "logo": "ours.svg", "prefix": "ours",
//!  "plugins": ["junit", "https://example.com/plugin-mine.wasm"], "branches": ["main", "stable/*"]}
//! ```
//!
//! - `data`: where the reports (`stats/month/`), the test results (`junit/months/`), the badges
//!   (`stats/badge/`), who is on-call (`oncall/`), what is kept of commits (`<short sha>/`) and
//!   what says when they are updated (`manifest.json`, as in `model::Manifest`) are, as a URL,
//!   or a path from the site's. By default the directory above the site's, as
//!   when it is served from beside them in the bucket.
//! - `bucket`: the bucket they are in, so that which reports there are, and what is kept of a
//!   commit, can be listed with its API. By default the bucket that the site is served from, if
//!   it is served from one. Without one, the reports are listed from `data` as a local server
//!   lists a directory, and what is kept of commits is not.
//!
//! - `title`: the site's name, shown in the header and the browser tab. The default is the
//!   title of the page.
//! - `logo`: a URL or relative path to the site's logo. The browser tab icon uses it too. If
//!   the logo is SVG, the tab icon gets a dot showing whether CI is passing. The default is
//!   the icon of the page.
//! - `prefix`: the prefix for the browser storage keys of plugins. Letters, digits, `-` and
//!   `_`. The default is `ci`. Two sites on one origin share plugin state unless their
//!   prefixes differ.
//! - `plugins`: the plugins to load, in order. Each entry is the name of a plugin shipped
//!   with the site (the page lists those), or a URL or relative path to a wasm file. The
//!   default is every shipped plugin. A list replaces the default. This lets a site be
//!   assembled from a release without building anything.
//! - `home`: the section that is the site's first page, by its name in the address, such as
//!   `oncall`. The site then has none of CI's own pages, nor their search and badges. The
//!   default is CI's pages.
//! - `branches`: the order of the branches wherever they are listed, as names and globs (`*`
//!   is any text). A branch goes where the first that matches it is. Of those a glob matches,
//!   the newest version first: the version is the branch name's last part, with or without a
//!   `v`, such as `2.10` of `stable/v2.10`. Branches that nothing matches go last, by name. The
//!   default is `["main", "release/v*"]`.
//!
//! So that the site can be served from elsewhere than its data, as from a website which proxies
//! the data under the site, or which the data can be fetched from (CORS).


/// Where a site that is served from a bucket is served from.
const GCS_HOST: &str = "storage.googleapis.com";

/// Where the data is by default, as when the site is served from beside it.
const BESIDE: &str = "../";

/// What `config.json` says, of which any or all may be left out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub data: Option<String>,
    pub bucket: Option<String>,
    pub title: Option<String>,
    pub logo: Option<String>,
    pub prefix: Option<String>,
    pub plugins: Option<Vec<String>>,
    pub branches: Option<Vec<String>>,
    pub home: Option<String>,
    /// What is wrong with the file, one message per bad field. A bad field is ignored and
    /// the rest of the configuration is kept. The site logs these.
    pub problems: Vec<String>,
}

/// The default prefix for the browser storage keys of plugins.
pub const PREFIX: &str = "ci";

/// Extracts the plugin name from a shipped plugin's file name, `plugin-<name>-<hash>.wasm`.
/// The hash is hex.
pub fn shipped_name(file: &str) -> Option<&str> {
    let (name, hash) = file.rsplit('/').next()?.strip_prefix("plugin-")?.strip_suffix(".wasm")?.rsplit_once('-')?;
    (!name.is_empty() && !hash.is_empty() && hash.bytes().all(|b| b.is_ascii_hexdigit())).then_some(name)
}

/// Returns the plugins to load, in order. `shipped` is the files of the plugins shipped with
/// the site. Without a configured list, all of them load. A configured entry that names a
/// shipped plugin resolves to its file. Any other entry is used as a URL. Duplicates are
/// dropped.
pub fn plugins(shipped: &[String], listed: Option<&[String]>) -> Vec<String> {
    let Some(listed) = listed else { return shipped.to_vec() };
    let file = |listed: &String| shipped.iter().find(|file| shipped_name(file) == Some(listed.as_str())).unwrap_or(listed).clone();
    let mut all: Vec<String> = Vec::new();
    for plugin in listed.iter().filter(|listed| !listed.trim().is_empty()).map(file) {
        if !all.contains(&plugin) {
            all.push(plugin);
        }
    }
    all
}

/// Where the data is, as the site was configured, or else as it is served.
#[derive(Clone, Debug, PartialEq)]
pub struct Where {
    data: String,
    bucket: Option<String>,
}

impl Default for Where {
    fn default() -> Self {
        Where { data: BESIDE.into(), bucket: None }
    }
}

impl Config {
    /// Reads `config.json`. Returns None if the text is not a JSON object. A field with a
    /// bad value is ignored and reported in `problems`.
    pub fn parse(text: &str) -> Option<Config> {
        let value: serde_json::Value = serde_json::from_str(text).ok()?;
        let fields = value.as_object()?;
        let mut problems = Vec::new();
        // A missing or null field is left out. An empty string counts as missing.
        let mut text = |name: &str| match fields.get(name) {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::String(text)) => Some(text.trim().to_string()).filter(|text| !text.is_empty()),
            Some(_) => {
                problems.push(format!("\"{name}\" is not text, so it is ignored"));
                None
            }
        };
        let (data, bucket, title, logo, prefix, home) = (text("data"), text("bucket"), text("title"), text("logo"), text("prefix"), text("home"));
        let prefix = match prefix {
            Some(prefix) if !valid_prefix(&prefix) => {
                problems.push(format!("the prefix \"{prefix}\" may only have letters, digits, - and _, so \"{PREFIX}\" is used"));
                None
            }
            prefix => prefix,
        };
        let home = match home {
            Some(home) if !crate::route::claimable(&home) => {
                problems.push(format!("\"{home}\" cannot be the name of a section, so CI's pages are the first"));
                None
            }
            home => home,
        };
        // The list decides which plugins load, so a list that cannot be read loads none. It
        // must not fall back to loading every shipped plugin.
        let plugins = match fields.get("plugins") {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::Array(listed)) => {
                let named: Vec<String> = listed.iter().filter_map(|entry| entry.as_str()).map(|entry| entry.trim().to_string()).filter(|entry| !entry.is_empty()).collect();
                if named.len() != listed.len() {
                    problems.push("an entry of \"plugins\" is not the name or URL of a plugin, so it is left out".to_string());
                }
                Some(named)
            }
            Some(_) => {
                problems.push("\"plugins\" is not a list, so no plugins are loaded".to_string());
                Some(Vec::new())
            }
        };
        // A list that cannot be read is ignored, and the default order is kept.
        let branches = match fields.get("branches") {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::Array(listed)) => {
                let named: Vec<String> = listed.iter().filter_map(|entry| entry.as_str()).map(|entry| entry.trim().to_string()).filter(|entry| !entry.is_empty()).collect();
                if named.is_empty() && !listed.is_empty() {
                    problems.push("no entry of \"branches\" is the name or glob of a branch, so the default order is used".to_string());
                    None
                } else {
                    if named.len() != listed.len() {
                        problems.push("an entry of \"branches\" is not the name or glob of a branch, so it is left out".to_string());
                    }
                    Some(named)
                }
            }
            Some(_) => {
                problems.push("\"branches\" is not a list, so the default order is used".to_string());
                None
            }
        };
        Some(Config { data, bucket, title, logo, prefix, plugins, branches, home, problems })
    }

    /// The order of the branches: the configured one, or the default (`model::BRANCHES`).
    pub fn branches(&self) -> Vec<String> {
        self.branches.clone().unwrap_or_else(crate::model::default_branches)
    }

    /// Returns the prefix for the browser storage keys of plugins.
    pub fn prefix(&self) -> &str {
        self.prefix.as_deref().unwrap_or(PREFIX)
    }

    /// Where the data is, for the site served from `host` at `path`.
    pub fn resolve(self, host: &str, path: &str) -> Where {
        let data = match self.data.filter(|d| !d.is_empty()) {
            Some(d) if d.ends_with('/') => d,
            Some(d) => format!("{d}/"),
            None => BESIDE.into(),
        };
        let served_from = || (host == GCS_HOST).then(|| bucket_of(path)).flatten();
        let bucket = self.bucket.filter(|b| !b.is_empty()).or_else(served_from);
        Where { data, bucket }
    }
}

/// A prefix may only contain letters, digits, `-` and `_`.
fn valid_prefix(prefix: &str) -> bool {
    prefix.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The bucket of a site served from one, as `/<bucket>/<directory>/...`.
fn bucket_of(path: &str) -> Option<String> {
    let (bucket, _) = path.trim_start_matches('/').split_once('/')?;
    (!bucket.is_empty()).then(|| bucket.to_string())
}

impl Where {
    /// The URL of something under the data, by its path there.
    pub fn data(&self, path: &str) -> String {
        format!("{}{path}", self.data)
    }

    /// The URL that lists what is in the bucket under a prefix, or what is in each directory
    /// under it, if it is by directory, or None if the bucket is not known.
    pub fn listing(&self, prefix: &str, by_directory: bool) -> Option<String> {
        let bucket = self.bucket.as_ref()?;
        let fields = if by_directory { "&delimiter=/&fields=prefixes" } else { "&fields=items(name),nextPageToken" };
        Some(format!("https://{GCS_HOST}/storage/v1/b/{bucket}/o?prefix={prefix}{fields}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plugin_list_resolves_shipped_names_and_keeps_urls() {
        let shipped = ["plugin-junit-0123456789abcdef.wasm".to_string(), "plugin-on-call-fedcba9876543210.wasm".to_string()];
        assert_eq!(plugins(&shipped, None), shipped);
        assert!(plugins(&shipped, Some(&[])).is_empty());
        // Names resolve to shipped files, order is kept, and duplicates are dropped.
        let listed = ["on-call".to_string(), "https://example.com/plugin-mine.wasm".to_string(), "on-call".to_string(), " ".to_string(), "other".to_string()];
        assert_eq!(plugins(&shipped, Some(&listed)), [shipped[1].as_str(), "https://example.com/plugin-mine.wasm", "other"]);
        assert_eq!(shipped_name("ci/plugin-junit-0123.wasm"), Some("junit"));
        assert_eq!(shipped_name("junit.wasm"), None);
        // The last part must be a hash, so `plugin-foo-bar.wasm` is not the plugin `foo`.
        assert_eq!(shipped_name("plugin-foo-bar.wasm"), None);
    }

    #[test]
    fn the_config_sets_title_logo_and_prefix() {
        let config = Config::parse(r#"{"title": "Our CI", "logo": "ours.svg", "prefix": "ours_2"}"#).unwrap();
        assert_eq!((config.title.as_deref(), config.logo.as_deref(), config.prefix()), (Some("Our CI"), Some("ours.svg"), "ours_2"));
        // A bad field is ignored and the other fields survive.
        let wrong = Config::parse(r#"{"title": 3, "logo": " ", "prefix": "a.b", "bucket": 5, "data": "d/"}"#).unwrap();
        assert_eq!((wrong.title.as_deref(), wrong.logo.as_deref(), wrong.prefix(), wrong.data.as_deref(), wrong.bucket.as_deref()), (None, None, PREFIX, Some("d/"), None));
        // Each bad field is reported. An empty one is not.
        assert_eq!(wrong.problems.len(), 3, "{:?}", wrong.problems);
        assert!(wrong.problems[2].contains("a.b") && config.problems.is_empty());
        assert_eq!(Config::parse(r#"{"prefix": 2}"#).unwrap().problems, ["\"prefix\" is not text, so it is ignored"]);
        assert_eq!(Config::default().prefix(), "ci");
    }

    #[test]
    fn the_plugins_to_load_are_listed_or_left_to_the_site() {
        assert_eq!(Config::parse("{}").unwrap().plugins, None);
        assert_eq!(Config::parse(r#"{"plugins": []}"#).unwrap().plugins, Some(Vec::new()));
        // A list that cannot be read loads no plugins, and never every shipped plugin.
        let wrong = Config::parse(r#"{"data": "d/", "plugins": "plugin-a.wasm"}"#).unwrap();
        assert_eq!((wrong.plugins, wrong.data.as_deref(), wrong.problems.len()), (Some(Vec::new()), Some("d/"), 1));
        // A bad entry is left out and reported.
        let mixed = Config::parse(r#"{"plugins": [" junit ", 3, ""]}"#).unwrap();
        assert_eq!((mixed.plugins, mixed.problems.len()), (Some(vec!["junit".to_string()]), 1));
        assert_eq!(Config::parse(r#"{"plugins": ["plugins/a.wasm"]}"#).unwrap().plugins, Some(vec!["plugins/a.wasm".to_string()]));
    }

    #[test]
    fn the_branches_are_in_the_order_listed_or_the_default() {
        assert_eq!(Config::parse("{}").unwrap().branches(), ["main", "release/v*"]);
        let listed = Config::parse(r#"{"branches": ["stable/main", " stable/* ", 3, ""]}"#).unwrap();
        assert_eq!((listed.branches(), listed.problems.len()), (vec!["stable/main".to_string(), "stable/*".to_string()], 1));
        let wrong = Config::parse(r#"{"branches": "main"}"#).unwrap();
        assert_eq!((wrong.branches(), wrong.problems), (vec!["main".to_string(), "release/v*".to_string()], vec!["\"branches\" is not a list, so the default order is used".to_string()]));
        // A list with nothing usable in it keeps the default. An empty one puts every branch
        // in name order.
        let none = Config::parse(r#"{"branches": [1, ""]}"#).unwrap();
        assert_eq!((none.branches(), none.problems.len()), (vec!["main".to_string(), "release/v*".to_string()], 1));
        assert!(Config::parse(r#"{"branches": []}"#).unwrap().branches().is_empty());
    }

    #[test]
    fn the_first_page_is_ci_unless_a_section_is_named() {
        assert_eq!(Config::parse("{}").unwrap().home, None);
        let named = Config::parse(r#"{"home": " oncall "}"#).unwrap();
        assert_eq!((named.home.as_deref(), named.problems.len()), (Some("oncall"), 0));
        // What no section can be called is ignored and reported.
        for wrong in [r#"{"home": "2026"}"#, r#"{"home": "runs"}"#, r##"{"home": "#/oncall"}"##, r#"{"home": "On-call"}"#, r#"{"home": ["oncall"]}"#] {
            let config = Config::parse(wrong).unwrap();
            assert_eq!((config.home, config.problems.len()), (None, 1), "{wrong}");
        }
    }

    #[test]
    fn by_default_the_data_is_beside_the_site() {
        let served = Config::default().resolve(GCS_HOST, "/a-bucket/ci/index.html");
        assert_eq!(served.data("stats/month/2026-11.json"), "../stats/month/2026-11.json");
        assert_eq!(
            served.listing("stats/month/", false).unwrap(),
            "https://storage.googleapis.com/storage/v1/b/a-bucket/o?prefix=stats/month/&fields=items(name),nextPageToken"
        );
        assert_eq!(
            served.listing("abc1234/", true).unwrap(),
            "https://storage.googleapis.com/storage/v1/b/a-bucket/o?prefix=abc1234/&delimiter=/&fields=prefixes"
        );
        // Served from elsewhere, as locally, there is no bucket to list.
        let local = Config::default().resolve("localhost:8080", "/ci/index.html");
        assert_eq!(local, Where::default());
        assert_eq!(local.listing("stats/month/", false), None);
        assert_eq!(Config::default().resolve(GCS_HOST, "/index.html").listing("x/", true), None);
    }

    #[test]
    fn the_config_says_where_the_data_is() {
        let proxied = Config::parse(r#"{"data": "data", "bucket": "b"}"#).unwrap().resolve("www.example.com", "/ci/");
        assert_eq!(proxied.data("stats/badge/main/status.json"), "data/stats/badge/main/status.json");
        assert!(proxied.listing("stats/month/", false).unwrap().contains("/b/b/o?"));
        let elsewhere = Config::parse(r#"{"data": "https://example.com/b/"}"#).unwrap().resolve("www.example.com", "/ci/");
        assert_eq!(elsewhere.data("oncall/rotation.ics"), "https://example.com/b/oncall/rotation.ics");
        assert_eq!(elsewhere.listing("x/", true), None);
        // What it leaves out is as by default, and what it says is so wherever the site is served.
        let bucket_only = Config::parse(r#"{"bucket": "other"}"#).unwrap().resolve(GCS_HOST, "/a-bucket/ci/");
        assert_eq!(bucket_only.data("x"), "../x");
        assert!(bucket_only.listing("x/", true).unwrap().contains("/b/other/o?"));
        let empty = Config::parse(r#"{"data": "", "bucket": ""}"#).unwrap();
        assert_eq!(empty.resolve("localhost", "/ci/"), Where::default());
        assert_eq!(Config::parse("{}"), Some(Config::default()));
        assert_eq!(Config::parse("not json"), None);
    }
}
