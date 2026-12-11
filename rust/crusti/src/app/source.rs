//! Where what the pages are of is from. Each kind of it is from a source, which is asked for
//! something of that kind, and for which there are of it, and which says when any of it changed.
//! What is done with it once it is had is not a source's: what is kept of it, what is fetched
//! again when it changed, and what is said meanwhile of what could not be, are `fetch`'s.
//!
//! What goes to and from a source is plain: text, and names, and what it is given to say what
//! changed to. So that a source need know nothing of what a kind is read as, nor of the pages,
//! nor of what is kept, and could be something which is not built with the site.

use crate::model::What;
use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

/// What a source gave of something which it was asked for.
pub enum Got {
    /// It, as the JSON it is read from.
    Text(String),
    /// There is none.
    Missing,
    /// There is, but it could not be read, which going to a page again does not ask for again,
    /// as it does what could not be had.
    Unreadable,
    /// It could not be had, which may pass.
    Failed,
}

pub type Getting = Pin<Box<dyn Future<Output = Got>>>;
pub type Finding = Pin<Box<dyn Future<Output = Option<BTreeSet<String>>>>>;
/// What a source says what changed to.
pub type Tell = Rc<dyn Fn(Told)>;

pub trait Source {
    /// What it is known by, of the sources there are.
    fn id(&self) -> &'static str;

    /// Whether a kind is one which it has, so that one which it does not is not taken as from
    /// it, of which there would then seem to be none.
    fn has(&self, kind: &str) -> bool;

    /// Something of a kind which is from it.
    fn get(&self, what: &What) -> Getting;

    /// What there is of a kind, as what each is of, if that can be found. Of more than there
    /// is, if it cannot tell: which of them are of the kind is for what reads it to say.
    fn list(&self, kind: &str) -> Finding;

    /// Starts saying what changes, to `tell`, from now on, if it can.
    fn watch(&self, tell: Tell);
}

/// What a source says of what is from it, as it changes.
pub enum Told {
    /// It is starting to find what changed, so that what it then says is new is known to have
    /// been found from now.
    Looking,
    /// These are there, which were not when it last said.
    Listed(Vec<What>),
    /// These changed since it last said, each of which is there now, or is gone.
    Changed(Vec<(What, bool)>),
    /// All that there is, as it first says: anything which was had from it before may be of
    /// before that, and may have changed.
    All(Vec<What>),
    /// When it was last updated, and how often it is, in seconds.
    Updated { when: String, every: u64 },
    /// There is a newer release of the site than the one which is open.
    NewerSite,
    /// It has said what it found changed, if anything, or could not find out: what is to be
    /// fetched again is then.
    Looked,
}
