//! The windows of the new interface, each in a module of its own. A window
//! module owns how its window opens and closes; what it shows comes from a
//! view model in `ui::vm` and the building blocks in `ui::ds`.

pub mod about;
pub(crate) mod connect;
pub(crate) mod held_file;
pub mod hud;
pub(crate) mod in_turn;
pub(crate) mod input;
pub mod main;
mod name;
pub mod news;
pub mod panel;
mod press;
pub mod settings;
pub(crate) mod start;
