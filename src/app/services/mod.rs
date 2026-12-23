//! App-wide services. They work the same with or without a window in front:
//! the clipboard lives in a GPUI global, with a clock for the views that show
//! how long a copy has left, the idle clock in a static, the
//! global shortcuts in a GPUI global with their own poll loop, and the
//! menu bar templates in a process-wide cache. The rules for copying a
//! one-time code, and the clock codes are made from, are here too.

pub mod activity;
pub mod clipboard;
pub mod copy_clock;
pub mod hotkeys;
pub mod menubar;
pub mod one_time_code;
