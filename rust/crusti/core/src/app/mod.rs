//! The site, in the browser: its header, and which page is shown, from the URL.

mod controls;
mod days;
mod dialog;
mod download;
mod failures;
pub mod fetch;
pub mod files;
pub mod flash;
pub mod load;
mod live;
mod month;
mod pager;
pub mod pages;
pub mod plugin;
mod press;
pub mod render;
mod sifted;
pub mod store;
mod runs;
mod search;
mod source;
pub mod theme;
pub mod ui;
mod year;

use crate::route::Route;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

/// Starts the site and loads its plugins. The configuration can list them. Without a list,
/// every plugin shipped with the site loads (`load::listed`).
pub fn start() {
    console_error_panic_hook::set_once();
    // Where the data is is found first, as all that is on the page, the header too, is fetched
    // from there, from as soon as it is. Not with leptos' `spawn_local`, as what that runs on is
    // only started once something is mounted.
    wasm_bindgen_futures::spawn_local(async move {
        let listed = files::configure().await;
        let mut all: Vec<String> = Vec::new();
        for url in crate::config::plugins(&load::listed(), listed.as_deref()) {
            // The same file may be spelled another way, so the whole URLs are compared.
            if !all.iter().any(|other| load::whole(other) == load::whole(&url)) {
                all.push(url);
            }
        }
        let listed = all;
        crate::ask::on_ask(load::asked);
        mount_to_body(app);
        // Without the page waiting.
        wasm_bindgen_futures::spawn_local(load::load_all(listed));
    });
}

thread_local! {
    /// Where the page is, once the app has started.
    static ROUTE: std::cell::Cell<Option<RwSignal<Route>>> = const { std::cell::Cell::new(None) };
    /// What the app's own state is under, once it has started.
    static ROOT: std::cell::RefCell<Option<Owner>> = const { std::cell::RefCell::new(None) };
}

/// Runs something under the app, which has what is fetched and the time: for what runs after
/// the reader did something, outside of any page that is being drawn.
fn within<T>(run: impl FnOnce() -> T) -> T {
    match ROOT.with_borrow(Clone::clone) {
        Some(root) => root.with(run),
        None => run(),
    }
}

/// Reads where the page is again. `load` calls this when a plugin's section arrives or goes,
/// because the address may now be a page of it, or no longer be.
fn reroute() {
    if let Some(route) = ROUTE.get() {
        let now = current_route();
        if route.get_untracked() != now {
            route.set(now);
        }
    }
}

/// What is shown in place of the first page, if that is a section (`files::home`) whose plugin
/// has not arrived, or did not. Drawn again each time a plugin arrives.
fn awaits_home(home: &str) -> AnyView {
    load::asked();
    if load::loading() {
        return view! { <p class="note">"Loading…"</p> }.into_any();
    }
    view! { <p class="note">{format!("The first page of this site is \"{home}\", and no plugin that has been loaded has a page of that name.")}</p> }.into_any()
}

/// Whether the address may be a page of a section whose plugin has not arrived yet: it is
/// under a name a section could claim and none has, and the plugins are still being loaded.
/// The page waits for them, and does not show another page first.
fn awaits_section() -> bool {
    let hash = window().location().hash().unwrap_or_default();
    let path = hash.trim_start_matches('#').split('?').next().unwrap_or_default().trim_matches('/');
    let first = path.split('/').next().unwrap_or_default();
    if !crate::route::claimable(first) || pages::claims().iter().any(|claim| claim.name == first) {
        return false;
    }
    // Looked at again each time a plugin arrives, because it may be the one. Only a page
    // that is waiting is, so that no other page is drawn again when a plugin arrives.
    load::asked();
    load::loading()
}

fn window() -> web_sys::Window {
    web_sys::window().expect("a window")
}

/// Where the page is, of today if it is of `this-week`, `last-30-days`, `this-month` or
/// `this-year`, which are left in the URL so that it stays of the time it is looked at.
fn current_route() -> Route {
    let claims = pages::claims();
    Route::parse_among(&window().location().hash().unwrap_or_default(), &today()[..10], &claims).homed(files::home().as_deref(), &claims)
}

/// Now, in UTC, as the reports are.
pub fn today() -> String {
    String::from(js_sys::Date::new_0().to_iso_string())
}

/// Today (`YYYY-MM-DD`, UTC), as who is on-call is of it, and the minute
/// (`YYYY-MM-DDTHH:MM`), as how long what is to be done has waited is, which are looked at again
/// each minute, so that a page which is left open is of the time it is.
#[derive(Clone, Copy)]
struct Day(RwSignal<String>);

#[derive(Clone, Copy)]
struct Minute(RwSignal<String>);

