//! The controls of a view (`Node::Filters`): lists, text fields, check boxes and buttons.
//!
//! A control of a row that stays (`render::each`) is the same element for as long as the row has
//! it: it is known by its kind, and its `param`, its label, or for a button its place (`Of::id`).
//! What the view now says of it is put in it. So what the reader is typing, an open list and the
//! focus are not disturbed by an answer to something else. What it shows is not written over
//! what the reader has typed and not yet sent.
//!
//! A control with an action shows what the reader chose until a view answers it (`hold`).

use super::{plugin, press, render, sifted, ui};
use crate::rules::{self, Held};
use crate::sift;
use crate::view::{Action, Control, Icon, check_value, checked_by};
use leptos::html;
use leptos::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use wasm_bindgen::JsCast;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    Text,
    Check,
    Choice,
    Button,
}

/// A control as the view says it, whatever its kind.
#[derive(Clone, Debug, PartialEq)]
struct Of {
    kind: Kind,
    label: String,
    /// What the view says it has: a text, a value, or whether it is ticked.
    said: String,
    act: Option<Action>,
    param: Option<String>,
    /// Whether it is drawn disabled: it has nothing to do, or a `param` that cannot be used.
    unused: bool,
    placeholder: String,
    icon: Option<Icon>,
    options: Vec<(String, String)>,
    default: bool,
    chosen: bool,
    hidden: bool,
}

impl Of {
    fn new(control: Control) -> Of {
        let none = Of {
            kind: Kind::Text,
            label: String::new(),
            said: String::new(),
            act: None,
            param: None,
            unused: false,
            placeholder: String::new(),
            icon: None,
            options: Vec::new(),
            default: false,
            chosen: false,
            hidden: false,
        };
        let of = match control {
            Control::Text { label, value, placeholder, act, param, icon } => Of { kind: Kind::Text, label, said: value, placeholder, act, param, icon, ..none },
            Control::Check { label, checked, act, param, default } => Of { kind: Kind::Check, label, said: checked.to_string(), act, param, default, ..none },
            Control::Choice { label, options, chosen, act, param } => Of { kind: Kind::Choice, label, options, said: chosen, act, param, ..none },
            Control::Button { text, title, act, chosen, hidden } => Of { kind: Kind::Button, label: text, placeholder: title, act, chosen, hidden, ..none },
        };
        let bad = of.param.as_ref().is_some_and(|param| !sift::named(param));
        let param = of.param.filter(|_| !bad);
        Of { unused: bad || (of.act.is_none() && param.is_none()), param, ..of }
    }

    /// What it is known by in its row, with its place among those that are the same: a button
    /// only by that place, as its label may say what pressing it does next.
    fn id(&self) -> String {
        if self.kind == Kind::Button { String::new() } else { self.keep() }
    }

    /// What it is given the focus back as, if it is drawn afresh.
    fn keep(&self) -> String {
        let kind = match self.kind {
            Kind::Text => "text",
            Kind::Check => "check",
            Kind::Choice => "choice",
            Kind::Button => "button",
        };
        sifted::kept(&["control", kind, self.param.as_deref().unwrap_or(&self.label)])
    }

    /// What a choice in it is held for (`hold`): the control, and what it sends.
    fn holds(&self) -> Option<String> {
        let act = self.act.as_ref().filter(|_| self.param.is_none() && !self.unused)?;
        Some(sifted::kept(&[&self.keep(), &act.name, &act.args.to_string()]))
    }
}

/// Each control with what it is known by in the row (`Of::id`).
fn named(controls: Vec<Control>) -> Vec<((String, usize), Of)> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let named = controls.into_iter().map(Of::new).map(|of| {
        let count = seen.entry(of.id()).or_default();
        *count += 1;
        ((of.id(), *count), of)
    });
    named.collect()
}

