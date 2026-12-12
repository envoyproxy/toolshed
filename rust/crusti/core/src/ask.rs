//! How plugins ask each other for things.
//!
//! A plugin never calls another. It asks a request by name, with JSON arguments, and whichever
//! plugins answer that request are asked in turn until one has something to say. If none
//! does, the plugin that asked works without. So a plugin can be loaded, replaced or left out
//! on its own, and a plugin that is not built with the site can answer too.
//!
//! A request is named for the plugin that asks it, such as `junit/log-mark`. Nothing here
//! touches the browser.
//!
//! This is where the answers are kept. A plugin asks with `crusti_sdk::ask`, which comes here
//! once anything answers.

use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type Answer = Rc<dyn Fn(&Value) -> Option<Value>>;

thread_local! {
    /// The answers to each request, in the order they were registered.
    static ANSWERS: RefCell<Vec<(String, Answer)>> = const { RefCell::new(Vec::new()) };
    /// The function to call each time a request is asked.
    static ASKED: Cell<Option<fn()>> = const { Cell::new(None) };
}

/// Answers a request from now on.
pub fn answer(name: &str, with: impl Fn(&Value) -> Option<Value> + 'static) {
    // What plugins built with the site ask comes here.
    crusti_sdk::ask::host(nth);
    ANSWERS.with_borrow_mut(|answers| answers.push((name.to_string(), Rc::new(with))));
}

/// Has `told` called each time a request is asked. The app uses this to draw whatever asked
/// again when something new can answer.
pub fn on_ask(told: fn()) {
    ASKED.set(Some(told));
}

/// The first answer to a request, in the order the answers were registered. None if nothing
/// answers it, or nothing that does has anything to say.
pub fn first(name: &str, args: &Value) -> Option<Value> {
    first_that(name, args, Some)
}

/// The answer to a request after passing over the first `skip` answers. Only answers with
/// something to say count. None if there are no more.
pub fn nth(name: &str, args: &Value, skip: u32) -> Option<Value> {
    let passed = Cell::new(0);
    first_that(name, args, |answer| (passed.replace(passed.get() + 1) == skip).then_some(answer))
}

/// The first answer to a request that `take` accepts. An answer it turns down is passed over,
/// so one plugin's bad answer does not hide another's good one.
pub fn first_that<T>(name: &str, args: &Value, take: impl Fn(Value) -> Option<T>) -> Option<T> {
    if let Some(told) = ASKED.get() {
        told();
    }
    let mut at = 0;
    // The next answer to this request, from `at`. Nothing is borrowed while an answer runs, so
    // an answer can ask or register its own.
    let next = |at: usize| ANSWERS.with_borrow(|answers| answers.iter().enumerate().skip(at).find(|(_, (asked, _))| asked == name).map(|(at, (_, answer))| (at, answer.clone())));
    while let Some((found, answer)) = next(at) {
        if let Some(taken) = answer(args).and_then(&take) {
            return Some(taken);
        }
        at = found + 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_first_answer_with_anything_to_say_is_taken() {
        assert_eq!(first("a/name", &json!({})), None);
        answer("a/other", |_| Some(json!("other")));
        answer("a/name", |_| None);
        answer("a/name", |args| args["n"].as_i64().map(|n| json!(n + 1)));
        answer("a/name", |_| Some(json!("late")));
        assert_eq!(first("a/name", &json!({"n": 1})), Some(json!(2)));
        assert_eq!(first("a/name", &json!({})), Some(json!("late")));
        assert_eq!(first("a/other", &json!({})), Some(json!("other")));
        // The answers after the first, which is what a plugin that turns one down asks for.
        assert_eq!(nth("a/name", &json!({"n": 1}), 1), Some(json!("late")));
        assert_eq!(nth("a/name", &json!({"n": 1}), 2), None);
        assert_eq!(crusti_sdk::ask::first_that("a/name", &json!({"n": 1}), |answer| answer.as_str().map(str::to_string)), Some("late".to_string()));
    }

    #[test]
    fn an_answer_can_ask_and_register() {
        answer("b/outer", |_| {
            answer("b/inner", |_| Some(json!("inner")));
            first("b/inner", &json!({}))
        });
        assert_eq!(first("b/outer", &json!({})), Some(json!("inner")));
    }
}
