//! The site: the core, which loads the plugins beside it.

#[cfg(target_arch = "wasm32")]
fn main() {
    // Every plugin is built on its own (`plugins.sh`) and loaded from beside the site.
    crusti::app::start();
}

// The site is only built for the web: this is so that its tests build anywhere.
#[cfg(not(target_arch = "wasm32"))]
fn main() {}

#[cfg(test)]
mod tests {
    use crusti::model::{FILES, add_files};

    // The file source builds this table from the manifest of each plugin that is loaded. A
    // clash leaves the plugin out, so check the real paths here.
    #[test]
    fn the_files_of_the_plugins_do_not_overlap() {
        let mut table = FILES.to_vec();
        for (kind, files) in crusti_junit::KEPT.into_iter().chain(crusti_oncall::KEPT).chain(crusti_security::KEPT).chain(crusti_deps::KEPT) {
            assert_eq!(add_files(&mut table, kind, files), Ok(()));
        }
    }
}
