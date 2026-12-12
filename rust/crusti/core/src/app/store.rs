//! What plugins keep in the browser.
//!
//! A plugin does not touch the browser's storage. It asks the core to keep a value under a
//! key, and reads it back with `kept`. The core holds each value in a signal, so a view that
//! reads one is asked for again when the value changes. The value survives a reload, and other
//! tabs of the site see it. If the browser has no storage the value lasts until the site is
//! left.
//!
//! A plugin lists the keys it keeps (its manifest's `keeps`), and can keep no others. The
//! keys in this module are storage keys, which `load` builds as `<prefix>.<plugin>.<key>`. When another
//! tab changes one of them, the core sends the plugin `CHANGED`, so two tabs that each kept
//! something can merge.

use super::plugin;
use super::theme::storage;
use leptos::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;

/// The message a plugin is sent when another tab changed what it keeps. Its arguments are the
/// `key`, the `value` the other tab kept, and what it `was` before: here, if this tab has read
/// the key, or else in the browser's storage. Each is a string, or null for nothing.
pub const CHANGED: &str = "core/kept";

thread_local! {
    /// What is kept under each key that has been read or written.
    static KEPT: RefCell<HashMap<String, ArcRwSignal<Option<String>>>> = RefCell::new(HashMap::new());
    /// The plugin that keeps each key.
    static OWNERS: RefCell<HashMap<&'static str, &'static str>> = RefCell::new(HashMap::new());
}

/// Notes that a plugin keeps a key. `load` calls this, after `free`. Panics if another plugin
/// keeps the key already, or it is one of the core's own.
pub fn own(key: &'static str, plugin: &'static str) {
    assert!(key != super::theme::KEY, "{key} is the core's, so {plugin} cannot keep it");
    OWNERS.with_borrow_mut(|owners| assert!(owners.insert(key, plugin).is_none(), "{key} is kept by a plugin already"));
}

/// Whether a plugin can keep a key: no plugin keeps it, and it is not one
/// of the core's own.
pub fn free(key: &str) -> bool {
    key != super::theme::KEY && !OWNERS.with_borrow(|owners| owners.contains_key(key))
}

/// Forgets that a plugin keeps its keys, when it has stopped. What is kept stays.
pub fn disown(plugin: &str) {
    OWNERS.with_borrow_mut(|owners| owners.retain(|_, owner| *owner != plugin));
}

fn signal(key: &str) -> ArcRwSignal<Option<String>> {
    // A key nobody listed is not listened for, so other tabs would overwrite it unseen.
    assert!(OWNERS.with_borrow(|owners| owners.contains_key(key)), "{key} is not in any plugin's `keeps`");
    KEPT.with_borrow_mut(|kept| {
        kept.entry(key.to_string()).or_insert_with(|| ArcRwSignal::new(storage().and_then(|storage| storage.get_item(key).ok().flatten()))).clone()
    })
}

/// What is kept under a key. Whatever reads this is told when the value changes.
pub fn kept(key: &str) -> Option<String> {
    signal(key).get()
}

/// Keeps a value under a key. Nothing happens if it is kept already.
pub fn keep(key: &str, value: &str) {
    let kept = signal(key);
    if kept.with_untracked(|was| was.as_deref() == Some(value)) {
        return;
    }
    if let Some(storage) = storage() {
        let _ = storage.set_item(key, value);
    }
    kept.set(Some(value.to_string()));
}

/// Keeps a value once the current draw is done. A view uses this to tidy what it keeps,
/// because a view must not change what it is reading while it is made.
pub fn keep_soon(key: &str, value: String) {
    let key = key.to_string();
    leptos::task::spawn_local(async move {
        // Not if the plugin that keeps the key has stopped since.
        if OWNERS.with_borrow(|owners| owners.contains_key(key.as_str())) {
            keep(&key, &value);
        }
    });
}

/// Listens for what other tabs keep. Called once as the site starts.
pub fn listen() {
    let listening = window_event_listener(leptos::ev::storage, |event| {
        let Some(key) = event.key() else { return };
        let Some(owner) = OWNERS.with_borrow(|owners| owners.get(key.as_str()).copied()) else { return };
        // Storage already holds the other tab's value, so a signal made now would start as it.
        let read = KEPT.with_borrow(|kept| kept.contains_key(&key));
        let (kept, value) = (signal(&key), event.new_value());
        let was = if read { kept.get_untracked() } else { event.old_value() };
        if was != value {
            kept.set(value.clone());
        }
        plugin::send_to(owner, CHANGED, &serde_json::json!({ "key": key, "value": value, "was": was }));
    });
    // The listener lasts as long as the site is open.
    std::mem::forget(listening);
}
