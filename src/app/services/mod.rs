//! App-wide services. They work the same with or without a window in front:
//! the clipboard lives in a GPUI global, with a clock for the views that show
//! how long a copy has left, the idle clock in a static, the settings and
//! the global shortcuts in GPUI globals, the shortcuts with their own poll
//! loop, the lock with its idle check and its watch on the Mac's lock screen,
//! the next try of a save that failed, the first start, the files the Finder
//! hands over, the launch files, and the menu bar
//! templates in a process-wide cache. The rules for copying a one-time code,
//! and the clock codes are made from, are here too.

pub mod activity;
pub mod clipboard;
pub mod copy_clock;
pub mod emergency_sheet;
pub mod first_start;
pub mod hotkeys;
pub mod incoming;
pub mod join;
pub(crate) mod launches;
pub mod lock;
pub mod menubar;
pub mod one_time_code;
pub(crate) mod save_retry;
pub mod settings;
