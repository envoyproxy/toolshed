//! Where what the pages are of is, as whoever serves the site says, in a `config.json` beside
//! it:
//!
//! ```json
//! {"data": "data/", "bucket": "<bucket>", "plugins": ["https://example.com/plugin-mine.wasm"]}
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
//! - `plugins`: more plugins to load that are built on their own, each as the URL of its wasm
//!   file, or its path from the site's. They are loaded after those the site's page lists,
//!   which are the ones the site was built with.
//!
//! So that the site can be served from elsewhere than its data, as from a website which proxies
//! the data under the site, or which the data can be fetched from (CORS).

use serde::Deserialize;

/// Where a site that is served from a bucket is served from.
const GCS_HOST: &str = "storage.googleapis.com";

/// Where the data is by default, as when the site is served from beside it.
const BESIDE: &str = "../";

/// What `config.json` says, of which any or all may be left out.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Config {
    #[serde(default)]
    pub data: Option<String>,
    #[serde(default)]
    pub bucket: Option<String>,
    #[serde(default, deserialize_with = "listed")]
    pub plugins: Option<Vec<String>>,
}

/// A list of strings, or nothing if it is anything else, so that a mistake in it does not
/// lose the rest of the configuration.
fn listed<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<Vec<String>>, D::Error> {
    Ok(serde_json::Value::deserialize(from).ok().and_then(|value| serde_json::from_value(value).ok()))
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
    pub fn parse(text: &str) -> Option<Config> {
        serde_json::from_str(text).ok()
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
    fn the_plugins_to_load_are_listed_or_left_to_the_site() {
        assert_eq!(Config::parse("{}").unwrap().plugins, None);
        assert_eq!(Config::parse(r#"{"plugins": []}"#).unwrap().plugins, Some(Vec::new()));
        // A mistake in the list loses the list only.
        let wrong = Config::parse(r#"{"data": "d/", "plugins": "plugin-a.wasm"}"#).unwrap();
        assert_eq!((wrong.plugins, wrong.data.as_deref()), (None, Some("d/")));
        assert_eq!(Config::parse(r#"{"plugins": ["plugins/a.wasm"]}"#).unwrap().plugins, Some(vec!["plugins/a.wasm".to_string()]));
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
