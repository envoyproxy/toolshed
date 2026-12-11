//! The sections of the site, which are the pages that are not of a branch, a date or a search,
//! as CI's own are: so far who is on-call, and a test target. Each claims what is under a name,
//! as `route::Claim`, and says what the page there is, where it is, as the steps to it, and what it
//! has in the header of every page, if anything. They are registered as the app starts, before
//! where the page is is first read.

use crate::route::Claim;
use crate::view::View;
use leptos::prelude::*;
use std::cell::RefCell;

/// A step to where a page is, and the link to it, if it is not the page.
pub type Crumb = (String, Option<String>);

#[derive(Clone, Copy)]
pub struct Section {
    pub claim: Claim,
    /// The page, at what is after its name. It is asked again when what the plugin read
    /// changes.
    pub page: fn(&str) -> View,
    /// The steps to it.
    pub crumbs: fn(&str) -> Vec<Crumb>,
    /// What it has in the header of every page. It is asked again when what the plugin read
    /// changes.
    pub header: Option<fn() -> View>,
}

thread_local! {
    static SECTIONS: RefCell<Vec<Section>> = const { RefCell::new(Vec::new()) };
}

/// Registers a section, which is then there for as long as the site is open. Not under a name
/// which is CI's own, or another's.
pub fn register(section: Section) {
    let name = section.claim.name;
    assert!(section.claim.allowed(), "{name} cannot be claimed");
    SECTIONS.with_borrow_mut(|sections| {
        assert!(sections.iter().all(|other| other.claim.name != name), "{name} is claimed already");
        sections.push(section);
    });
}

fn section(name: &str) -> Option<Section> {
    SECTIONS.with_borrow(|sections| sections.iter().find(|section| section.claim.name == name).copied())
}

/// What is claimed, of where the site is.
pub fn claims() -> Vec<Claim> {
    SECTIONS.with_borrow(|sections| sections.iter().map(|section| section.claim).collect())
}

/// The page of a section, at what is after its name, or nothing if there is no such section.
pub fn page(name: &str, rest: &str) -> AnyView {
    let Some(page) = section(name).map(|section| section.page) else { return ().into_any() };
    let rest = rest.to_string();
    super::render::live(move || page(&rest)).into_any()
}

/// The steps to a page of a section.
pub fn crumbs(name: &str, rest: &str) -> Vec<Crumb> {
    section(name).map_or_else(Vec::new, |section| (section.crumbs)(rest))
}

/// What the sections have in the header of every page, in the order they were registered.
pub fn header() -> impl IntoView {
    let sections: Vec<Section> = SECTIONS.with_borrow(Clone::clone);
    // Each section's header has its own element, named for the section. The element is empty
    // until the section has something to show.
    sections
        .into_iter()
        .filter_map(|section| Some((section.claim.name, section.header?)))
        .map(|(name, header)| view! { <div class=format!("badges {name}")>{super::render::live(header)}</div> })
        .collect_view()
}
