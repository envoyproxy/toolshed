//! The ABI between the core and a plugin that is built on its own.
//!
//! Such a plugin is a wasm module (`wasm32-unknown-unknown`, built as a `cdylib`). The core
//! fetches it as the site starts, instantiates it and calls what it exports. Everything that
//! crosses is JSON in the plugin's memory, so the two share no compiled code and need not be
//! built by the same compiler.
//!
//! # Version
//!
//! This is ABI `0.0.14` (`VERSION`). A plugin's manifest lists the ABI versions it works with,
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
//! - `crusti_data(of_ptr: u32, of_len: u32, ptr: u32, len: u32)`: gives the plugin something
//!   it reads. `of` is JSON: `{"kind": …, "key": …, "state": …}`, where the state is `loaded`,
//!   `missing`, `unreadable`, `failed` or `loading`. If it is `loaded`, the other bytes are
//!   the file, and `"old": true` says it is from before the file last changed, as it could
//!   not be fetched again or read since. The core frees both afterwards.
//! - `crusti_read() -> u32`: a reply holding what the plugin has read since this was last
//!   called, as a JSON list of `[kind, key]`, or 0 if it has read nothing.
//!
//! A reply is a pointer to a length (`u32`, little-endian) and then that many bytes of UTF-8
//! JSON. The core frees it with `crusti_free(ptr, 4 + length)`.
//!
//! An answer depends only on the request, its arguments, the data the plugin read to work it
//! out, and what other plugins answered it. The core keeps an answer and does not ask again
//! until one of those changes. A reply is at most 16 MiB (`REPLY_MOST`). A plugin that traps,
//! or whose reply the core cannot use, is stopped: it is not asked anything more. A reply to a
//! download's request that is too long is only refused (`Downloads`).
//!
//! # Data
//!
//! A plugin fetches nothing. Its manifest lists the kinds of data it reads, and where the
//! files of each are under the site's data: the file of `key` is `<at><key>.json`, or the kind
//! is the one file `<at>.json` if `at` does not end with a `/`. A key is
//! letters, digits, `-` and `_`. The plugin is told that anything else, and anything of a
//! kind that is not its own, is `missing`. Until the
//! plugin is given something it takes it to be `loading`. After each request the core calls
//! `crusti_read`. It fetches what the plugin read, gives it with `crusti_data`, and asks the
//! request again. It gives a file again when the file changes. `of` has `"old": true` if
//! the file changed and could not be fetched again, so what the plugin has is from before.
//!
//! A plugin reads what the core has in the same way, if its manifest lists the kind in
//! `reads` (`core`): the report of a month, the months that have reports, the order of the
//! branches, the site's labels (`crusti/labels`, `labels`), and the time to the minute.
//!
//! # Labels
//!
//! A site can have labels, which it puts on things that plugins have (`labels`). A plugin's
//! manifest lists the kinds of its things that can be labelled in `labelled`, each named for
//! the plugin as `<plugin>/<kind>`, and listed once. A plugin that reads `crusti/labels` is
//! given the site's labels, and what has which, of every plugin's things. The core fetches
//! them once, from `labels.json` under the site's data, whichever plugins read them. No
//! plugin's own data can be there.
//!
//! # What a plugin keeps
//!
//! A plugin keeps text in the browser under the keys its manifest lists in `keeps`
//! (`store`). A key may contain letters, digits, `-` and `_`. The core stores it as
//! `<prefix>.<plugin>.<key>`, where the prefix is the site's, so plugins do not share keys
//! with each other, or with another site on the same origin. It reads what is kept as data of the kind `crusti/kept`, and the core gives it
//! again when it changes, in this tab or another. It keeps something with `crusti.keep`.
//!
//! # Messages
//!
//! A link in a plugin's view can carry an `Action` named for the plugin. When the reader
//! follows the link, the core asks the plugin a request of that name, with a `slot::Message`,
//! if the plugin's manifest lists the name in `takes`. The answer is not used. When another
//! tab changes what the plugin keeps, the core asks `crusti/changed` in the same way. Only
//! the core sends a message: no plugin can ask another what is in its `takes`.
//!
//! # Downloads
//!
//! A plugin's view can have a button that saves a file the plugin builds
//! (`view::Node::Download`). Its `Action` is named for the plugin, and the plugin's manifest
//! lists the name in `takes`, or the button is drawn disabled. When the reader presses it, the
//! core asks the plugin a request of that name, with a `slot::Message`, as for a message, and
//! uses the answer: a `file::Saved`, which is `{"name": …, "mime": …, "text": …}` (or
//! `"base64"` in place of `"text"`), or `{"error": …}`. An object with `"error"` is why there
//! is no file, whatever else it has, and any other answer is not one the core can use. The
//! plugin builds the file only then. The answer is not kept, and the request is asked again
//! the next time the button is pressed.
//!
//! If the plugin has no answer, the core calls `crusti_read`, fetches what the plugin read,
//! gives it with `crusti_data`, and asks again, as it does for any request. It asks up to 8
//! times, and waits at most 30 seconds in all for what the plugin read to be fetched. It stops
//! sooner once the plugin answers, or once all it read has arrived or could not be fetched and
//! it still has no answer. So the request should have no side effects: the plugin may be
//! asked it up to 8 times for one press. Meanwhile the button says the file is being prepared,
//! and pressing it again does nothing. Leaving the page drops a file that is still being
//! prepared: nothing is saved, and the plugin is not asked again for it.
//!
//! The core then checks the file (`file::answer`): it has `text` or `base64` and not both, its
//! base64 is padded and canonical, and it is at most 8 MiB. It saves it under a name it makes
//! one a file can be saved as (`file::name`), without leaving the page, and tells the browser
//! its type (`file::mime`), or `application/octet-stream` if that is not a type, or is one a
//! browser runs script in. That only says what the file is: it does not make it safe to open.
//! If there is no file, the core says why beside the button. A reply to a download's request
//! that is longer than `REPLY_MOST` is refused as too long, without stopping the plugin; a
//! too-long reply to any other request still stops it. A `file::Saved` with a file the core
//! would save is never that long: a file larger than 8 MiB is written as why there is none,
//! its name and type are written as the core would make and check them, and text whose JSON
//! would be too long is written as base64.
//!
//! # Asking a plugin
//!
//! A plugin asks a request named for itself of every other plugin (`ask`), as JUnit asks
//! `junit/log-mark`. It asks a request named for another plugin of that plugin alone, if
//! its manifest lists that plugin in `needs` or `wants`, as on-call asks `junit/runs`.
//!
//! # Slots and a section
//!
//! The core asks a plugin for what it shows on CI's pages as requests named `crusti/…`
//! (`slot`). A plugin fills a slot by listing its request in `answers`. If it fills
//! `crusti/cell`, its manifest has the `column`. If it fills `crusti/page`, its manifest has
//! the `section`: the name its pages are under, as `#/<name>/…`.
//!
//! The core reads the manifest with `memory`, `crusti_plugin` and `crusti_free` alone, before it
//! looks for anything else. Those three stay as they are in every version, so that a core
//! can always tell which ABI a plugin is built for.
//!
//! # What a plugin imports
//!
//! - `crusti.ask(name_ptr: u32, name_len: u32, args_ptr: u32, args_len: u32, skip: u32) -> u32`:
//!   asks the other plugins a request (`ask`). It returns a reply holding the answer after
//!   the first `skip` answers, or 0 if there are no more. The core makes room for the reply
//!   with `crusti_alloc`, and the plugin frees it. The core calls `crusti_alloc` while the
//!   plugin is still in `crusti_ask`.
//! - `crusti.keep(key_ptr: u32, key_len: u32, value_ptr: u32, value_len: u32, soon: u32)`:
//!   keeps text in the browser under one of the plugin's keys. If `soon` is not 0 it is kept
//!   once the plugin has answered, which is how a plugin keeps something while it answers a
//!   request for a view.
//!
//! A plugin that imports anything else does not load. If all it imports is functions, the
//! core still reads its manifest first, so it can say which ABI the plugin is built for.
//!
//! # Writing a plugin
//!
//! Describe the plugin as a `Plugin` and export it with `export!`, which writes the exports
//! above:
//!
//! ```ignore
//! static PLUGIN: Plugin = Plugin { answers: &[("other/request", answer)], ..Plugin::named("mine") };
//! crusti_sdk::export!(PLUGIN);
//! ```

