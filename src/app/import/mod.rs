//! Passwords from another program, out of the file it exports.
//!
//! [`open`] reads the file and makes entries of it. What comes out is the
//! entries, what was left out of them, and the file, to be deleted later if
//! somebody wants that. `app::state::import` puts them into a vault. Whatever goes wrong is told with the number of a line and never with
//! anything from the file, because every value in it can be a password.
//!
//! - [`file`] reads the file from the disk and deletes it.
//! - [`table`] reads CSV, and refuses a file that was cut off.
//! - [`exports`] knows which columns each program writes. A file with a column
//!   it does not know is not read at all: what is in that column would be lost
//!   without a word, and the file may be deleted afterwards.
//! - [`compare`] says what of it the vault has already.

mod compare;
mod exports;
mod file;
mod table;

pub use compare::{Part, Standing, compare};
pub use exports::{Export, Layout, Unreadable};
pub use file::{Deletion, ExportFile, open};
pub use table::Damaged;
