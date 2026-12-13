//! What a plugin reads of what the core has.
//!
//! A plugin that is built on its own lists each kind it reads here in its manifest's `reads`.
//! The core gives them as it gives the plugin's own data (`data`), and asks again whatever
//! read one when it changes.

use crate::data::{self, Fetched};
use crate::model::Report;

/// The report of a month, by the month (`YYYY-MM`).
pub const REPORTS: &str = "crusti/reports";
/// The months that have reports, as a list. Its key is empty.
pub const MONTHS: &str = "crusti/months";
/// Now, to the minute, in UTC (`YYYY-MM-DDTHH:MM`). Its key is empty.
pub const MINUTE: &str = "crusti/minute";
/// The order of the branches, as the site's configuration gives it: names and globs
/// (`model::branch_order`). Its key is empty.
pub const BRANCHES: &str = "crusti/branches";
/// The site's labels, and what has which (`labels`). Its key is empty.
pub const LABELS: &str = "crusti/labels";
/// What the plugin keeps in the browser, by its key (`store`).
pub const KEPT: &str = "crusti/kept";

/// Every kind a manifest's `reads` can list.
pub const KINDS: [&str; 5] = [REPORTS, MONTHS, MINUTE, BRANCHES, LABELS];

/// The report of a month.
pub fn report(month: &str) -> Fetched<Report> {
    data::fetched(REPORTS, month)
}

/// Whether the report had of a month is from before it last changed.
pub fn old_report(month: &str) -> bool {
    data::old(REPORTS, month)
}

/// The months that have reports. None until the core has said.
pub fn months() -> Option<std::rc::Rc<Vec<String>>> {
    match data::fetched(MONTHS, "") {
        Fetched::Loaded(months) => Some(months),
        _ => None,
    }
}

/// The order of the branches, as the site's configuration gives it, to pass to
/// `model::branch_order`. The default order (`model::BRANCHES`) until the core has said.
pub fn branches() -> Vec<String> {
    match data::fetched::<Vec<String>>(BRANCHES, "") {
        Fetched::Loaded(branches) => branches.to_vec(),
        _ => crate::model::default_branches(),
    }
}

/// Now, to the minute (`YYYY-MM-DDTHH:MM`). None until the core has said. Whatever reads it
/// is asked again each minute.
pub fn minute() -> Option<String> {
    match data::fetched::<String>(MINUTE, "") {
        Fetched::Loaded(minute) => Some(minute.to_string()),
        _ => None,
    }
}
