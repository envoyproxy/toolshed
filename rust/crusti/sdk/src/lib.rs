//! What a crusti plugin is built against.
//!
//! - `view`: what a plugin asks the core to show. A plugin does not draw.
//! - `model`, `route`, `chart` and `forge`: the reports of CI as the core reads them, where
//!   each page of the site is, and what the core works out from them.
//! - `slot`: the places on CI's pages that a plugin can fill, and what it is given for each.
//! - `data`: the data a plugin reads. The core fetches it.
//! - `core`: what a plugin reads of what the core has, such as the reports and the time.
//! - `sift`: how the core sorts, filters and searches a table, and the query of the URL it
//!   keeps that in.
//! - `store`: what a plugin keeps in the browser.
//! - `file`: a file a plugin builds for the reader to save.
//! - `ask`: how a plugin asks other plugins for things.
//! - `abi`: the interface between the core and a plugin that is built on its own, as a wasm
//!   module the core loads when the site starts.
//!
//! Nothing here touches the browser, and nothing here depends on the core. A plugin built on
//! its own depends on this crate only, so it carries no UI framework.

pub mod abi;
pub mod ask;
pub mod chart;
pub mod core;
pub mod data;
pub mod file;
pub mod forge;
pub mod labels;
pub mod model;
pub mod route;
pub mod sift;
pub mod slot;
pub mod store;
pub mod text;
pub mod view;
