//! The unlock pipeline: what unlocks a vault from the lock screen and from the
//! quick access panel.

pub mod failure;
pub mod held;
pub mod locked_panel;
pub mod password;
pub mod touch_id;
pub mod typed_ahead;
