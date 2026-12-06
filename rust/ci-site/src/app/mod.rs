//! The site, in the browser: its header, and which page is shown, from the URL.

mod failures;
mod fetch;
mod month;
mod runs;
mod search;
mod tests;
mod ui;
mod year;

use crate::route::Route;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

pub fn start() {
    console_error_panic_hook::set_once();
    mount_to_body(app);
}

fn window() -> web_sys::Window {
    web_sys::window().expect("a window")
}

fn current_route() -> Route {
    Route::parse(&window().location().hash().unwrap_or_default())
}

/// Now, in UTC, as the reports are.
fn today() -> String {
    String::from(js_sys::Date::new_0().to_iso_string())
}

fn this_year() -> i32 {
    today().get(..4).and_then(|year| year.parse().ok()).unwrap_or(2026)
}

fn app() -> impl IntoView {
    let stores = fetch::Stores::provide();
    let route = RwSignal::new(current_route());
    ui::open_elsewhere();
    let ready = RwSignal::new(false);
    spawn_local(async move {
        fetch::find_reports().await;
        ready.set(true);
    });
    // The branch whose badges are shown: the one in view, or main.
    let in_view = Memo::new(move |_| match route.get() {
        Route::Branch { branch, .. } | Route::Month { branch, .. } if !branch.is_empty() => branch,
        _ => "main".to_string(),
    });
    let on_change = Closure::<dyn Fn()>::new(move || {
        stores.forget_failed();
        route.set(current_route());
    });
    window().set_onhashchange(Some(on_change.as_ref().unchecked_ref()));
    on_change.forget();
    view! {
        <header>
            <a class="home" href="#/">
                <img class="logo" src="envoy.svg" alt="" width="32" height="24"/>
                "Envoy CI"
            </a>
            <nav class="crumbs">{move || ui::crumbs(&route.get())}</nav>
            {move || ui::badges(in_view.get())}
            {ui::search_box(route)}
        </header>
        <main>
            {move || if !ready.get() {
                view! { <p class="note">"Finding the reports…"</p> }.into_any()
            } else { match route.get() {
                Route::Year(year) => year::year_page(year.unwrap_or_else(this_year)),
                Route::Branch { year, branch } => year::branch_year_page(year, branch),
                Route::Test { target } => tests::test_page(target),
                Route::Search { query } => search::search_page(query),
                Route::Month { month, day, branch, runs } => month::month_page(month, day, branch, runs),
            }}}
        </main>
    }
}
