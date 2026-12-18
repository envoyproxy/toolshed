//! The deps plugin as the core loads it. Its pages show the dependencies from its data files.
//! The core fetches the files and passes them in (`crusti_sdk::data`).

use super::views::{self, CLAIM, Section};
use super::{BAZEL, BAZEL_FILES};
use crusti_sdk::abi::{Plugin, answered};
use crusti_sdk::slot::{self, Crumb, Page};
use crusti_sdk::view::View;

/// The plugin's name.
pub const NAME: &str = "deps";

/// The plugin: the pages of the dependencies, and the badge in the header.
pub static PLUGIN: Plugin = Plugin {
    answers: &[(slot::PAGE, |args| answered(args, page)), (slot::CRUMBS, |args| answered(args, crumbs)), (slot::HEADER, |_| serde_json::to_value(views::badge()).ok())],
    data: &[(BAZEL.0, BAZEL_FILES.at)],
    section: Some((CLAIM.name, CLAIM.rest)),
    ..Plugin::named(NAME)
};

fn crumbs(of: &Page) -> Option<Vec<Crumb>> {
    let section = Section::asked(&of.query);
    Some(vec![("deps".to_string(), Some(Section::Dependencies.href())), (section.crumb().to_string(), None)])
}

fn page(of: &Page) -> Option<View> {
    Some(views::page(Section::asked(&of.query), &of.query, &of.today))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_names_the_section_and_its_file() {
        let manifest = PLUGIN.manifest();
        assert_eq!(manifest.name, NAME);
        assert_eq!(manifest.section.as_ref().map(|section| section.name.as_str()), Some("deps"));
        assert_eq!(manifest.data.iter().map(|data| (data.kind.as_str(), data.at.as_str())).collect::<Vec<_>>(), [("deps/bazel", "deps/bazel")]);
    }

    #[test]
    fn the_crumbs_say_which_page_it_is() {
        let of = |query: &[(&str, &str)]| Page { query: query.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect(), ..Page::default() };
        assert_eq!(crumbs(&of(&[])), Some(vec![("deps".into(), Some("#/deps".into())), ("dependencies".into(), None)]));
        assert_eq!(crumbs(&of(&[("view", "cves")])), Some(vec![("deps".into(), Some("#/deps".into())), ("CVEs".into(), None)]));
    }
}
