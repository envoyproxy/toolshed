//! What a plugin keeps in the browser.
//!
//! A plugin keeps text under the keys its manifest lists in `keeps`. What is kept outlasts the
//! page, and other tabs of the site have it too. Whatever read a key is asked again when what
//! is kept under it changes.
//!
//! Where it is kept depends on where the plugin runs. A plugin that is built on its own has
//! the core keep it, through what it imports (`abi`). In a test it is kept here.

use crate::core::KEPT;
use crate::data::{self, Fetched, Given};
use std::cell::Cell;

/// Keeps text under a key for the plugins here. `soon` is whether to keep it later, once
/// whatever is being answered has been.
pub type Host = fn(&str, &str, bool);

thread_local! {
    static HOST: Cell<Option<Host>> = const { Cell::new(None) };
}

/// Has `with` keep what is kept here from now on.
pub fn host(with: Host) {
    HOST.set(Some(with));
}

/// What is kept under a key, if anything is.
pub fn kept(key: &str) -> Option<String> {
    match data::fetched::<String>(KEPT, key) {
        Fetched::Loaded(kept) => Some(kept.to_string()),
        _ => None,
    }
}

/// Whether it is known yet what is kept under a key.
pub fn known(key: &str) -> bool {
    !matches!(data::fetched::<String>(KEPT, key), Fetched::Loading)
}

/// Keeps text under a key. While a view is being answered, keep with `soon`, so that what the
/// view read does not change under it.
pub fn keep(key: &str, value: &str, soon: bool) {
    // What is read from now on is what was kept, whether or not the core has said so yet.
    data::give(KEPT, key, Given::Loaded(serde_json::Value::from(value).to_string()));
    if let Some(host) = HOST.get() {
        host(key, value, soon);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_is_read_back() {
        assert!(!known("store-test") && kept("store-test").is_none());
        data::give(KEPT, "store-test", Given::Missing);
        assert!(known("store-test") && kept("store-test").is_none());
        keep("store-test", "a \"b\"", false);
        assert_eq!(kept("store-test").as_deref(), Some("a \"b\""));
    }
}
