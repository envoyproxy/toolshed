//! What is added to the site, beside CI's own pages: each in a directory of its own. What is
//! in it has nothing of the browser in it, so that it is tested without one: what it reads,
//! the slots it has for other plugins, and what it fills those of others with. But for its
//! `app`, which is of the browser only: what it shows, what it has for the slots of CI's pages,
//! and the plugin itself, as it is registered. What a plugin is, and how it is registered, is
//! `app::plugin`, and what a slot of a plugin's is, `slot`.

pub mod engflow;
pub mod junit;
pub mod oncall;
pub mod slot;