use serde::{Deserialize, Serialize};
pub use serde_json::{Value, to_vec};

/// How many bytes the length before a reply's JSON takes.
pub const PREFIX: u32 = 4;

/// The most bytes of JSON a reply can have. A longer one is not read.
pub const REPLY_MOST: u32 = 16 * 1024 * 1024;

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

/// What the core makes of a reply, from where it is, the length before its JSON (`prefix`),
/// how many bytes the plugin's memory has, and the most bytes of JSON it reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Read the `len` bytes of JSON after the prefix, then free the `all` bytes of the reply.
    Read { len: u32, all: u32 },
    /// It is in the memory, and has more JSON than the core reads: free the `all` bytes of it,
    /// unread.
    TooLong { all: u32 },
    /// Its length goes past the end of the memory, or past the most a number can say. It is
    /// not a reply, and nothing is freed, as how long it is is not known.
    Bad,
}

/// What the core makes of a reply at `ptr` (`Reply`).
pub fn reply(ptr: u32, prefix: [u8; PREFIX as usize], memory: u64, most: u32) -> Reply {
    let len = u32::from_le_bytes(prefix);
    let Some(all) = len.checked_add(PREFIX) else { return Reply::Bad };
    if ptr.checked_add(all).is_none_or(|end| u64::from(end) > memory) {
        return Reply::Bad;
    }
    if len > most { Reply::TooLong { all } } else { Reply::Read { len, all } }
}