impl Day {
    fn provide() {
        let day = RwSignal::new(today()[..10].to_string());
        let minute = RwSignal::new(today()[..16].to_string());
        provide_context(Day(day));
        provide_context(Minute(minute));
        CLOCK.set(Some((day, minute)));
        // Looked at as each minute starts, so that ages are kept up to date. No more often,
        // which would only wake the page: what arrives in the meantime looks itself (`look`).
        let each: Timed = Default::default();
        let again = each.clone();
        let wait = move || {
            // A little after the minute starts, as a timer may fire early.
            let left = 60_000 - (js_sys::Date::now() as i64).rem_euclid(60_000) + 50;
            if let Some(each) = again.borrow().as_ref() {
                let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(each.as_ref().unchecked_ref(), left as i32);
            }
        };
        let waits = wait.clone();
        *each.borrow_mut() = Some(Closure::new(move || {
            // The clock moving on redraws the page without new data.
            look(true);
            waits();
        }));
        wait();
    }
}

/// A function a timer calls, kept so that it can set the timer again itself.
type Timed = std::rc::Rc<std::cell::RefCell<Option<Closure<dyn Fn()>>>>;

thread_local! {
    /// The day and the minute, as the page was last told of them.
    static CLOCK: std::cell::Cell<Option<(RwSignal<String>, RwSignal<String>)>> = const { std::cell::Cell::new(None) };
}

/// Looks at the clock, and tells whoever reads the day or the minute if it has moved on.
/// Called as each minute starts, and when something arrives: what has just arrived may have
/// been made this minute, and nothing believes a time later than now. `quiet` is whether what
/// is drawn again should not flash, as when nothing but the clock has changed.
pub fn look(quiet: bool) {
    let Some((day, minute)) = CLOCK.get() else { return };
    let now = today();
    for (signal, now) in [(day, &now[..10]), (minute, &now[..16])] {
        if signal.get_untracked() != now {
            if quiet {
                flash::quiet();
            }
            signal.set(now.to_string());
        }
    }
}

