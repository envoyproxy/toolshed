//! crusti: a site for the reports of postsubmit CI, which are kept in a bucket as JSON, and which
//! it is served from as well, or from elsewhere, as `config` says.
//!
//! What is read from the reports and worked out from them is in `model` and `route`, which have
//! nothing to do with the browser, and `app` is the pages, and `favicon` its icon. A plugin is
//! built on its own, against `crusti-sdk` only, and loaded as the site starts (`app::load`).
//! `app::plugin` is what the pages ask of the plugins, `view` what a plugin can ask the core
//! to show, and `ask` how plugins ask each other for things.

#[cfg(target_arch = "wasm32")]
pub mod app;
pub mod ask;
pub mod config;
pub mod favicon;
pub mod rules;
pub mod saving;
pub use crusti_sdk::{abi, chart, core, file, forge, labels, model, route, sift, slot, view};
