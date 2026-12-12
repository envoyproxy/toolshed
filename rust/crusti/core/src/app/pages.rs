//! The sections of the site, which are the pages that are not of a branch, a date or a search,
//! as CI's own are: so far who is on-call, and a test target. Each claims what is under a name,
//! as `route::Claim`, and says what the page there is, where it is, as the steps to it, and what it
//! has in the header of every page, if anything. They are registered as the app starts, before
//! where the page is is first read. The section of a plugin that is loaded is registered when
//! the plugin arrives, and where the page is is then read again.

use crate::route::Claim;
use crate::view::View;
use leptos::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

pub use crate::slot::Crumb;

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

/// Says the steps to a page of a section, given what is after the section's name.
type Crumbs = dyn Fn(&str) -> Vec<Crumb>;

/// A section as it is kept: one a plugin built with the site registered, or one of a plugin
/// that was loaded.
#[derive(Clone)]
struct Kept {
    claim: Claim,
    page: Rc<dyn Fn(&str) -> View>,
    crumbs: Rc<Crumbs>,
    header: Option<fn() -> View>,
}

thread_local! {
    static SECTIONS: RefCell<Vec<Kept>> = const { RefCell::new(Vec::new()) };
}

/// Registers a section, which is then there for as long as the site is open. Not under a name
/// which is CI's own, or another's.
pub fn register(section: Section) {
    let name = section.claim.name;
    assert!(section.claim.allowed(), "{name} cannot be claimed");
    assert!(SECTIONS.with_borrow(|sections| sections.iter().all(|other| other.claim.name != name)), "{name} is claimed already");
    let Section { claim, page, crumbs, header } = section;
    SECTIONS.with_borrow_mut(|sections| sections.push(Kept { claim, page: Rc::new(page), crumbs: Rc::new(crumbs), header }));
}

/// Registers the section of a plugin that was loaded. It fails if the name cannot be claimed,
/// or is claimed already. It has nothing in the header.
pub fn register_loaded(claim: Claim, page: impl Fn(&str) -> View + 'static, crumbs: impl Fn(&str) -> Vec<Crumb> + 'static) -> Result<(), String> {
    free(claim)?;
    SECTIONS.with_borrow_mut(|sections| sections.push(Kept { claim, page: Rc::new(page), crumbs: Rc::new(crumbs), header: None }));
    Ok(())
}

/// Whether a plugin that was loaded can have a section: its name can be claimed, and is not
/// claimed already. If not, why.
pub fn free(claim: Claim) -> Result<(), String> {
    if !claim.allowed() {
        return Err(format!("its section's name, \"{}\", cannot be used", claim.name));
    }
    if SECTIONS.with_borrow(|sections| sections.iter().any(|other| other.claim.name == claim.name)) {
        return Err(format!("its section's name, \"{}\", is taken", claim.name));
    }
    Ok(())
}

/// Takes away the section of a plugin that was loaded and has stopped.
pub fn unregister(name: &str) {
    SECTIONS.with_borrow_mut(|sections| sections.retain(|section| section.claim.name != name));
}

fn section(name: &str) -> Option<Kept> {
    SECTIONS.with_borrow(|sections| sections.iter().find(|section| section.claim.name == name).cloned())
}

/// What is claimed, of where the site is.
pub fn claims() -> Vec<Claim> {
    SECTIONS.with_borrow(|sections| sections.iter().map(|section| section.claim).collect())
}

/// The page of a section, at what is after its name, or nothing if there is no such section.
pub fn page(name: &str, rest: &str) -> AnyView {
    if section(name).is_none() {
        return ().into_any();
    }
    // The section is found each time, because what draws this must not hold on to it.
    let (name, rest) = (name.to_string(), rest.to_string());
    super::render::live(move || section(&name).map(|section| (section.page)(&rest)).unwrap_or_default()).into_any()
}

/// The steps to a page of a section.
pub fn crumbs(name: &str, rest: &str) -> Vec<Crumb> {
    section(name).map_or_else(Vec::new, |section| (section.crumbs)(rest))
}

/// What the sections have in the header of every page, in the order they were registered.
pub fn header() -> impl IntoView {
    let sections: Vec<Kept> = SECTIONS.with_borrow(Clone::clone);
    // Each section's header has its own element, named for the section. The element is empty
    // until the section has something to show.
    sections
        .into_iter()
        .filter_map(|section| Some((section.claim.name, section.header?)))
        .map(|(name, header)| view! { <div class=format!("badges {name}")>{super::render::live(header)}</div> })
        .collect_view()
}
