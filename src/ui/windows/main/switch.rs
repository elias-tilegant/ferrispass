//! The switch for the main window in its new shape.
//!
//! It is on in a debug build that was started with [`SWITCH`] set to
//! anything. A release build has the old window whatever the environment
//! says: the new one is not finished. Everything that depends on it asks
//! [`new_main_window`], once, when the app or the window is made.
//! `tests/architecture.rs` holds that the name stands in this file alone and
//! that a release build cannot turn it on.

/// The environment variable that turns it on.
const SWITCH: &str = "FERRISPASS_NEW_WINDOW";

/// Whether the main window opens in its new shape. Unit tests put the new
/// window into the shell themselves, so what is in the environment of the
/// person who runs them changes nothing.
pub fn new_main_window() -> bool {
    cfg!(all(debug_assertions, not(test))) && std::env::var_os(SWITCH).is_some()
}