/// Draws a row of controls, and what its `data-filtered` says, each control on its own.
pub fn row(of: Memo<(Vec<Control>, String)>) -> AnyView {
    let all = Memo::new(move |_| named(of.with(|(controls, _)| controls.clone())));
    // Changing one of these changes what the page is filtered by, and not which page it is.
    Effect::new(move |_| all.with(|all| ui::filters_by(all.iter().filter_map(|(_, of)| of.param.clone()))));
    let each = move || all.with(|all| all.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>());
    view! {
        <div class="filters" data-filtered=move || of.with(|(_, query)| query.clone())>
            <For
                each=each
                key=|id| id.clone()
                children=move |id| {
                    let first = all.with_untracked(|all| all.iter().find(|(at, _)| *at == id).map(|(_, of)| of.clone()));
                    // One the view no longer has is as it was until it is taken off.
                    first.map(|first| control(Memo::new(move |was: Option<&Of>| all.with(|all| all.iter().find(|(at, _)| *at == id).map(|(_, of)| of.clone())).or_else(|| was.cloned()).unwrap_or_else(|| first.clone()))))
                }
            />
        </div>
    }
    .into_any()
}

fn control(of: Memo<Of>) -> AnyView {
    sifted::keep_focus();
    match of.with_untracked(|of| of.kind) {
        Kind::Button => button(of),
        kind => field(of, kind),
    }
}

fn button(of: Memo<Of>) -> AnyView {
    let class = move || of.with(|of| render::classes(&[if of.chosen { "chosen" } else { "" }, if of.hidden { "hidden" } else { "" }]));
    let title = move || of.with(|of| Some(of.placeholder.clone()).filter(|title| !title.is_empty()));
    let act = move || of.with_untracked(|of| of.act.clone().filter(|_| !of.hidden));
    // What it would have sent as the reader pressed it: an answer that comes before they let go
    // does not change what they do. What they typed just before does (`press::changed`).
    let seen = Rc::new(RefCell::new(None));
    let down = {
        let seen = seen.clone();
        move |_| drop(seen.replace(act()))
    };
    let press = move |event: web_sys::MouseEvent| {
        // A key's press is told as a click alone, of none.
        let pressed = if event.detail() > 0 { seen.take() } else { None }.filter(|_| !press::changed());
        if let Some(act) = pressed.or_else(act) {
            plugin::send(&act.name, &act.args);
        }
    };
    view! { <button class=class title=title disabled=move || of.with(|of| of.unused) data-keep=move || of.with(Of::keep) on:mousedown=down on:click=press>{move || of.with(|of| of.label.clone())}</button> }.into_any()
}

/// A field's element: what it has is read and written the same way whatever its kind.
#[derive(Clone)]
enum Field {
    Input(web_sys::HtmlInputElement),
    Box(web_sys::HtmlInputElement),
    List(web_sys::HtmlSelectElement),
}

impl Field {
    fn of(event: &web_sys::Event, kind: Kind) -> Option<Field> {
        let target = event.target()?;
        match kind {
            Kind::Choice => target.dyn_into().ok().map(Field::List),
            Kind::Check => target.dyn_into().ok().map(Field::Box),
            _ => target.dyn_into().ok().map(Field::Input),
        }
    }

    fn element(&self) -> &web_sys::Element {
        match self {
            Field::Input(input) | Field::Box(input) => input.unchecked_ref(),
            Field::List(list) => list.unchecked_ref(),
        }
    }

    fn has(&self) -> String {
        match self {
            Field::Input(input) => input.value(),
            Field::Box(input) => input.checked().to_string(),
            Field::List(list) => list.value(),
        }
    }

    fn show(&self, text: &str) {
        if self.has() == text {
            return;
        }
        match self {
            Field::Input(input) => input.set_value(text),
            Field::Box(input) => input.set_checked(text == "true"),
            Field::List(list) => list.set_value(text),
        }
    }
}

