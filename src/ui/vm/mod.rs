//! View models for the windows in `ui::windows`, for the lock screen, for the
//! settings of the app and for what every window says about a failed save or a
//! change from elsewhere. A
//! view model holds what a window shows and decides what its keys do, reading
//! the app's state through `AppState`'s functions. It draws nothing, so its
//! rules can be tested without a window.

pub mod about;
pub mod after_leave;
pub mod connect;
pub mod hud;
pub mod join;
pub mod lock;
pub mod lock_waits;
pub mod main;
pub mod news;
pub mod panel;
pub mod question;
mod question_text;
pub mod readable;
pub mod save;
pub mod security;
pub mod settings;
pub mod start;
pub mod switcher;

pub use question_text::question_text;
