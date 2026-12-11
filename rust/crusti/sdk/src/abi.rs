//! The ABI between the core and a plugin that is built on its own.
//!
//! Such a plugin is a wasm module (`wasm32-unknown-unknown`, built as a `cdylib`). The core
//! fetches it as the site starts, instantiates it and calls what it exports. Everything that
//! crosses is JSON in the plugin's memory, so the two share no compiled code and need not be
//! built by the same compiler.
//!
//! # Version
//!
//! This is ABI `0.0.1` (`VERSION`). A plugin's manifest lists the ABI versions it works with,
//! and the core loads it only if one of them is compatible with its own (`compatible`). Before
//! `1.0.0` the ABI can change in any release, so only the same version is compatible. From
//! `1.0.0` a plugin built for an older minor version of the same major version still loads,
//! because within a major version the ABI only grows.
//!
//! # What a plugin exports
//!
//! - `memory`: its linear memory.
//! - `crusti_alloc(len: u32) -> u32`: room for `len` bytes, which the core then writes to. It
//!   returns 0, or traps, if there is no room. It never returns 0 otherwise.
//! - `crusti_free(ptr: u32, len: u32)`: gives back what `crusti_alloc` or a reply took.
//! - `crusti_plugin() -> u32`: a reply holding the plugin's `Manifest`.
//! - `crusti_ask(name_ptr: u32, name_len: u32, args_ptr: u32, args_len: u32) -> u32`: asks the
//!   plugin a request by name, with JSON arguments. It returns a reply holding the JSON
//!   answer, or 0 if it has none. The core frees the name and the arguments afterwards.
//!
//! A reply is a pointer to a length (`u32`, little-endian) and then that many bytes of UTF-8
//! JSON. The core frees it with `crusti_free(ptr, 4 + length)`.
//!
//! An answer depends only on the request and its arguments. The core may keep an answer and
//! not ask again. A reply is at most 16 MiB. A plugin that traps, or whose reply the core
//! cannot use, is stopped: it is not asked anything more.
//!
//! The core reads the manifest with `memory`, `crusti_plugin` and `crusti_free` alone, before it
//! looks for anything else. Those three stay as they are in every version, so that a core
//! can always tell which ABI a plugin is built for.
//!
//! # What a plugin imports
//!
//! Nothing yet. A plugin that imports anything does not load. If all it imports is functions,
//! the core still reads its manifest first, so it can say which ABI the plugin is built for.
//!
//! # Writing a plugin
//!
//! Describe the plugin as a `Plugin` and export it with `export!`, which writes the exports
//! above:
//!
//! ```ignore
//! static PLUGIN: Plugin = Plugin { name: "mine", needs: &[], wants: &[], answers: &[("other/request", answer)] };
//! crusti_sdk::export!(PLUGIN);
//! ```

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How many bytes the length before a reply's JSON takes.
pub const PREFIX: u32 = 4;

/// A reply as it is in the plugin's memory: the length of the JSON, then the JSON.
pub fn framed(json: &[u8]) -> Box<[u8]> {
    let mut reply = Vec::with_capacity(PREFIX as usize + json.len());
    reply.extend_from_slice(&(json.len() as u32).to_le_bytes());
    reply.extend_from_slice(json);
    reply.into_boxed_slice()
}

/// Reads the first `PREFIX` bytes of a reply. Returns how long the JSON after them is, and
/// how many bytes the whole reply is, which is what to free. The second is None if the
/// length is too great to be one.
pub fn framing(prefix: [u8; PREFIX as usize]) -> (u32, Option<u32>) {
    let len = u32::from_le_bytes(prefix);
    (len, len.checked_add(PREFIX))
}

/// The version of the ABI this crate has.
pub const VERSION: &str = "0.0.1";

