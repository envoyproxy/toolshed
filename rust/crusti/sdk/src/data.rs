//! The data a plugin that is built on its own reads.
//!
//! Such a plugin fetches nothing. Its manifest says which kinds of data it reads and where
//! their files are. When the plugin reads one (`fetched`), the core notes that, fetches the
//! file, gives it to the plugin (`give`) and asks again whatever read it. The core also gives
//! the file again when it changes.
//!
//! What the core gives is kept here until the site is closed. A file's text is kept until it
//! is first read, and what it was read as from then on.

use serde::de::DeserializeOwned;
use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Something fetched, while it is being fetched and once it has been.
pub enum Fetched<T> {
    Loading,
    /// There is none.
    Missing,
    /// There is one, but it could not be read.
    Unreadable,
    /// It could not be fetched.
    Failed,
    Loaded(Rc<T>),
}

impl<T> Fetched<T> {
    pub fn is_problem(&self) -> bool {
        matches!(self, Fetched::Unreadable | Fetched::Failed)
    }

    pub fn is_loading(&self) -> bool {
        matches!(self, Fetched::Loading)
    }

    pub fn loaded(&self) -> Option<&Rc<T>> {
        match self {
            Fetched::Loaded(loaded) => Some(loaded),
            _ => None,
        }
    }
}

/// What the core says of something a plugin reads.
#[derive(Clone, Debug, PartialEq)]
pub enum Given {
    Loading,
    Missing,
    Unreadable,
    Failed,
    /// The file's JSON.
    Loaded(String),
}

/// The names the states have in what the core gives, except `Loaded`, which has the file.
const STATES: [(&str, Given); 4] = [("loading", Given::Loading), ("missing", Given::Missing), ("unreadable", Given::Unreadable), ("failed", Given::Failed)];

impl Given {
    /// What the core gave, from the name of its state and the file, if there is one.
    pub fn from(state: &str, file: Option<String>) -> Option<Given> {
        match (state, file) {
            ("loaded", Some(file)) => Some(Given::Loaded(file)),
            (state, _) => STATES.iter().find(|(name, _)| *name == state).map(|(_, given)| given.clone()),
        }
    }

    /// The name of its state.
    pub fn state(&self) -> &'static str {
        STATES.iter().find(|(_, given)| given == self).map_or("loaded", |(name, _)| name)
    }
}

/// What is had of something: what the core gave, and what it was read as, once it has been.
struct Held {
    given: Given,
    /// Whether it is from before it last changed.
    old: bool,
    read: Option<Rc<dyn Any>>,
}

/// A kind and what it is of, such as the test results of a month.
pub type What = (String, String);

thread_local! {
    static HELD: RefCell<HashMap<What, Held>> = RefCell::new(HashMap::new());
    /// What has been read since `read` was last called.
    static READ: RefCell<Vec<What>> = const { RefCell::new(Vec::new()) };
}

/// Takes what the core gives of something. Tests call this to stand in for the core.
pub fn give(kind: &str, key: &str, given: Given) {
    give_as(kind, key, given, false);
}

/// As `give`. `old` is whether it changed since and could not be fetched again.
pub fn give_as(kind: &str, key: &str, given: Given, old: bool) {
    HELD.with_borrow_mut(|held| held.insert((kind.to_string(), key.to_string()), Held { given, old, read: None }));
}

/// Whether what is had of something is from before it last changed, because it could not be
/// fetched again.
pub fn old(kind: &str, key: &str) -> bool {
    let what = (kind.to_string(), key.to_string());
    READ.with_borrow_mut(|read| read.push(what.clone()));
    HELD.with_borrow(|held| held.get(&what).is_some_and(|held| held.old))
}

/// What has been read since this was last called, each once. The core asks for this after
/// each request, to know what the answer depends on.
pub fn read() -> Vec<What> {
    let mut read = READ.take();
    read.sort();
    read.dedup();
    read
}

/// Something of a kind, read as `T`. It is `Loading` until the core has given it.
pub fn fetched<T: DeserializeOwned + 'static>(kind: &str, key: &str) -> Fetched<T> {
    let what = (kind.to_string(), key.to_string());
    READ.with_borrow_mut(|read| read.push(what.clone()));
    HELD.with_borrow_mut(|held| {
        let Some(held) = held.get_mut(&what) else { return Fetched::Loading };
        if let Some(read) = held.read.as_ref().and_then(|read| read.clone().downcast::<T>().ok()) {
            return Fetched::Loaded(read);
        }
        match &held.given {
            Given::Loading => Fetched::Loading,
            Given::Missing => Fetched::Missing,
            Given::Unreadable => Fetched::Unreadable,
            Given::Failed => Fetched::Failed,
            Given::Loaded(file) => match serde_json::from_str::<T>(file) {
                Ok(read) => {
                    let read = Rc::new(read);
                    // The text is not needed again.
                    held.given = Given::Loaded(String::new());
                    held.read = Some(read.clone());
                    Fetched::Loaded(read)
                }
                // Either it is not what this reads it as, or its text was dropped when it was
                // read as something else.
                Err(_) => Fetched::Unreadable,
            },
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_given_is_read_and_what_is_read_is_noted() {
        let fetched = |key: &str| fetched::<Vec<u32>>("data-test", key);
        assert!(matches!(fetched("a"), Fetched::Loading));
        give("data-test", "a", Given::Loaded("[1, 2]".into()));
        give("data-test", "b", Given::Missing);
        give("data-test", "c", Given::Loaded("{".into()));
        give("data-test", "d", Given::Failed);
        assert!(matches!(fetched("a"), Fetched::Loaded(read) if *read == [1, 2]));
        // It is read once, and is the same from then on.
        assert!(matches!((fetched("a"), fetched("a")), (Fetched::Loaded(one), Fetched::Loaded(other)) if Rc::ptr_eq(&one, &other)));
        assert!(matches!(fetched("b"), Fetched::Missing));
        assert!(fetched("c").is_problem() && fetched("d").is_problem());
        // Each thing that was read, once.
        let read: Vec<String> = read().into_iter().filter(|(kind, _)| kind == "data-test").map(|(_, key)| key).collect();
        assert_eq!(read, ["a", "b", "c", "d"]);
        assert!(super::read().is_empty());
        // What is given again replaces what was read.
        give("data-test", "a", Given::Loaded("[3]".into()));
        assert!(matches!(fetched("a"), Fetched::Loaded(read) if *read == [3]));
    }

    #[test]
    fn a_state_has_a_name() {
        for given in [Given::Loading, Given::Missing, Given::Unreadable, Given::Failed] {
            assert_eq!(Given::from(given.state(), None), Some(given));
        }
        assert_eq!(Given::from("loaded", Some("{}".into())), Some(Given::Loaded("{}".into())));
        assert_eq!(Given::Loaded("{}".into()).state(), "loaded");
        assert_eq!(Given::from("loaded", None), None);
        assert_eq!(Given::from("other", None), None);
    }
}
