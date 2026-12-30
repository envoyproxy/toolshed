//! The sections of the site, which are the pages that are not of a branch, a date or a search,
//! as CI's own are: so far who is on-call, and a test target. Each claims what is under a name,
//! as `route::Claim`, and says what the page there is, where it is, as the steps to it, and what it
//! has in the header of every page, if anything. A plugin's section is registered when the
//! plugin arrives, and where the page is is then read again.

use crate::route::{Claim, Route};
use crate::view::View;
use leptos::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub use crate::slot::Crumb;

/// Says the steps to a page of a section, given what is after the section's name.
type Crumbs = dyn Fn(&str) -> Vec<Crumb>;

/// A section as it is kept.
#[derive(Clone)]
struct Kept {
    claim: Claim,
    page: Rc<dyn Fn(&str) -> View>,
    crumbs: Rc<Crumbs>,
    header: Option<Rc<dyn Fn() -> View>>,
}

thread_local! {
    static SECTIONS: RefCell<Vec<Kept>> = const { RefCell::new(Vec::new()) };
}

/// The search of the top bar: a button, and the form the button drops down below the bar.
pub struct Search {
    pub button: AnyView,
    pub form: AnyView,
}

/// What has the first page of the site, and every page that is not a section's, as CI does
/// (`ci::register`). `icon` is given the logo, and may show another in its place. `badges` and
/// `search` are what it has in the bar.
#[derive(Clone, Copy)]
pub struct First {
    pub page: fn(&Route) -> AnyView,
    pub crumbs: fn(&Route) -> Vec<Crumb>,
    pub icon: fn(RwSignal<Route>, &str),
    pub badges: fn(RwSignal<Route>) -> AnyView,
    pub search: fn(RwSignal<Route>) -> Search,
}

thread_local! {
    static FIRST: Cell<Option<First>> = const { Cell::new(None) };
}

/// Gives the first page to what is built in. It is done before the site is drawn.
pub fn register_first(first: First) {
    FIRST.set(Some(first));
}

/// What has the first page, or nothing if that is a section (`files::home`).
pub fn first() -> Option<First> {
    FIRST.get()
}

/// Registers the section of a plugin. It fails if the name cannot be claimed,
/// or is claimed already. `header` is what it has in the header of every page, if anything.
pub fn register_loaded(claim: Claim, page: impl Fn(&str) -> View + 'static, crumbs: impl Fn(&str) -> Vec<Crumb> + 'static, header: Option<Rc<dyn Fn() -> View>>) -> Result<(), String> {
    free(claim)?;
    SECTIONS.with_borrow_mut(|sections| sections.push(Kept { claim, page: Rc::new(page), crumbs: Rc::new(crumbs), header }));
    Ok(())
}

/// Whether a plugin can have a section: its name can be claimed, and is not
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

/// Takes away the section of a plugin that has stopped.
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
    // It is asked for again as its own query changes, and not once it is left.
    let hash = super::sifted::page_hash();
    let own = Memo::new(move |_| hash.with(|hash| crate::sift::page(hash)));
    super::render::live(move || {
        // Read, as a memo that is only tracked is never worked out, and tells nothing.
        own.with(|_| ());
        section(&name).map(|section| (section.page)(&rest)).unwrap_or_default()
    })
    .into_any()
}

/// The steps to a page of a section.
pub fn crumbs(name: &str, rest: &str) -> Vec<Crumb> {
    section(name).map_or_else(Vec::new, |section| (section.crumbs)(rest))
}

/// What the sections have in the header of every page, in the order they were registered. It
/// is worked out again when a plugin arrives or stops.
pub fn header() -> impl IntoView {
    move || {
        provide_context(super::sifted::OutsidePage);
        super::load::asked();
        // Each section's header has its own element, named for the section. The element is
        // empty until the section has something to show.
        let names: Vec<&'static str> = SECTIONS.with_borrow(|sections| sections.iter().filter(|section| section.header.is_some()).map(|section| section.claim.name).collect());
        names
            .into_iter()
            .map(|name| {
                // The section is found each time, because what draws this must not hold on to it.
                let header = move || section(name).and_then(|section| section.header).map(|header| header()).unwrap_or_default();
                view! { <div class=format!("badges {name}")>{super::render::live(header)}</div> }
            })
            .collect_view()
    }
}
