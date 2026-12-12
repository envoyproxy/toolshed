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
/// What the plugin keeps in the browser, by its key (`store`).
pub const KEPT: &str = "crusti/kept";

/// Every kind a manifest's `reads` can list.
pub const KINDS: [&str; 3] = [REPORTS, MONTHS, MINUTE];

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

/// Now, to the minute (`YYYY-MM-DDTHH:MM`). None until the core has said. Whatever reads it
/// is asked again each minute.
pub fn minute() -> Option<String> {
    match data::fetched::<String>(MINUTE, "") {
        Fetched::Loaded(minute) => Some(minute.to_string()),
        _ => None,
    }
}
