//! What the entry editor knows and does, without a window.
//!
//! The editor in the main window draws what is asked for here and hands back
//! what somebody typed or chose. Nothing here names a view, so all of it can
//! be tested without one. What reaches the vault goes through
//! [`crate::app::AppState`], and is written there as before.

#![forbid(unsafe_code)]

mod address;
mod check;
mod files;
mod folders;
mod kind;
mod layout;
mod month;
mod password;
mod session;
mod step;
#[cfg(test)]
mod testing;

pub use check::{LinePart, Remark, StillExpired, Unready, Wrong, needs_a_name};
pub use files::size_text;
pub(in crate::app) use folders::folder_is_gone;
pub use folders::{Folder, FolderList};
pub use kind::EditKind;
pub use layout::{Addition, REMOTE_APPS, Slot};
pub use month::month_text;
pub use password::{PasswordRules, guess_words, roll, rolled_text, rule_kinds, typed_text};
pub(in crate::app) use session::NoDraft;
pub use session::{Draft, EditSession, FormField};
pub(in crate::app) use step::open_step;
pub use step::{AfterRoll, OpenStep};

pub use crate::app::kinds::ServerProgram;