/// What a plugin says of itself when it is loaded.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Manifest {
    /// The ABI versions it works with.
    pub abi: Vec<String>,
    /// Its name. No two plugins on a site have the same name.
    pub name: String,
    /// The plugins it cannot work without. It is not loaded unless they are all there.
    pub needs: Vec<String>,
    /// The plugins it does more with, and works without.
    pub wants: Vec<String>,
    /// The requests it answers, by name. A request is named for the plugin that asks it, such
    /// as `junit/log-mark`.
    pub answers: Vec<String>,
}

/// A version as numbers, if it is three of them.
fn parsed(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.split('.').map(|part| part.parse::<u64>().ok());
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

/// Whether a core with ABI version `core` can load a plugin that works with the versions
/// `plugin`.
pub fn compatible(core: &str, plugin: &[String]) -> bool {
    let Some(core) = parsed(core) else { return false };
    plugin.iter().filter_map(|version| parsed(version)).any(|plugin| match core[0] {
        // Before 1.0.0 any release can change the ABI.
        0 => plugin == core,
        // After that a major version only grows, so the core has all an older plugin uses.
        _ => plugin[0] == core[0] && plugin[1] <= core[1],
    })
}

/// Answers a request, given its JSON arguments. None if it has nothing to say.
pub type Answer = fn(&Value) -> Option<Value>;

/// A plugin that is built on its own.
pub struct Plugin {
    pub name: &'static str,
    /// The plugins it cannot work without.
    pub needs: &'static [&'static str],
    /// The plugins it does more with, and works without.
    pub wants: &'static [&'static str],
    /// The requests it answers, each by name.
    pub answers: &'static [(&'static str, Answer)],
}

impl Plugin {
    pub fn manifest(&self) -> Manifest {
        let names = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
        Manifest {
            abi: vec![VERSION.into()],
            name: self.name.into(),
            needs: names(self.needs),
            wants: names(self.wants),
            answers: self.answers.iter().map(|(name, _)| name.to_string()).collect(),
        }
    }

    /// Its answer to a request, if it answers that request and has anything to say.
    pub fn ask(&self, name: &str, args: &Value) -> Option<Value> {
        self.answers.iter().find(|(answers, _)| *answers == name).and_then(|(_, answer)| answer(args))
    }
}

/// The plugin's side of the ABI. `export!` calls these.
#[cfg(target_arch = "wasm32")]
pub mod guest {
    use super::Plugin;

    /// Room for `len` bytes.
    pub fn alloc(len: u32) -> u32 {
        Box::into_raw(vec![0u8; len as usize].into_boxed_slice()) as *mut u8 as u32
    }

    /// Gives back what `alloc` or `reply` took.
    ///
    /// # Safety
    /// `ptr` and `len` must be what `alloc` was asked for and returned, or a reply and its
    /// whole length, and must not have been freed already.
    pub unsafe fn free(ptr: u32, len: u32) {
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr as *mut u8, len as usize)) });
    }

    /// A reply holding these bytes.
    pub fn reply(bytes: &[u8]) -> u32 {
        Box::into_raw(super::framed(bytes)) as *mut u8 as u32
    }

    /// The bytes the core wrote.
    ///
    /// # Safety
    /// `ptr` and `len` must be bytes the core wrote to what `alloc` returned.
    unsafe fn bytes<'a>(ptr: u32, len: u32) -> &'a [u8] {
        unsafe { std::slice::from_raw_parts(ptr as *const u8, len as usize) }
    }

    pub fn plugin(plugin: &Plugin) -> u32 {
        reply(&serde_json::to_vec(&plugin.manifest()).unwrap_or_default())
    }

    /// # Safety
    /// The pointers and lengths must be bytes the core wrote to what `alloc` returned.
    pub unsafe fn ask(plugin: &Plugin, name_ptr: u32, name_len: u32, args_ptr: u32, args_len: u32) -> u32 {
        let (name, args) = unsafe { (bytes(name_ptr, name_len), bytes(args_ptr, args_len)) };
        let (Ok(name), Ok(args)) = (std::str::from_utf8(name), serde_json::from_slice(args)) else { return 0 };
        match plugin.ask(name, &args).and_then(|answer| serde_json::to_vec(&answer).ok()) {
            Some(answer) => reply(&answer),
            None => 0,
        }
    }
}

