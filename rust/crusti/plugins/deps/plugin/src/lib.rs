//! The deps plugin as the site loads it. It exports the plugin in `crusti_deps::plugin` over
//! the ABI.

pub use crusti_deps::plugin::PLUGIN;

crusti_sdk::export!(PLUGIN);
