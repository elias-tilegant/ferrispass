//! The parts of the pages "Security" and "When someone leaves" that no other
//! page has.
//!
//! Both pages are ordinary places of the main window. Their lists are made of
//! its rows, their buttons are its main action and its quiet verbs, and
//! everything here hangs on the axis of an entry as its parts do, so that
//! nothing moves sideways when one takes the place of the other.
//!
//! [`Advice`] says at the top of an entry what is wrong with it and what to
//! do, in numbered steps. The pages without an entry begin with a
//! [`PageHead`]; under it stand [`First`], [`Tallies`], a [`MarkedRow`] for
//! each check and each step, and [`SideNote`]. [`DayField`] is the one field:
//! a day out of a calendar. [`ListEnd`] stands under the entries of the list.
//!
//! The parts are calm on purpose. One button is copper, a sign stands only
//! where it says something, and nothing moves or counts by itself. As in the
//! main window they take values, words and handlers, and know no vault.
//! `docs/redesign/p2-10-security-parts.md` says what each one is for.

mod advice;
mod bar;
mod calendar;
mod day_field;
mod first;
pub(super) mod hang;
mod list_end;
mod page;
mod row;
mod tallies;
#[cfg(test)]
mod tests;

pub use advice::{Advice, AdviceStep, AdviceTone};
pub use bar::ThinBar;
pub use day_field::{DayField, DayPicked, DayRow, DayShown, bind_keys};
pub use first::{First, StartAction};
pub use list_end::{LIST_END, ListEnd};
pub use page::{PageHead, SideNote};
pub use row::{MarkedRow, RowMark};
pub use tallies::{Tallies, Tally};