/// Exports a `Plugin` over the ABI. Use it once, in the root of a `cdylib` crate. It writes
/// nothing when the crate is not built for wasm, so the crate's tests run natively.
#[macro_export]
macro_rules! export {
    ($plugin:expr) => {
        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn crusti_alloc(len: u32) -> u32 {
            $crate::abi::guest::alloc(len)
        }

        /// # Safety
        /// See `crusti_sdk::abi::guest::free`.
        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn crusti_free(ptr: u32, len: u32) {
            unsafe { $crate::abi::guest::free(ptr, len) }
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn crusti_plugin() -> u32 {
            $crate::abi::guest::plugin(&$plugin)
        }

        /// # Safety
        /// See `crusti_sdk::abi::guest::ask`.
        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn crusti_ask(name_ptr: u32, name_len: u32, args_ptr: u32, args_len: u32) -> u32 {
            unsafe { $crate::abi::guest::ask(&$plugin, name_ptr, name_len, args_ptr, args_len) }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_is_its_length_and_then_its_json() {
        let reply = framed(b"{\"a\":1}");
        assert_eq!(&reply[..4], &[7, 0, 0, 0]);
        assert_eq!(&reply[4..], b"{\"a\":1}");
        // What the core reads back: the JSON's length, and the whole reply's to free.
        assert_eq!(framing(reply[..4].try_into().unwrap()), (7, Some(reply.len() as u32)));
        assert_eq!(framing(*framed(b"").first_chunk().unwrap()), (0, Some(4)));
        assert_eq!(framing([0xff; 4]), (u32::MAX, None));
    }

    fn versions(of: &[&str]) -> Vec<String> {
        of.iter().map(|version| version.to_string()).collect()
    }

    #[test]
    fn before_one_only_the_same_version_is_compatible() {
        assert!(compatible("0.0.1", &versions(&["0.0.1"])));
        assert!(compatible("0.0.2", &versions(&["0.0.1", "0.0.2"])));
        for other in ["0.0.2", "0.1.0", "1.0.0", "0.0", "0.0.1.0", "", "a.b.c"] {
            assert!(!compatible("0.0.1", &versions(&[other])), "{other}");
        }
        assert!(!compatible("0.0.1", &[]));
        assert!(!compatible("nonsense", &versions(&["0.0.1"])));
    }

    #[test]
    fn from_one_a_major_version_only_grows() {
        // A plugin built for an older minor version still loads.
        assert!(compatible("1.2.0", &versions(&["1.0.0"])));
        assert!(compatible("1.2.0", &versions(&["1.2.5"])));
        // One built for a newer minor version, or another major version, does not.
        assert!(!compatible("1.2.0", &versions(&["1.3.0"])));
        assert!(!compatible("1.2.0", &versions(&["2.0.0"])));
        assert!(!compatible("2.0.0", &versions(&["1.9.0"])));
    }

    #[test]
    fn a_plugin_says_what_it_is_and_answers_what_it_lists() {
        static PLUGIN: Plugin = Plugin {
            name: "mine",
            needs: &["junit"],
            wants: &[],
            answers: &[("other/twice", |args| args["n"].as_i64().map(|n| Value::from(n * 2)))],
        };
        let manifest = PLUGIN.manifest();
        assert_eq!((manifest.abi, manifest.name.as_str(), manifest.needs, manifest.answers), (versions(&[VERSION]), "mine", versions(&["junit"]), versions(&["other/twice"])));
        assert_eq!(PLUGIN.ask("other/twice", &serde_json::json!({"n": 2})), Some(Value::from(4)));
        assert_eq!(PLUGIN.ask("other/twice", &serde_json::json!({})), None);
        assert_eq!(PLUGIN.ask("other/thrice", &serde_json::json!({"n": 2})), None);
        // A manifest from a plugin built before a field was added is still read.
        assert_eq!(serde_json::from_str::<Manifest>(r#"{"name": "old"}"#).unwrap().name, "old");
    }
}
