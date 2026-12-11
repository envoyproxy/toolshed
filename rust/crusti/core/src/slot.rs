//! The slots which plugins have for each other, as CI's pages have theirs for plugins: each is
//! a type of the plugin whose it is, which says so by `Slot`, and which whoever fills it gives a
//! value of. So that what fills a slot need be known only to who has it. There is nothing of
//! the browser in it.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

/// What a plugin has for others to fill. Only what is one can be filled, or asked for, so
/// that what is given for a slot is never a value of some other type, which none would find.
pub trait Slot: 'static {}

thread_local! {
    /// What the slots are filled with, each a value of the type of its slot.
    static FILLED: RefCell<Vec<Rc<dyn Any>>> = const { RefCell::new(Vec::new()) };
}

/// Fills a slot, for as long as the site is open. Whether or not the plugin whose slot it is
/// is there: one which is not asks for nothing.
pub fn fill<T: Slot>(with: T) {
    FILLED.with_borrow_mut(|filled| filled.push(Rc::new(with)));
}

/// What the first of those which fill a slot, in the order they did, has to say, of those
/// which have anything: nothing if none has, or none fills it. Each is asked while nothing
/// here is held, so that what is asked can fill a slot, or ask of one, itself.
pub fn first<T: Slot, R>(mut ask: impl FnMut(&T) -> Option<R>) -> Option<R> {
    let mut at = 0;
    while let Some(with) = FILLED.with_borrow(|filled| filled.get(at).cloned()) {
        if let Some(said) = with.downcast_ref::<T>().and_then(&mut ask) {
            return Some(said);
        }
        at += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Named(&'static str, bool);
    impl Slot for Named {}
    struct Other(&'static str);
    impl Slot for Other {}

    #[test]
    fn a_slot_has_what_it_was_filled_with_and_no_other() {
        let said = || first(|named: &Named| named.1.then_some(named.0));
        assert_eq!(said(), None);
        fill(Other("other"));
        assert_eq!(said(), None);
        fill(Named("silent", false));
        assert_eq!(said(), None);
        fill(Named("first", true));
        fill(Named("second", true));
        assert_eq!(said(), Some("first"));
        assert_eq!(first(|other: &Other| Some(other.0)), Some("other"));
    }

    // Of slots of its own, as what is filled is so for as long as the thread is, which another
    // test may be run on.
    #[test]
    fn a_slot_can_be_filled_as_one_is_asked() {
        struct Asked(&'static str);
        impl Slot for Asked {}
        struct Then(&'static str);
        impl Slot for Then {}
        fill(Asked("asked"));
        let said = first(|asked: &Asked| {
            fill(Then("filled as it was"));
            first(|then: &Then| Some((asked.0, then.0)))
        });
        assert_eq!(said, Some(("asked", "filled as it was")));
    }
}