/// A list, a text field or a check box.
fn field(of: Memo<Of>, kind: Kind) -> AnyView {
    let hash = sifted::page_hash();
    // What the view says it has. With a query name, a box is as the query says, or its default.
    let said = Memo::new(move |_| {
        of.with(|of| match &of.param {
            Some(name) if kind == Kind::Check => hash.with(|hash| checked_by(crate::route::query(hash).iter().find(|(at, _)| at == name).map(|(_, value)| value.as_str()), of.default)).to_string(),
            _ => of.said.clone(),
        })
    });
    let keep = Memo::new(move |_| of.with(Of::keep));
    let holds = Memo::new(move |_| of.with(Of::holds));
    let page = Memo::new(move |_| hash.with(|hash| sift::page(hash)));
    // What it shows: what the reader chose, while that is held, else what the view says.
    let showing = Memo::new(move |_| {
        let chosen = holds.with(|holds| {
            let holds = holds.as_ref()?;
            held().with(|held| said.with(|said| page.with(|page| rules::shown(held.get(holds), said, ui::same_item_as(page)).map(str::to_string))))
        });
        chosen.unwrap_or_else(|| said.get())
    });
    // What was held is let go of as a view answers it, so that it does not come back if the
    // view later says again what it did then.
    Effect::new(move |_| {
        let Some(holds) = holds.get() else { return };
        let answered = held().with(|held| held.get(&holds).is_some_and(|was| said.with(|said| page.with(|page| rules::shown(Some(was), said, ui::same_item_as(page)).is_none()))));
        if answered {
            held().update(|held| drop(held.remove(&holds)));
        }
    });
    let (list, input) = (NodeRef::<html::Select>::new(), NodeRef::<html::Input>::new());
    // Whether the reader has typed in it and not sent that.
    let typed = Rc::new(Cell::new(false));
    let change = {
        let typed = typed.clone();
        move |event: web_sys::Event| {
            typed.set(false);
            let Some(field) = Field::of(&event, kind) else { return };
            let chosen = field.has();
            // Once the reader lets go of what they left it to press, if they did.
            press::settled(move || {
                let Some(of) = of.try_get_untracked() else { return };
                if ui::in_closed_dialog(field.element()) {
                    // What was done in a dialog that closed is dropped, and so is what was typed in
                    // a field that is taken off, which its browser tells as a change.
                    field.show(&showing.get_untracked());
                    return;
                }
                let Of { param, act, default, .. } = &of;
                match (param, act) {
                    (Some(name), _) if kind == Kind::Check => set_param(name, check_value(chosen == "true", *default), field.element()),
                    (Some(name), _) => set_param(name, &chosen, field.element()),
                    (None, Some(act)) => {
                        if let Some(holds) = of.holds() {
                            hold(holds, of.keep(), chosen.clone(), said.get_untracked());
                        }
                        send_with(act, if kind == Kind::Check { (chosen == "true").into() } else { chosen.into() });
                    }
                    (None, None) => {}
                }
            });
        }
    };
    let typing = {
        let typed = typed.clone();
        move |_: web_sys::Event| typed.set(kind == Kind::Text)
    };
    // Left as it was, with nothing to send, it shows what it would have meanwhile.
    let left = {
        let typed = typed.clone();
        move |event: web_sys::FocusEvent| {
            if typed.replace(false)
                && let Some(field) = Field::of(&event, kind)
            {
                field.show(&showing.get_untracked());
            }
        }
    };
    // Looked at again after another place is gone to: if the reader goes back before the page has
    // followed a change, what the view says never changed, and what the control has did. Also as
    // its options change, which are drawn before this.
    Effect::new(move |_| {
        sifted::followed();
        of.with(|_| ());
        let showing = showing.get();
        let field = match kind {
            Kind::Choice => list.get().map(Field::List),
            Kind::Check => input.get().map(Field::Box),
            _ => input.get().map(Field::Input),
        };
        if let Some(field) = field.filter(|_| !typed.get()) {
            field.show(&showing);
        }
    });
    let unused = move || of.with(|of| of.unused);
    // A control with a query name goes to another place as it changes.
    let navigates = move || of.with(|of| of.param.is_some().then_some(""));
    let label = move || of.with(|of| of.label.clone());
    match kind {
        Kind::Choice => {
            let options = move || of.with(|of| of.options.iter().map(|(value, label)| view! { <option value=value.clone()>{label.clone()}</option> }).collect_view());
            view! { <select node_ref=list aria-label=label disabled=unused data-keep=keep data-navigates=navigates on:change=change>{options}</select> }.into_any()
        }
        Kind::Check => view! {
            <label class="field check">
                <input node_ref=input type="checkbox" disabled=unused data-keep=keep data-navigates=navigates on:change=change/>
                <span class="label">{label}</span>
            </label>
        }
        .into_any(),
        _ => {
            let iconed = move || of.with(|of| of.icon.is_some());
            let icon = Memo::new(move |_| of.with(|of| of.icon.clone()));
            view! {
                <label class="field" class:iconed=iconed>
                    {move || icon.get().map(render::icon)}
                    <span class=move || if iconed() { "visually-hidden" } else { "label" }>{label}</span>
                    <input
                        node_ref=input
                        type="text"
                        placeholder=move || of.with(|of| Some(of.placeholder.clone()).filter(|placeholder| !placeholder.is_empty()))
                        disabled=unused
                        data-keep=keep
                        data-navigates=navigates
                        on:input=typing
                        on:change=change
                        on:blur=left
                    />
                </label>
            }
            .into_any()
        }
    }
}

