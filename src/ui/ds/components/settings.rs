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
//! | [`LookPicker`] | the look, as three small windows |
//! | [`ColorDots`] | the color of a vault |
//! | [`Recorder`], [`KeyCaps`] | a shortcut, and the field that listens for a new one |
//! | [`Question`] | what is asked before something ends, in the row it is about |
//! | [`RowNote`] | what became of it, or what is wrong, under a row |
//!
//! The parts take values, words and handlers. They change no setting and ask
//! no service. Quiet verbs, tools, the sidebar and the ground come from
//! [`main_window`](super::main_window), and so do the list under a pick, the
//! focus rings and how a control is pressed.
//!
//! What is chosen in a group of choices is one stop for Tab, and the arrow
//! keys go to the next one, `choices.rs`. A thumb slides and a question
//! unfolds after a click only, `moving.rs`.

mod choices;
mod dots;
mod keys;
mod looks;
mod moving;
mod note;
mod page;
mod pick;
mod question;
mod recorder;
mod row;
mod segments;
mod toggle;

#[cfg(test)]
mod tests;

pub use dots::ColorDots;
pub use keys::KeyCaps;
pub use looks::LookPicker;
pub use note::{NoteSign, RowNote};
pub use page::{OptionGroup, OptionPage};
pub use pick::{Pick, PickSentence};
pub use question::Question;
pub use recorder::{Recorder, RecorderShows};
pub use row::{OptionControl, OptionRow, RowSign};
pub use segments::Segments;
pub use toggle::Toggle;
