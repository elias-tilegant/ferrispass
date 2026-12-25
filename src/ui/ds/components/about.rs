//! The parts of the small window "About FerrisPass".
//!
//! The window is the ground with one sheet on it, as in the first start, and
//! takes [`StartFrame`](super::start::StartFrame) from there. On its first page
//! Ferris sits on the chest above the sheet. The other pages have only the way
//! back there, and a sheet that reaches nearly to the top.
//!
//! On the sheet lies an [`AboutPage`]: a title, a sentence, and rows between
//! hairlines. A row leads on ([`AboutRow`]) or out to the browser
//! ([`ReportWay`]). The surface of a row stands out on both sides, so that its
//! words begin where the title does. The libraries are a [`LibraryList`], and a
//! license is a [`LicenseText`], which scrolls and can be selected.
//!
//! Nothing here is copper: there is nothing the window wants from anybody.

mod list;
mod page;
mod row;
mod text;
mod version;

#[cfg(test)]
mod tests;

pub use list::LibraryList;
pub use page::AboutPage;
pub use row::{AboutRow, ReportWay};
pub use text::LicenseText;
pub use version::{VersionButton, VersionLine};

/// The window, in points at text size 13.
pub const WINDOW: (f32, f32) = (380., 560.);

/// The room beside the words on the sheet.
const SIDE: f32 = 28.;
/// How far the surface of a row stands out beyond its words.
const BLEED: f32 = 8.;
