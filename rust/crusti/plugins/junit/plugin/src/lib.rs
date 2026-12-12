//! The JUnit plugin as the site loads it. It exports the plugin in `crusti_junit::plugin` over
//! the ABI.

pub use crusti_junit::plugin::PLUGIN;

crusti_sdk::export!(PLUGIN);