/// Sends an action with what was chosen added to its arguments, as `value`.
pub(super) fn send_with(act: &Action, value: serde_json::Value) {
    let mut args = act.args.clone();
    if args.is_null() {
        args = serde_json::json!({});
    }
    if let Some(args) = args.as_object_mut() {
        args.insert("value".into(), value);
    }
    plugin::send(&act.name, &args);
}

/// Goes to this page with the query name set to the value, or taken out if it is empty, from
/// the URL with what is typed in the search boxes, and every paged table on its first page, as
/// `ui::go_to` does from the control. Whatever the reader is on then has the focus on the page
/// gone to.
fn set_param(name: &str, value: &str, from: &web_sys::Element) {
    let hash = sifted::with_typed(ui::location_hash());
    sifted::carry_focus(None);
    ui::go_to(&sift::param_href(&hash, name, value), ui::in_open_dialog(from));
}

/// What the reader chose in each control with an action, by what it is held for (`Of::holds`),
/// until the plugin's view answers it (`rules::shown`).
fn held() -> ArcRwSignal<HashMap<String, Held>> {
    thread_local!(static HELD: ArcRwSignal<HashMap<String, Held>> = ArcRwSignal::new(HashMap::new()));
    HELD.with(Clone::clone)
}

/// Holds what the reader chose in a control with an action, kept as `keep`, of which the view
/// said `said`, so that the control shows it until a view says otherwise. If none does in a
/// while, the control shows what the view says, as the plugin did not take it.
fn hold(holds: String, keep: String, chosen: String, said: String) {
    let at = js_sys::Date::now();
    let page = sift::page(&ui::location_hash());
    held().update(|held| drop(held.insert(holds.clone(), Held { chosen, said, at, page })));
    revert_later(holds, keep, at, rules::HELD_FOR);
}

/// Lets go of what was chosen at `at`, if it is still held and is due to go back
/// (`rules::reverts`), else looks again in a while.
fn revert_later(holds: String, keep: String, at: f64, after: f64) {
    set_timeout(
        move || {
            let Some(was) = held().with_untracked(|held| held.get(&holds).filter(|held| held.at == at).cloned()) else { return };
            let focused = document().active_element().and_then(|active| active.get_attribute("data-keep")).is_some_and(|on| on == keep);
            // One that is not there on its own page may only be waiting for data, so that is for
            // `reverts` to say.
            let left = !ui::same_item_as(&sift::page(&ui::location_hash()))(&was.page);
            if left || rules::reverts(&was, js_sys::Date::now(), focused, super::fetch::fetching()) {
                held().update(|held| drop(held.remove(&holds)));
            } else {
                revert_later(holds, keep, at, 250.0);
            }
        },
        std::time::Duration::from_millis(after as u64),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button(text: &str) -> Control {
        Control::Button { text: text.into(), title: String::new(), act: None, chosen: false, hidden: false }
    }

    fn text(label: &str, param: Option<&str>) -> Control {
        Control::Text { label: label.into(), value: String::new(), placeholder: String::new(), act: None, param: param.map(str::to_string), icon: None }
    }

    fn ids(controls: Vec<Control>) -> Vec<(String, usize)> {
        named(controls).into_iter().map(|(id, _)| id).collect()
    }

    #[test]
    fn a_button_is_the_same_one_as_its_label_changes() {
        let was = ids(vec![text("Name", None), button("Apply a"), button("Show all")]);
        assert_eq!(was, ids(vec![text("Name", None), button("Apply b"), button("Show less")]));
        assert_ne!(was[1], was[2]);
    }

    #[test]
    fn a_field_is_known_by_its_param_or_its_label() {
        assert_eq!(ids(vec![text("Author", Some("who"))]), ids(vec![text("Writer", Some("who"))]));
        assert_ne!(ids(vec![text("Author", None)]), ids(vec![text("Writer", None)]));
        // One added before it does not change which it is, and two that are the same are two.
        assert_eq!(ids(vec![text("Author", None)])[0], ids(vec![text("Other", None), text("Author", None)])[1]);
        let same = ids(vec![text("Author", None), text("Author", None)]);
        assert_ne!(same[0], same[1]);
    }
}
