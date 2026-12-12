//! How a plugin asks other plugins for things.
//!
//! A plugin never calls another. It asks a request by name, with JSON arguments, and the core
//! asks whichever plugins answer that request. If none has anything to say, the plugin that
//! asked works without. A request is named for the plugin that asks it, such as
//! `junit/log-mark`, and every other plugin may answer it. A plugin can also ask a request
//! named for another plugin, such as `junit/runs`: only that plugin answers it.
//!
//! Who is asked depends on where the plugin runs. As wasm, it asks the core through what it
//! imports (`abi`). Elsewhere, as in a test or a command, it asks whatever `host` was given.

use serde_json::Value;
use std::cell::Cell;

/// Answers a request for the plugins here: its name, its arguments, and how many answers to
/// pass over first.
pub type Host = fn(&str, &Value, u32) -> Option<Value>;

thread_local! {
    static HOST: Cell<Option<Host>> = const { Cell::new(None) };
}

/// Has `with` answer what is asked here from now on.
pub fn host(with: Host) {
    HOST.set(Some(with));
}

/// The answer to a request after passing over the first `skip` answers. Only answers with
/// something to say count. None if there are no more.
pub fn nth(name: &str, args: &Value, skip: u32) -> Option<Value> {
    HOST.get().and_then(|host| host(name, args, skip))
}

/// The first answer to a request. None if nothing answers it, or nothing that does has
/// anything to say.
pub fn first(name: &str, args: &Value) -> Option<Value> {
    nth(name, args, 0)
}

/// The most answers to one request that `first_that` looks through.
const MOST: u32 = 16;

/// The first answer to a request that `take` accepts. An answer it turns down is passed over,
/// so one plugin's bad answer does not hide another's good one.
pub fn first_that<T>(name: &str, args: &Value, take: impl Fn(Value) -> Option<T>) -> Option<T> {
    (0..MOST).map_while(|skip| nth(name, args, skip)).find_map(take)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn it_asks_the_host_and_passes_over_what_is_turned_down() {
        assert_eq!(first("a/name", &json!({})), None);
        host(|name, args, skip| args["n"].as_u64().filter(|_| name == "a/name" && skip < 3).map(|n| json!(n + u64::from(skip))));
        assert_eq!(first("a/name", &json!({"n": 1})), Some(json!(1)));
        assert_eq!(first("a/other", &json!({"n": 1})), None);
        assert_eq!(first_that("a/name", &json!({"n": 1}), |answer| answer.as_u64().filter(|n| *n > 2)), Some(3));
        assert_eq!(first_that("a/name", &json!({"n": 1}), |answer| answer.as_u64().filter(|n| *n > 3)), None);
    }
}
