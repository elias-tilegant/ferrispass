//! The windows of the new interface, each in a module of its own. A window
//! module owns how its window opens and closes; what it shows comes from a
//! view model in `ui::vm` and the building blocks in `ui::ds`.

pub mod main;
pub mod panel;
mod press;
pub mod settings;
