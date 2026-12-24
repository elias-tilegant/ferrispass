//! View models for the windows in `ui::windows`, for the lock screen and for
//! what every window says about a failed save or a change from elsewhere. A
//! view model holds what a window shows and decides what its keys do, reading
//! the app's state through `AppState`'s functions. It draws nothing, so its
//! rules can be tested without a window.

pub mod lock;
pub mod main;
pub mod panel;
pub mod question;
mod question_text;
pub mod save;

pub use question_text::question_text;
