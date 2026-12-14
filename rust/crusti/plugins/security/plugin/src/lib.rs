//! The security plugin in the form the site loads. Exports `PLUGIN` from
//! `crusti_security::plugin` over the ABI.

pub use crusti_security::plugin::PLUGIN;

crusti_sdk::export!(PLUGIN);
