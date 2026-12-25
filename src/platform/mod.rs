//! Audited platform modules. Each file here wraps one system API. One that has
//! no safe binding in our dependencies opts in to `unsafe` once with
//! `#![allow(unsafe_code)]`, and says why in its header. `tests/architecture.rs`
//! keeps the list, and SECURITY.md describes every entry under "Unsafe code".
//! New `unsafe` code goes here and nowhere else. `activation`,
//! `finder`, `key_repeat`, `mac_version`, `minimized`, `on_display`, `person`
//! and `windows_menu` need none and forbid it.

pub mod activation;
pub mod finder;
pub mod front_window;
pub mod key_repeat;
pub mod keyboard;
pub mod login_item;
pub mod mac_version;
pub mod minimized;
pub mod on_display;
#[cfg(target_os = "macos")]
pub mod paper;
pub mod person;
#[cfg(all(target_os = "macos", not(test)))]
pub mod save_panel;
pub mod secret_fd;
pub mod secure_input;
pub mod status_item;
pub mod system_idle;
pub mod windows_menu;
