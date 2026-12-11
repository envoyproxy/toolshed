//! EngFlow as a plugin, which is only that it fills what it does of others.

use crusti::app::plugin::Plugin;

/// The plugin, which is nothing without JUnit, as what it fills is JUnit's.
pub fn plugin() -> Plugin {
    Plugin { name: "engflow", data: || {}, fills: super::fills, provides: || {}, widgets: &[], keeps: &[], receive: None, section: None, period: None, year: None, column: None, search: None }
}
