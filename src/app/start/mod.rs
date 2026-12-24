//! What the first start knows and does, without a window.
//!
//! Somebody who opens FerrisPass for the first time makes a vault, or picks
//! the one they have. The window draws what is asked for here and hands back
//! what was typed or chosen. What reaches the disk goes through
//! [`crate::app::AppState`].

#![forbid(unsafe_code)]

pub mod flow;
pub mod join;
pub mod made_here;
pub mod make;
mod place;
pub(crate) mod places;
pub mod purpose;
pub mod recall;
pub mod sheet;

#[cfg(test)]
pub(crate) use place::home;
pub use place::{FileName, Folders, Place, Start};
