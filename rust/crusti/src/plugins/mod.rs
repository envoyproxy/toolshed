//! Plugins: what is added to the site beside CI's own pages. Each has a directory of its own.
//!
//! A plugin's root module is browser-free, so it is tested natively. It holds what the plugin
//! reads, the slots it offers other plugins, and what it fills other plugins' slots with. Its
//! `app` module is browser-only: the pages, what it has for the slots on CI's pages, and the
//! `Plugin` it registers. A plugin with a command has it as `cli`, which is not built for the
//! web.
//!
//! `app::plugin` defines what a plugin is and how it is registered. `slot` defines the slots
//! plugins offer each other.

pub mod engflow;
pub mod junit;
pub mod oncall;
pub mod slot;

#[cfg(test)]
mod tests {
    use super::{junit, oncall};
    use crate::model::{FILES, add_files};

    // The file source builds this table as the plugins register, from each plugin's `KEPT`. A
    // clash panics the site at startup, so check the real paths here.
    #[test]
    fn the_files_of_the_plugins_do_not_overlap() {
        let mut table = FILES.to_vec();
        for (kind, files) in junit::KEPT.into_iter().chain(oncall::KEPT) {
            assert_eq!(add_files(&mut table, kind, files), Ok(()));
        }
    }
}
