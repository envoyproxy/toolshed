//! The on-call plugin as the site loads it. It exports the plugin in `crusti_oncall::plugin`
//! over the ABI.

pub use crusti_oncall::plugin::PLUGIN;

crusti_sdk::export!(PLUGIN);
