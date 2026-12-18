//! The dependencies of a repository built with bazel, as Envoy is: each bazel module it depends
//! on, which of its `MODULE.bazel` files pin it and to what, and what the repository's own list
//! of them (`bazel/deps.yaml`) says of it. `crusti-deps bazel` builds the plugin's data file from
//! a checkout, and the plugin shows it as a table, with the modules whose pins disagree picked
//! out.
//!
//! This is the first part of a plugin for the work of keeping dependencies up to date. What is
//! newer, the pull requests that bump them, and the CVEs on each branch come later.

#[cfg(not(target_arch = "wasm32"))]
pub mod bazel;
#[cfg(not(target_arch = "wasm32"))]
pub mod cli;
pub mod plugin;
pub mod views;

use crusti_sdk::model::{Files, Kind, Named};
use serde::{Deserialize, Serialize};

/// The bazel modules data kind. All of them are in one file.
pub const BAZEL: Kind = Kind("deps/bazel");
/// Where the bazel modules file is under the site's data.
pub const BAZEL_FILES: Files = Files { at: "deps/bazel", named: Named::One };
/// The plugin's data kinds, and where the files of each kind are.
pub const KEPT: [(Kind, Files); 1] = [(BAZEL, BAZEL_FILES)];

/// The version of the format of the bazel modules file. The site reads only this version, so the
/// job that writes the file and the site have to use the same version of the plugin. A field
/// that is added does not change it: the site reads a file with fields it does not know.
pub const SCHEMA: u32 = 1;

/// The bazel modules of a repository, as `crusti-deps bazel` writes them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bazel {
    pub schema: u32,
    /// When they were collected (`YYYY-MM-DDTHH:MM:SSZ`).
    pub collected: String,
    /// The `MODULE.bazel` files that were read, by their paths in the checkout.
    pub files: Vec<String>,
    /// Each module, by name.
    pub modules: Vec<Module>,
}

/// A bazel module that the repository depends on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Module {
    pub name: String,
    /// Each file that depends on it, and what it pins it to.
    pub pins: Vec<Pin>,
    /// What the repository's list of its dependencies says of it, if it is listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listed: Option<Listed>,
}

/// What a `MODULE.bazel` file pins a module to: the version of its `bazel_dep`, and the version
/// of its `single_version_override`, which bazel uses in place of every other, if it has one.
/// Each is only a version written as a string: one in a variable, or not given, is none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pin {
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overridden: Option<String>,
    /// Where bazel takes the module from in place of a registry, if it does: `local` for a
    /// path (`local_path_override`, or a module of the repository itself), `git`
    /// (`git_override`) or `archive` (`archive_override`). It then has no version that counts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Whether it is a dependency only for the repository's own development.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dev: bool,
}

impl Pin {
    /// The version bazel uses for the module, as far as this file says. None for one taken
    /// from elsewhere than a registry.
    pub fn used(&self) -> Option<&str> {
        if self.source.is_some() {
            return None;
        }
        self.overridden.as_deref().or(self.version.as_deref())
    }

    /// Whether its version is not known: it is from a registry, and neither its `bazel_dep` nor
    /// its `single_version_override` gives a version written as a string, as one in a
    /// variable is not, or gives one at all.
    pub fn unknown(&self) -> bool {
        self.source.is_none() && self.used().is_none()
    }
}

/// What the repository's list of its dependencies says of a module.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Listed {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub project: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// When the version pinned was released (`YYYY-MM-DD`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub released: String,
    /// What it is used for, as the list's categories name it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
}

impl Module {
    /// The versions bazel uses for it that are known, each once, in the order of the files. A
    /// pin taken from elsewhere than a registry has none.
    pub fn versions(&self) -> Vec<&str> {
        let mut versions: Vec<&str> = Vec::new();
        for version in self.pins.iter().filter_map(Pin::used) {
            if !versions.contains(&version) {
                versions.push(version);
            }
        }
        versions
    }

    /// What it is pinned to, as the table shows it: each version known, `?` if a pin's is not,
    /// and where it is taken from if not a registry (`Pin::source`).
    pub fn pinned(&self) -> Vec<String> {
        let mut pinned: Vec<String> = self.versions().into_iter().map(String::from).collect();
        let others = self.pins.iter().filter_map(|pin| if pin.unknown() { Some("?") } else { pin.source.as_deref() });
        for other in others {
            if !pinned.iter().any(|already| already == other) {
                pinned.push(other.to_string());
            }
        }
        pinned
    }

    /// Why its pins disagree, if they do: the files use different versions of it, or a file
    /// overrides the version its own `bazel_dep` asks for. Pins whose versions are not known,
    /// and those taken from elsewhere than a registry, are left out.
    pub fn mismatch(&self) -> Option<String> {
        let versions = self.versions();
        if versions.len() > 1 {
            return Some(format!("The files pin different versions: {}.", versions.join(", ")));
        }
        self.pins.iter().filter(|pin| pin.source.is_none()).find_map(|pin| match (&pin.version, &pin.overridden) {
            (Some(version), Some(overridden)) if version != overridden => Some(format!("{} asks for {version} and overrides it with {overridden}.", pin.file)),
            _ => None,
        })
    }
}
