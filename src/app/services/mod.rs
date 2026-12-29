//! App-wide services. They work the same with or without a window in front:
//! the clipboard lives in a GPUI global, with a clock for the views that show
//! how long a copy has left, the idle clock in a static, the settings and
//! the global shortcuts in GPUI globals, the shortcuts with their own poll
//! loop, the fields that take new ones, the lock with its idle check and its
//! watch on the Mac's lock screen, the next try of a save that failed and of a
//! sync that could not start without a network, the files of entries that are
//! saved to a disk, the first start, the sign-in to Microsoft with a code, also
//! the one for a vault that has synced before, the first copy of a vault in a
//! cloud, a file that is there already, the files the Finder hands over, the
//! launch files, what macOS has allowed FerrisPass, the command for Terminal,
//! the menu of the icon in the Dock, and the menu bar templates in a
//! process-wide cache.
//! The rules for copying a one-time code, and the clock the codes are made
//! from, are here too.

pub mod activity;
pub mod clipboard;
pub mod copy_clock;
mod device_code;
pub mod dock;
pub mod emergency_sheet;
pub mod file_there;
pub mod first_copy;
pub mod first_start;
pub mod hotkeys;
pub mod incoming;
pub mod join;
pub(crate) mod launches;
pub mod lock;
pub mod menubar;
pub mod one_time_code;
pub(crate) mod restore_retry;
pub mod save_file;
pub(crate) mod save_retry;
pub mod settings;
pub mod shortcuts;
pub mod sign_in_again;
pub mod system_state;
pub mod terminal_command;