/// The version of the ABI this crate has.
pub const VERSION: &str = "0.0.14";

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
    /// The messages it takes, by name. Each is named for the plugin, or is `crusti/changed`.
    /// A download's request is listed here too.
    pub takes: Vec<String>,
    /// The kinds of data it reads.
    pub data: Vec<Data>,
    /// The data that every page needs. The site's build reads this list and has the page
    /// fetch each entry while it loads. An entry is a kind of the plugin's own data, or
    /// `crusti/reports` if the plugin reads the reports. It means the file of a one-file
    /// kind, or this month's file of a kind that is a directory of months. `<kind>@last`
    /// means last month's file. Only a directory kind with one file per month (`<at><month>.json`)
    /// can be listed this way. The core ignores this list, so adding it did not change the ABI
    /// version.
    pub preload: Vec<String>,
    /// What it reads of what the core has (`core`), by kind.
    pub reads: Vec<String>,
    /// Its kinds of thing that can be labelled (`labels`), as `<plugin>/<kind>`, each once.
    pub labelled: Vec<String>,
    /// The keys of what it keeps in the browser (`store`). The keys are the plugin's own.
    pub keeps: Vec<String>,
    /// The section of the site that is its own, if it has one.
    pub section: Option<Section>,
    /// Its column of the table of commits, if it has one.
    pub column: Option<Column>,
}

/// A kind of data a plugin reads, and where it is under the site's data. If `at` ends with a
/// `/` it is a directory, and the file of `key` is `<at><key>.json`. If not, the kind is one
/// file, `<at>.json`, and its key is empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    pub kind: String,
    pub at: String,
}

/// A plugin's section of the site: all that is under `#/<name>`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Section {
    pub name: String,
    /// Whether there is something after the name. If so there has to be, and if not there
    /// cannot be.
    pub rest: bool,
}

/// A plugin's column of the table of commits: its heading, and the class of its cells.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Column {
    pub title: String,
    pub class: String,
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