/// Returns the URL of the page's icon. It is the default logo.
fn page_icon() -> Option<String> {
    let link = window().document().and_then(|document| document.query_selector(r#"link[rel~="icon"]"#).ok().flatten())?;
    link.get_attribute("href").filter(|href| !href.is_empty())
}

/// Shows the icon, as SVG, in place of the one the page has.
fn show_icon(svg: &str) {
    show_logo(&format!("data:image/svg+xml,{}", js_sys::encode_uri_component(svg)), false);
}

/// Sets the page's icon to a URL. `other` says the URL is a configured logo, which may not
/// be the kind of image the page declares for its own icon.
fn show_logo(href: &str, other: bool) {
    let link = window().document().and_then(|document| document.query_selector(r#"link[rel~="icon"]"#).ok().flatten());
    if let Some(link) = link {
        if other {
            let _ = link.remove_attribute("type");
        } else if href.starts_with("data:image/svg+xml") {
            let _ = link.set_attribute("type", "image/svg+xml");
        }
        let _ = link.set_attribute("href", href);
    }
}

/// Today, to those who are told when it is another day.
pub fn day() -> String {
    expect_context::<Day>().0.get()
}

/// Now, to the minute, to those who are told when it is another minute.
pub fn minute() -> String {
    expect_context::<Minute>().0.get()
}

pub fn this_year() -> i32 {
    today().get(..4).and_then(|year| year.parse().ok()).unwrap_or(2026)
}

fn app() -> impl IntoView {
    let stores = fetch::Stores::provide();
    Day::provide();
    ROOT.set(Owner::current());
    store::listen();
    let route = RwSignal::new(current_route());
    ROUTE.set(Some(route));
    ui::open_elsewhere();
    // A site whose first page is a section has none of CI's pages, and waits for no reports.
    let home = files::home();
    let has_ci = home.is_none();
    let ready = RwSignal::new(!has_ci);
    spawn_local(async move {
        fetch::find_listed().await;
        ready.set(true);
        fetch::watch(stores);
    });
    // The branch whose badges are shown: the one in view, or main.
    let in_view = Memo::new(move |_| match route.get() {
        Route::Branch { branch, .. } | Route::Month { branch, .. } | Route::Days { branch, .. } if !branch.is_empty() => branch,
        _ => "main".to_string(),
    });
    // The title and logo come from the configuration, and default to the page's own.
    let site = files::site();
    let document = window().document();
    let title = match site.title {
        Some(title) => {
            if let Some(document) = &document {
                document.set_title(&title);
            }
            title
        }
        None => document.as_ref().map(|document| document.title()).unwrap_or_default(),
    };
    let configured = site.logo.is_some();
    // A configured logo that cannot be loaded gives way to the page's own icon.
    let fallback = page_icon().filter(|_| configured);
    let no_logo = move |event: leptos::ev::ErrorEvent| {
        let image = event.target().and_then(|target| target.dyn_into::<web_sys::Element>().ok());
        if let (Some(image), Some(fallback)) = (image, &fallback)
            && image.get_attribute("src").as_deref() != Some(fallback.as_str())
        {
            let _ = image.set_attribute("src", fallback);
        }
    };
    let logo = site.logo.or_else(page_icon).unwrap_or_default();
    // An SVG logo gets a dot showing whether the branch in view is passing. The plain logo
    // is the icon until the SVG has been fetched, and stays the icon if it is not SVG.
    let drawn = RwSignal::new(None::<String>);
    if !logo.is_empty() {
        show_logo(&logo, configured);
        if has_ci {
            let logo = logo.clone();
            spawn_local(async move { drawn.set(files::text(&logo).await.filter(|logo| crate::favicon::is_svg(logo))) });
        }
    }
    if has_ci {
        Effect::new(move |_| {
            let status = fetch::badge(&in_view.get(), "status");
            if let Some(logo) = drawn.get() {
                show_icon(&crate::favicon::icon(&logo, status.loaded().map(|badge| badge.message.as_str())));
            }
        });
    }
    // Known before the first `hashchange`, which is told from it.
    ui::hash();
    // Going to another page, or another view of one, which is drawn afresh. What tables keep in
    // the query (`sift`) is not another view: changing only that sifts the tables again where
    // they are, and nothing else is drawn again or asked of the plugins. The searches and the
    // fragment the tables read are set before anything is drawn for them. The page left is let
    // go of first, and its tables, which are sifted only for their own page, are not sifted
    // again for the next as they go (`sifted::table`).
    let go = move |navigated: bool, was: String| {
        let hash = ui::location_hash();
        let now = current_route();
        let moved = now != route.get_untracked();
        let leaving = moved || crate::sift::page(&was) != crate::sift::page(&hash);
        // A section's page that is only shown otherwise, by its own controls and dialogs, stays:
        // it is asked for again (`pages::page`), and what changed of it is drawn.
        let stays = !moved && matches!(now, Route::Section { .. }) && ui::same_item_as(&was)(&hash);
        if leaving {
            if !stays {
                flash::left_page();
                render::left_page();
            }
            if moved {
                ui::left_path();
            }
            fetch::forget_listed();
            stores.forget_failed();
            if !stays {
                route.set(now);
            }
        }
        if navigated {
            sifted::navigated(&hash);
        }
        ui::set_hash(&hash);
        if !leaving || stays {
            flash::quiet();
        }
    };
    let on_change = Closure::<dyn Fn()>::new(move || {
        // One the core went to is drawn by now.
        let was = ui::hash().get_untracked();
        if was != ui::location_hash() {
            // The reader went there, as by Back or by typing it, and not by what is in a dialog.
            dialog::forget();
            go(true, was);
        }
    });
    // A fragment the core goes to is drawn at once, before its `hashchange`, if it has one.
    ui::on_gone_to(move |was| go(true, was));
    // A page of `this-week`, `last-30-days`, `this-month` or `this-year` is of the next as the
    // day is, as though gone to.
    Effect::new(move |_| {
        day();
        if current_route() != route.get_untracked() {
            go(false, ui::hash().get_untracked());
        }
    });
    window().set_onhashchange(Some(on_change.as_ref().unchecked_ref()));
    on_change.forget();
    press::listen();
    let hash = ui::hash();
    let own = Memo::new(move |_| crate::sift::page(&hash.get()));
    let (search_button, search_form) = has_ci.then(|| ui::search(route)).map(|search| (search.button, search.form)).unzip();
    view! {
        <header>
            <a class="home" href="#/">
                {(!logo.is_empty()).then(|| view! { <img class="logo" src=logo.clone() alt="" height="24" on:error=no_logo/> })}
                {title}
            </a>
            <nav class="crumbs">{move || {
                // A plugin's steps may be of how its page is filtered.
                // Read, as a memo that is only tracked is never worked out, and tells nothing.
                own.with(|_| ());
                let route = route.get();
                (has_ci || matches!(route, Route::Section { .. })).then(|| ui::crumbs(&route))
            }}</nav>
            {move || has_ci.then(|| ui::badges(in_view.get()))}
            <div class="tools">
                {pages::header()}
                {search_button}
                {theme::switcher()}
                {live::newer(stores.newer)}
            </div>
            {search_form}
        </header>
        <main>
            {move || {
                // Read first, so that this is drawn again when the address changes, whatever
                // is shown now.
                let route = route.get();
                if !ready.get() {
                view! { <p class="note">"Finding the reports…"</p> }.into_any()
            } else if let Some(home) = home.as_deref().filter(|_| !matches!(route, Route::Section { .. })) {
                awaits_home(home)
            } else if awaits_section() {
                view! { <p class="note">"Loading…"</p> }.into_any()
            } else { match route {
                Route::Year(year) => year::year_page(year.unwrap_or_else(this_year)),
                Route::Branch { year, branch } => year::branch_year_page(year, branch),
                Route::Search { query } => search::search_page(query),
                Route::Section { name, rest } => pages::page(&name, &rest),
                Route::Month { month, day, branch, runs } => month::month_page(month, day, branch, runs),
                Route::Days { window, end, branch } => days::days_page(window, end, branch),
            }}}}
        </main>
        <footer>
            {live::updated_line(stores)}
            {move || load::problems().into_iter().map(|problem| view! { <span class="problem">{problem}</span> }).collect_view()}
            <a class="crusti" href="https://github.com/envoyproxy/toolshed/tree/main/rust/crusti" title="crusti, in the toolshed">
                <span class="c">"c"</span><span class="rust">"rust"</span><span class="i">"i"</span>
            </a>
        </footer>
    }
}
