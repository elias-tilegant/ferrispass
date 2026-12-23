//! What the first start knows and does, without a window.
//!
//! Somebody who opens FerrisPass for the first time makes a vault, or picks
//! the one they have. The window draws what is asked for here and hands back
//! what was typed or chosen. What reaches the disk goes through
//! [`crate::app::AppState`].

#![forbid(unsafe_code)]

mod place;

pub use place::{FileName, Folders, Place};