/// Answers a request with what `with` makes of its arguments. There is no answer if the
/// arguments are not what the request takes, or `with` has none.
pub fn answered<A: serde::de::DeserializeOwned, T: Serialize>(args: &Value, with: fn(&A) -> Option<T>) -> Option<Value> {
    let args = A::deserialize(args).ok()?;
    serde_json::to_value(with(&args)?).ok()
}

/// A plugin that is built on its own.
pub struct Plugin {
    pub name: &'static str,
    /// The plugins it cannot work without.
    pub needs: &'static [&'static str],
    /// The plugins it does more with, and works without.
    pub wants: &'static [&'static str],
    /// The requests it answers, each by name.
    pub answers: &'static [(&'static str, Answer)],
    /// The messages it takes, each by name. What one returns is not used, but for a
    /// download's, which returns a `file::Saved`.
    pub takes: &'static [(&'static str, Answer)],
    /// The kinds of data it reads, each with where it is under the site's data: a directory
    /// that ends with a `/`, or one file without its `.json`.
    pub data: &'static [(&'static str, &'static str)],
    /// The data that every page needs, which the page fetches while it loads. Each entry is
    /// a kind, or `<kind>@last` for last month's file (see `Manifest::preload`).
    pub preload: &'static [&'static str],
    /// What it reads of what the core has (`core`), by kind.
    pub reads: &'static [&'static str],
    /// Its kinds of thing that can be labelled (`labels`), as `<plugin>/<kind>`, each once.
    pub labelled: &'static [&'static str],
    /// The keys of what it keeps in the browser (`store`).
    pub keeps: &'static [&'static str],
    /// The name its section of the site is under, and whether anything is after the name.
    pub section: Option<(&'static str, bool)>,
    /// The heading of its column of the table of commits, and the class of its cells.
    pub column: Option<(&'static str, &'static str)>,
}

impl Plugin {
    /// A plugin with a name and nothing else, to fill in.
    pub const fn named(name: &'static str) -> Plugin {
        Plugin { name, needs: &[], wants: &[], answers: &[], takes: &[], data: &[], preload: &[], reads: &[], labelled: &[], keeps: &[], section: None, column: None }
    }

    pub fn manifest(&self) -> Manifest {
        let names = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
        Manifest {
            abi: vec![VERSION.into()],
            name: self.name.into(),
            needs: names(self.needs),
            wants: names(self.wants),
            answers: self.answers.iter().map(|(name, _)| name.to_string()).collect(),
            takes: self.takes.iter().map(|(name, _)| name.to_string()).collect(),
            data: self.data.iter().map(|(kind, at)| Data { kind: kind.to_string(), at: at.to_string() }).collect(),
            preload: names(self.preload),
            reads: names(self.reads),
            labelled: names(self.labelled),
            keeps: names(self.keeps),
            section: self.section.map(|(name, rest)| Section { name: name.into(), rest }),
            column: self.column.map(|(title, class)| Column { title: title.into(), class: class.into() }),
        }
    }

