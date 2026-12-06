//! A site for the reports of postsubmit CI, which are kept in a bucket as JSON, and which it is
//! served from as well.
//!
//! What is read from the reports and worked out from them is in `model` and `route`, which have
//! nothing to do with the browser, and `app` is the pages.

#[cfg(target_arch = "wasm32")]
pub mod app;
pub mod chart;
pub mod model;
pub mod route;
