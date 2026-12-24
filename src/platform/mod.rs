//! Audited platform modules. Each file here wraps one system API that has no
//! safe binding in our dependencies. It opts in to `unsafe` once with
//! `#![allow(unsafe_code)]` and says why in its header. `tests/architecture.rs`
//! keeps the list. New `unsafe` code goes here and nowhere else.

use std::io;
use std::path::{Path, PathBuf};

pub mod front_window;

/// Canonical path without Windows' `\\?\` verbatim prefix, which the file
/// pickers and the UI display badly. Everywhere else this is
/// `fs::canonicalize`.
pub fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        dunce::canonicalize(path)
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::fs::canonicalize(path)
    }
}
