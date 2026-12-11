//! crusti: a site for the reports of postsubmit CI, which are kept in a bucket as JSON, and which
//! it is served from as well, or from elsewhere, as `config` says.
//!
//! What is read from the reports and worked out from them is in `model` and `route`, which have
//! nothing to do with the browser, and `app` is the pages, and `favicon` its icon. `cli` is the
//! rotation of who is on-call, and what they have to do, from the command line, as `oncall`,
//! which is not for the web.

#[cfg(target_arch = "wasm32")]
pub mod app;
pub mod chart;
#[cfg(not(target_arch = "wasm32"))]
pub mod cli;
pub mod config;
pub mod favicon;
pub mod forge;
pub mod model;
pub mod plugins;
pub mod route;
