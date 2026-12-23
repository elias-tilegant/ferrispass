//! What the entry editor knows and does, without a window.
//!
//! The editor in the main window draws what is asked for here and hands back
//! what somebody typed or chose. Nothing here names a view, so all of it can
//! be tested without one. What reaches the vault goes through
//! [`crate::app::AppState`], and is written there as before.

#![forbid(unsafe_code)]

mod check;
mod kind;
mod password;
mod session;

pub use check::{LinePart, Remark, Unready, Wrong};
pub use kind::EditKind;
pub use password::{PasswordRules, roll, rolled_text, rule_kinds, strength_word, typed_text};
pub use session::{EditSession, FormField};
