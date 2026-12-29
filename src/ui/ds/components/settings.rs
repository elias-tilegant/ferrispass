//! The parts of the settings window: rows of options on one axis, and what
//! operates them.
//!
//! A page is an [`OptionPage`] with [`OptionGroup`]s. The word of a group ends
//! before the axis, its [`OptionRow`]s start on it, and what operates a row
//! ends where the column ends. A row says what the option is, holds one
//! control at most or a few quiet verbs, and has a sentence on what follows
//! from it.
//!
//! The row gives its control the name and the sentence, so that VoiceOver
//! reads the option and not "switch": [`OptionControl`]. Where a row has no
//! control but verbs or nothing, its words are a text of their own.
//!
//! | Part | For |
//! |---|---|
//! | [`Toggle`] | on or off |
//! | [`Segments`] | two or three short words that all stand there |
//! | [`Pick`], [`PickSentence`] | one of several from a list, and a sentence made of such words |
//! | [`ChoiceRows`] | choices that are too long for that, one under the other |
//! | [`LookPicker`] | the look, as three small windows |
//! | [`ColorDots`] | the color of a vault |
//! | [`Recorder`], [`KeyCaps`] | a shortcut, and the field that listens for a new one |
//! | [`Question`] | what is asked before something ends, in the row it is about |
//! | [`AskField`] | a field a row asks something in, with its button |
//! | [`RowNote`] | what became of it, or what is wrong, under a row |
//! | [`RowText`] | a sentence that belongs to several rows |
//! | [`Meter`] | how much of something is done |
//! | [`Unfolds`] | what comes up in a row after a click |
//!
//! The parts take values, words and handlers. They change no setting and ask
//! no service. Quiet verbs, tools, the sidebar and the ground come from
//! [`main_window`](super::main_window), and so do the list under a pick, the
//! focus rings and how a control is pressed.
//!
//! What is chosen in a group of choices is one stop for Tab, and the arrow
//! keys go to the next one, `choices.rs`. A thumb slides and a question
//! unfolds after a click only, `moving.rs`. The options scroll under the title
//! of the page, and a row with something unfolded stays in view,
//! [`OptionRow::stays_in_view`]. If it is higher than there is room for, its
//! parts do, [`InView`], also for an error under a field.

use gpui::SharedString;

use crate::tr;

mod ask;
mod choices;
mod dots;
mod keys;
mod looks;
pub(super) mod meter;
mod moving;
mod note;
mod page;
mod pick;
mod question;
mod recorder;
mod row;
mod rows;
mod segments;
mod toggle;

#[cfg(test)]
mod tests;

pub use super::in_view::InView;
pub use ask::AskField;
pub use dots::ColorDots;
pub use keys::KeyCaps;
pub use looks::LookPicker;
pub use meter::Meter;
pub use moving::Unfolds;
pub use note::{NoteSign, RowNote, RowText};
pub use page::{OptionGroup, OptionPage};
pub use pick::{Pick, PickSentence};
pub use question::Question;
pub use recorder::{Recorder, RecorderShows};
pub use row::{OptionControl, OptionRow, RowSign};
pub use rows::ChoiceRows;
pub use segments::Segments;
pub use toggle::Toggle;

/// What VoiceOver reads after the name of a control: what follows from its
/// option, and first of all that nobody can operate it, if so. GPUI has no
/// state for that yet.
fn described(about: Option<SharedString>, works: bool) -> Option<SharedString> {
    let off = (!works).then(|| tr!("a11y.not_available"));
    match (off, about) {
        (Some(off), Some(about)) => Some(format!("{off}. {about}").into()),
        (off, about) => off.or(about),
    }
}
