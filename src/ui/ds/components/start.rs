//! The parts of the window that comes up first: its frame, its pages and
//! what stands on them.
//!
//! The window is a ground with one sheet of paper that comes up from below,
//! [`StartFrame`]. What the page is about stands on the ground above the
//! sheet: Ferris, the words to write down, the code for the browser, the
//! large keys. A page that asks for work has none of that, and its sheet
//! reaches nearly to the top.
//!
//! On the sheet lies a [`StartPage`]: a title, a sentence, its content, and
//! at the same height on every page the main action with the quiet verbs under
//! it. Under Ferris the words stand in the middle. Where there is something
//! to do they begin on one edge.
//!
//! The parts take values, words and handlers, as those of the main window do.
//! A secret is handed to a part only while it shows, in a string that is
//! wiped once the part is drawn. `docs/redesign/start-pages.md` says what
//! each part is for.

mod air;
mod choice;
mod door;
mod drop_area;
mod facts;
mod field;
mod frame;
#[cfg(test)]
pub(crate) mod goes_on;
pub(super) mod keys;
mod page;
mod route;
mod row;
mod slip;
mod steps;
#[cfg(test)]
mod tests;
mod words;

pub use choice::{Choices, VaultRow, VaultRows, show_vault};
pub use door::{Door, DoorSign, Way, Ways};
pub use drop_area::DropArea;
pub use facts::{Letter, StartFacts};
pub use field::LargeField;
pub use frame::{BACK, STEPS, Stage, StartFrame, WINDOW};
pub use keys::{BigChest, BigKeys, CodeKeys};
pub(super) use page::in_one_line;
pub use page::{Hint, StartPage};
pub use route::{Leg, Route};
pub use row::{StartRow, WaitingLine};
pub use slip::Slip;
pub use steps::{Doing, Heading, Steps};
pub use words::{SideCell, Slot, SlotMark, WordSlots, WordTiles, WrittenPassword};

/// How far a row of a list stands out on both sides, so that its glyph and
/// not its surface begins where the words above do, in points.
const BLEED: f32 = 8.;
