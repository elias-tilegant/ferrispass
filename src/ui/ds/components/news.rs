//! The page about a version: what is new in the one that runs, and what an
//! update brings that is not installed yet.
//!
//! It takes the place of the list and the entry. Everything on it hangs on one
//! axis with the measures of an entry: the labels end before it, the values
//! start on it. The column stands in the middle of the room it has
//! ([`EntryShape::in_the_middle`]), beside the sidebar and also while
//! everything is locked and there is none.
//!
//! From the top: a [`NewsHead`] with one title and one sentence, under it the
//! one button of an update or how far it has loaded ([`NewsAct`]), a
//! [`HoleNotice`] about a security hole, [`KeysChanged`] for what works
//! differently, two [`BigThing`]s with a picture, a [`NewsRow`] for each of
//! the rest, and the [`OlderVersions`].
//!
//! Each part draws the hairline over itself and none under it, so one that is
//! missing leaves no gap. The pictures are parts of the app and say nothing of
//! their own: the words beside them do. The page is still. Nothing on it asks
//! to be read, and only the button of an update is copper.
//!
//! [`EntryShape::in_the_middle`]: super::main_window::EntryShape::in_the_middle

mod act;
mod column;
mod head;
mod older;
mod path;
mod picture;
mod row;
#[cfg(test)]
mod tests;
mod thing;

pub use act::NewsAct;
pub use column::NewsColumn;
pub use head::NewsHead;
pub(super) use head::in_company;
pub use older::{OlderVersion, OlderVersions};
pub use picture::Picture;
pub use row::{HoleNotice, KeysChanged, NewsRow};
pub use thing::BigThing;
