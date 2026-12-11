//! Whether the site is light or dark: as the browser prefers, or as chosen, which is kept in the
//! browser, and is set as the page loads (`index.html`), so that it is not shown otherwise first.

use super::window;
use leptos::prelude::*;

/// Where what was chosen is kept.
const KEY: &str = "ci-theme";

#[derive(Clone, Copy, PartialEq)]
enum Theme {
    /// As the browser prefers.
    Default,
    Light,
    Dark,
}

impl Theme {
    fn of(value: Option<String>) -> Theme {
        match value.as_deref() {
            Some("light") => Theme::Light,
            Some("dark") => Theme::Dark,
            _ => Theme::Default,
        }
    }

    fn value(self) -> Option<&'static str> {
        match self {
            Theme::Default => None,
            Theme::Light => Some("light"),
            Theme::Dark => Some("dark"),
        }
    }

    fn next(self) -> Theme {
        match self {
            Theme::Default => Theme::Light,
            Theme::Light => Theme::Dark,
            Theme::Dark => Theme::Default,
        }
    }

    fn symbol(self) -> &'static str {
        match self {
            Theme::Default => "◐",
            Theme::Light => "☀",
            Theme::Dark => "☾",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Theme::Default => "Light or dark, as your browser prefers: click for light",
            Theme::Light => "Light: click for dark",
            Theme::Dark => "Dark: click for as your browser prefers",
        }
    }
}

/// Where what is chosen in the browser is kept, if it can be.
pub(crate) fn storage() -> Option<web_sys::Storage> {
    window().local_storage().ok().flatten()
}

/// Shows the page as it is chosen, and keeps it.
fn choose(theme: Theme) {
    if let Some(root) = window().document().and_then(|document| document.document_element()) {
        let _ = match theme.value() {
            Some(value) => root.set_attribute("data-theme", value),
            None => root.remove_attribute("data-theme"),
        };
    }
    if let Some(storage) = storage() {
        let _ = match theme.value() {
            Some(value) => storage.set_item(KEY, value),
            None => storage.remove_item(KEY),
        };
    }
}

/// A button which goes from as the browser prefers, to light, to dark, and back.
pub fn switcher() -> impl IntoView {
    let theme = RwSignal::new(Theme::of(storage().and_then(|storage| storage.get_item(KEY).ok().flatten())));
    view! {
        <button class="theme" type="button" title=move || theme.get().title() aria-label=move || theme.get().title()
            on:click=move |_| {
                let next = theme.get_untracked().next();
                choose(next);
                theme.set(next);
            }>
            {move || theme.get().symbol()}
        </button>
    }
}
