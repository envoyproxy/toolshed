//! What a crusti plugin is built against.
//!
//! - `view`: what a plugin asks the core to show. A plugin does not draw.
//! - `abi`: the interface between the core and a plugin that is built on its own, as a wasm
//!   module the core loads when the site starts.
//!
//! Nothing here touches the browser, and nothing here depends on the core. A plugin built on
//! its own depends on this crate only, so it carries no UI framework.

pub mod abi;
pub mod view;
