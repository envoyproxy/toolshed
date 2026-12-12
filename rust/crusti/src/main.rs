//! The site: the core, started with the plugins this build has, and the plugins it loads.

#[cfg(target_arch = "wasm32")]
fn main() {
    // JUnit and EngFlow are built on their own (`plugins.sh`) and loaded from beside the site.
    crusti::app::start(vec![crusti_oncall::app::plugin()]);
}

// The site is only built for the web: this is so that its tests build anywhere.
#[cfg(not(target_arch = "wasm32"))]
fn main() {}

#[cfg(test)]
mod tests {
    use crusti::model::{FILES, add_files};

    // The file source builds this table as the plugins register, from each plugin's `KEPT`,
    // and from the manifest of each plugin that is loaded. A clash panics the site at startup,
    // or leaves the loaded plugin out, so check the real paths here.
    #[test]
    fn the_files_of_the_plugins_do_not_overlap() {
        let mut table = FILES.to_vec();
        for (kind, files) in crusti_junit::KEPT.into_iter().chain(crusti_oncall::KEPT) {
            assert_eq!(add_files(&mut table, kind, files), Ok(()));
        }
    }
}
