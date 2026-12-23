//! App-wide services. They work the same with or without a window in front:
//! the clipboard lives in a GPUI global, with a clock for the views that show
//! how long a copy has left, the idle clock in a static, the
//! global shortcuts in a GPUI global with their own poll loop, and the
//! menu bar templates in a process-wide cache.

pub mod activity;
pub mod clipboard;
pub mod copy_clock;
pub mod hotkeys;
pub mod menubar;
