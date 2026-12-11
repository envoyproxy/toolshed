//! crusti: a site for the reports of postsubmit CI, which are kept in a bucket as JSON, and which
//! it is served from as well, or from elsewhere, as `config` says.
//!
//! What is read from the reports and worked out from them is in `model` and `route`, which have
//! nothing to do with the browser, and `app` is the pages, and `favicon` its icon. Plugins are
//! crates of their own, built against this one: `app::plugin` defines what a plugin is,
//! `view` what a plugin can ask the core to show, and `slot` the slots plugins offer each
//! other.

#[cfg(target_arch = "wasm32")]
pub mod app;
pub mod chart;
pub mod config;
pub mod favicon;
pub mod forge;
pub mod model;
pub mod route;
pub mod slot;
pub mod view;