    /// Its answer to a request, if it answers that request and has anything to say. A message
    /// it takes is asked the same way.
    pub fn ask(&self, name: &str, args: &Value) -> Option<Value> {
        self.answers.iter().chain(self.takes).find(|(answers, _)| *answers == name).and_then(|(_, answer)| answer(args))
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
        // No room is made for nothing, so there may be no pointer to it.
        if len == 0 {
            return &[];
        }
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

    /// Takes something the plugin reads from the core.
    ///
    /// # Safety
    /// The pointers and lengths must be bytes the core wrote to what `alloc` returned.
    pub unsafe fn data(of_ptr: u32, of_len: u32, ptr: u32, len: u32) {
        let (of, file) = unsafe { (bytes(of_ptr, of_len), bytes(ptr, len)) };
        let Ok(of) = serde_json::from_slice::<serde_json::Value>(of) else { return };
        let (Some(kind), Some(key), Some(state)) = (of["kind"].as_str(), of["key"].as_str(), of["state"].as_str()) else { return };
        let file = std::str::from_utf8(file).ok().map(str::to_string);
        // A file that is not text cannot be read.
        let given = crate::data::Given::from(state, file).unwrap_or(crate::data::Given::Unreadable);
        crate::data::give_as(kind, key, given, of["old"].as_bool().unwrap_or(false));
    }

    /// What the plugin has read since this was last called.
    pub fn read() -> u32 {
        let read = crate::data::read();
        if read.is_empty() {
            return 0;
        }
        reply(&serde_json::to_vec(&read).unwrap_or_default())
    }

    /// Takes a reply the core wrote to the plugin's memory, and frees it.
    ///
    /// # Safety
    /// `ptr` must be 0, or a reply the core wrote to what `alloc` returned for all of it.
    pub unsafe fn taken(ptr: u32) -> Option<serde_json::Value> {
        if ptr == 0 {
            return None;
        }
        let prefix = unsafe { bytes(ptr, super::PREFIX) };
        let (len, all) = super::framing(prefix.try_into().ok()?);
        let answer = serde_json::from_slice(unsafe { bytes(ptr + super::PREFIX, len) }).ok();
        unsafe { free(ptr, all?) };
        answer
    }

    /// Writes bytes to room of their own, for the core to read. Returns where, and how many.
    pub fn lent(bytes: &[u8]) -> (u32, u32) {
        let len = bytes.len() as u32;
        let ptr = alloc(len);
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len()) };
        (ptr, len)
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
            // What the plugin asks other plugins, and what it keeps, goes to the core.
            $crate::ask::host(__crusti_ask_others);
            $crate::store::host(__crusti_keep_it);
            unsafe { $crate::abi::guest::ask(&$plugin, name_ptr, name_len, args_ptr, args_len) }
        }

        /// # Safety
        /// See `crusti_sdk::abi::guest::data`.
        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn crusti_data(of_ptr: u32, of_len: u32, ptr: u32, len: u32) {
            unsafe { $crate::abi::guest::data(of_ptr, of_len, ptr, len) }
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn crusti_read() -> u32 {
            $crate::abi::guest::read()
        }

        #[cfg(target_arch = "wasm32")]
        #[link(wasm_import_module = "crusti")]
        unsafe extern "C" {
            #[link_name = "ask"]
            fn __crusti_ask(name_ptr: u32, name_len: u32, args_ptr: u32, args_len: u32, skip: u32) -> u32;
            #[link_name = "keep"]
            fn __crusti_keep(key_ptr: u32, key_len: u32, value_ptr: u32, value_len: u32, soon: u32);
        }

        /// Has the core keep something in the browser.
        #[cfg(target_arch = "wasm32")]
        fn __crusti_keep_it(key: &str, value: &str, soon: bool) {
            let key = $crate::abi::guest::lent(key.as_bytes());
            let value = $crate::abi::guest::lent(value.as_bytes());
            unsafe {
                __crusti_keep(key.0, key.1, value.0, value.1, u32::from(soon));
                $crate::abi::guest::free(key.0, key.1);
                $crate::abi::guest::free(value.0, value.1);
            }
        }

        /// Asks the other plugins a request, through the core.
        #[cfg(target_arch = "wasm32")]
        fn __crusti_ask_others(name: &str, args: &$crate::abi::Value, skip: u32) -> Option<$crate::abi::Value> {
            let name = $crate::abi::guest::lent(name.as_bytes());
            let args = $crate::abi::guest::lent(&$crate::abi::to_vec(args).ok()?);
            // Nothing of the plugin's is borrowed here, because the core calls `crusti_alloc`
            // before this returns.
            let answer = unsafe { __crusti_ask(name.0, name.1, args.0, args.1, skip) };
            unsafe {
                $crate::abi::guest::free(name.0, name.1);
                $crate::abi::guest::free(args.0, args.1);
                $crate::abi::guest::taken(answer)
            }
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
    fn a_reply_is_read_refused_or_not_one_by_its_length() {
        let prefix = |len: u32| len.to_le_bytes();
        // In the memory, and short enough: read, then freed with its prefix.
        assert_eq!(reply(100, prefix(10), 1000, 50), Reply::Read { len: 10, all: 14 });
        assert_eq!(reply(100, prefix(0), 104, 50), Reply::Read { len: 0, all: 4 });
        assert_eq!(reply(100, prefix(50), 154, 50), Reply::Read { len: 50, all: 54 });
        // In the memory, and too long: freed, unread.
        assert_eq!(reply(100, prefix(51), 1000, 50), Reply::TooLong { all: 55 });
        assert_eq!(reply(100, prefix(51), 155, 50), Reply::TooLong { all: 55 });
        // Past the end of the memory, by one byte or by far: not a reply, and not freed.
        assert_eq!(reply(100, prefix(51), 154, 50), Reply::Bad);
        assert_eq!(reply(100, prefix(10), 113, 50), Reply::Bad);
        assert_eq!(reply(100, prefix(0x00ff_ffff), 65536, REPLY_MOST), Reply::Bad);
        // A length, or an end, past what a number can say.
        assert_eq!(reply(100, prefix(u32::MAX), u64::MAX, u32::MAX), Reply::Bad);
        assert_eq!(reply(100, prefix(u32::MAX - 3), u64::MAX, u32::MAX), Reply::Bad);
        assert_eq!(reply(u32::MAX - 3, prefix(0), u64::MAX, 50), Reply::Bad);
        assert_eq!(reply(u32::MAX - 4, prefix(0), u64::MAX, 50), Reply::Read { len: 0, all: 4 });
        // The most there is, in a memory of 4 GiB.
        assert_eq!(reply(0, prefix(u32::MAX - 4), 1 << 32, REPLY_MOST), Reply::TooLong { all: u32::MAX });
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
    fn a_message_is_taken_like_a_request_and_listed_apart() {
        let plugin = Plugin { takes: &[("mine/look", |args| Some(args.clone()))], ..Plugin::named("mine") };
        let manifest = plugin.manifest();
        assert!(manifest.answers.is_empty());
        assert_eq!(manifest.takes, ["mine/look"]);
        assert_eq!(plugin.ask("mine/look", &Value::from(1)), Some(Value::from(1)));
    }

    #[test]
    fn a_plugin_says_what_it_is_and_answers_what_it_lists() {
        static PLUGIN: Plugin = Plugin {
            needs: &["junit"],
            answers: &[("other/twice", |args| args["n"].as_i64().map(|n| Value::from(n * 2)))],
            data: &[("mine/things", "mine/things/")],
            section: Some(("mine", true)),
            column: Some(("Mine", "mine")),
            ..Plugin::named("mine")
        };
        let manifest = PLUGIN.manifest();
        assert_eq!((manifest.abi, manifest.name.as_str(), manifest.needs, manifest.answers), (versions(&[VERSION]), "mine", versions(&["junit"]), versions(&["other/twice"])));
        assert_eq!(manifest.data, [Data { kind: "mine/things".into(), at: "mine/things/".into() }]);
        assert_eq!(manifest.section, Some(Section { name: "mine".into(), rest: true }));
        assert_eq!(manifest.column, Some(Column { title: "Mine".into(), class: "mine".into() }));
        assert_eq!(Plugin::named("bare").manifest(), Manifest { abi: versions(&[VERSION]), name: "bare".into(), ..Manifest::default() });
        assert_eq!(PLUGIN.ask("other/twice", &serde_json::json!({"n": 2})), Some(Value::from(4)));
        assert_eq!(PLUGIN.ask("other/twice", &serde_json::json!({})), None);
        assert_eq!(PLUGIN.ask("other/thrice", &serde_json::json!({"n": 2})), None);
        // A manifest from a plugin built before a field was added is still read.
        assert_eq!(serde_json::from_str::<Manifest>(r#"{"name": "old"}"#).unwrap().name, "old");
    }
}
