//! Audited platform modules. Each file here wraps one system API. One that has
//! no safe binding in our dependencies opts in to `unsafe` once with
//! `#![allow(unsafe_code)]`, and says why in its header. `tests/architecture.rs`
//! keeps the list, and docs/security-contract.md describes every entry under
//! "Unsafe code". New `unsafe` code goes here and nowhere else. `activation`,
//! `dock_picture`, `finder`, `floating`, `key_repeat`, `last_picture`,
//! `mac_version`, `minimized`, `named_menus`, `on_display`, `open_panel` and
//! `person` need none and forbid it.

pub mod activation;
pub mod dock_picture;
pub mod finder;
pub mod floating;
pub mod front_window;
pub mod key_repeat;
pub mod keyboard;
pub mod last_picture;
pub mod login_item;
pub mod mac_version;
pub mod minimized;
pub mod named_menus;
pub mod on_display;
pub mod open_panel;
#[cfg(target_os = "macos")]
pub mod paper;
pub mod person;
#[cfg(all(target_os = "macos", not(test)))]
pub mod save_panel;
pub mod secret_fd;
pub mod secure_input;
pub mod status_item;
pub mod system_idle;
