//! Whether macOS opens FerrisPass when somebody logs in, and whether it just
//! did.
//!
//! - [`status`], [`set`] and [`open_system_settings`] talk to
//!   `SMAppService.mainAppService`, the login item of the app itself. macOS
//!   keeps the answer, not our settings: people switch login items off in
//!   System Settings too, and FerrisPass has to show what is true.
//! - [`opened_at_login`] looks at the Apple event AppKit is handling. While
//!   the app launches that is the launch itself, and macOS marks the one of a
//!   login item. Asked later, it is some other event or none.
//!
//! None of them needs a permission. `SMAppService` has no safe binding in
//! our dependencies, and neither has reading a parameter of an Apple event;
//! that is the reason this file allows `unsafe_code`. Objects come and go as
//! `Retained`, and no pointer is kept.
//!
//! Only the installed app has a login item. A bare program from a build folder
//! and an app that macOS runs from a quarantine copy are
//! [`LoginItem::Unavailable`]: what they registered would point to a place
//! that is gone the next day.
//!
//! In a test everything goes to `fake`, so nothing is ever registered.

#![allow(unsafe_code)]

use std::path::Path;

/// What macOS says about the login item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoginItem {
    /// This copy of FerrisPass cannot be one.
    #[default]
    Unavailable,
    Off,
    On,
    /// Registered, and macOS waits for somebody to allow it in System
    /// Settings. It opens nothing until then.
    NeedsApproval,
}

/// Whether this copy of FerrisPass can be a login item. That stays the same
/// for as long as it runs, and macOS is not asked.
pub fn is_available() -> bool {
    system::is_available()
}

/// What macOS says now.
pub fn status() -> LoginItem {
    system::status()
}

/// Asks macOS to open FerrisPass at login, or not to, and returns what it says
/// afterwards. That is the only answer that counts: registering reports an
/// error when it worked and still needs to be allowed.
pub fn set(on: bool) -> LoginItem {
    system::set(on)
}

/// Opens System Settings at the login items.
pub fn open_system_settings() {
    system::open_system_settings();
}

/// Whether macOS opened FerrisPass as a login item. Only right while the app
/// launches, and `false` whenever macOS does not say so.
pub fn opened_at_login() -> bool {
    system::opened_at_login()
}

/// Whether the program at `executable` is in an app that stays where it is.
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
fn is_installed_app(executable: &Path) -> bool {
    let in_an_app = executable
        .ancestors()
        .nth(3)
        .and_then(Path::extension)
        .is_some_and(|extension| extension == "app");
    in_an_app
        && !executable
            .components()
            .any(|part| part.as_os_str() == "AppTranslocation")
}

/// `SMAppServiceStatus`. A main app that was never registered is reported as
/// not found.
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
fn from_status(status: isize) -> LoginItem {
    match status {
        1 => LoginItem::On,
        2 => LoginItem::NeedsApproval,
        _ => LoginItem::Off,
    }
}

#[cfg(all(target_os = "macos", not(test)))]
mod system {
    use objc2::MainThreadMarker;
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager, NSError};

    use super::{LoginItem, from_status, is_installed_app};

    // Loads the framework with the program, so its class is there to ask for.
    #[link(name = "ServiceManagement", kind = "framework")]
    unsafe extern "C" {}

    /// `keyAEPropData`: how the app was launched.
    const LAUNCH_KIND: u32 = u32::from_be_bytes(*b"prdt");
    /// `keyAELaunchedAsLogInItem`.
    const AS_LOGIN_ITEM: u32 = u32::from_be_bytes(*b"lgit");

    fn class() -> Option<&'static AnyClass> {
        MainThreadMarker::new()?;
        AnyClass::get(c"SMAppService")
    }

    pub(super) fn is_available() -> bool {
        std::env::current_exe().is_ok_and(|path| is_installed_app(&path)) && class().is_some()
    }

    fn service() -> Option<Retained<AnyObject>> {
        let class = class().filter(|_| is_available())?;
        // SAFETY: `+[SMAppService mainAppService]` takes nothing and returns
        // the service of this app.
        unsafe { msg_send![class, mainAppService] }
    }

    fn status_of(service: &AnyObject) -> LoginItem {
        // SAFETY: `-[SMAppService status]` takes nothing and returns an
        // `NSInteger`.
        from_status(unsafe { msg_send![service, status] })
    }

    pub(super) fn status() -> LoginItem {
        service().map_or(LoginItem::Unavailable, |service| status_of(&service))
    }

    pub(super) fn set(on: bool) -> LoginItem {
        let Some(service) = service() else {
            return LoginItem::Unavailable;
        };
        // SAFETY: both methods take an out pointer for an `NSError` and return
        // a `BOOL`, which is what `_` stands for.
        let done: Result<(), Retained<NSError>> = unsafe {
            if on {
                msg_send![&*service, registerAndReturnError: _]
            } else {
                msg_send![&*service, unregisterAndReturnError: _]
            }
        };
        if let Err(error) = done {
            // A domain and a number, nothing about the person.
            eprintln!(
                "ferrispass: login item: {} {}",
                error.domain(),
                error.code()
            );
        }
        status_of(&service)
    }

    pub(super) fn open_system_settings() {
        if let Some(class) = class() {
            // SAFETY: `+[SMAppService openSystemSettingsLoginItems]` takes
            // nothing and returns nothing.
            let () = unsafe { msg_send![class, openSystemSettingsLoginItems] };
        }
    }

    pub(super) fn opened_at_login() -> bool {
        let Some(event) = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent() else {
            return false;
        };
        // SAFETY: `paramDescriptorForKeyword:` takes a 32-bit keyword and
        // returns a descriptor or nil.
        let kind: Option<Retained<NSAppleEventDescriptor>> =
            unsafe { msg_send![&*event, paramDescriptorForKeyword: LAUNCH_KIND] };
        kind.is_some_and(|kind| kind.enumCodeValue() == AS_LOGIN_ITEM)
    }
}

#[cfg(all(not(target_os = "macos"), not(test)))]
mod system {
    use super::LoginItem;

    pub(super) fn is_available() -> bool {
        false
    }

    pub(super) fn status() -> LoginItem {
        LoginItem::Unavailable
    }

    pub(super) fn set(_: bool) -> LoginItem {
        LoginItem::Unavailable
    }

    pub(super) fn open_system_settings() {}

    pub(super) fn opened_at_login() -> bool {
        false
    }
}

#[cfg(test)]
use fake as system;

/// macOS as a test wants it, for each thread its own.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::{Cell, RefCell};

    use super::LoginItem;

    /// What macOS makes of a request.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) enum Answer {
        #[default]
        Follows,
        WantsApproval,
        Refuses,
    }

    thread_local! {
        static STATUS: Cell<LoginItem> = const { Cell::new(LoginItem::Off) };
        static ANSWER: Cell<Answer> = const { Cell::new(Answer::Follows) };
        static ASKED: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
        static SETTINGS_OPENED: Cell<usize> = const { Cell::new(0) };
        static AT_LOGIN: Cell<bool> = const { Cell::new(false) };
    }

    pub(crate) fn reset() {
        STATUS.set(LoginItem::Off);
        ANSWER.set(Answer::Follows);
        ASKED.take();
        SETTINGS_OPENED.set(0);
        AT_LOGIN.set(false);
    }

    /// Changed behind our back, as in System Settings.
    pub(crate) fn change(status: LoginItem) {
        STATUS.set(status);
    }

    pub(crate) fn answer(answer: Answer) {
        ANSWER.set(answer);
    }

    pub(crate) fn open_at_login() {
        AT_LOGIN.set(true);
    }

    /// Every request so far.
    pub(crate) fn asked() -> Vec<bool> {
        ASKED.with_borrow(Clone::clone)
    }

    pub(crate) fn settings_opened() -> usize {
        SETTINGS_OPENED.get()
    }

    pub(super) fn is_available() -> bool {
        STATUS.get() != LoginItem::Unavailable
    }

    pub(super) fn status() -> LoginItem {
        STATUS.get()
    }

    pub(super) fn set(on: bool) -> LoginItem {
        ASKED.with_borrow_mut(|asked| asked.push(on));
        match (ANSWER.get(), on) {
            (Answer::Refuses, _) => {}
            (_, false) => STATUS.set(LoginItem::Off),
            (Answer::Follows, true) => STATUS.set(LoginItem::On),
            (Answer::WantsApproval, true) => STATUS.set(LoginItem::NeedsApproval),
        }
        STATUS.get()
    }

    pub(super) fn open_system_settings() {
        SETTINGS_OPENED.set(SETTINGS_OPENED.get() + 1);
    }

    pub(super) fn opened_at_login() -> bool {
        AT_LOGIN.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_app_that_stays_where_it_is_can_be_a_login_item() {
        for (path, installed) in [
            (
                "/Applications/FerrisPass.app/Contents/MacOS/ferrispass",
                true,
            ),
            (
                "/Users/kim/Apps/FerrisPass.app/Contents/MacOS/ferrispass",
                true,
            ),
            ("/Users/kim/ferrispass/target/debug/ferrispass", false),
            ("/ferrispass", false),
            (
                "/private/var/folders/x/T/AppTranslocation/1-2/d/FerrisPass.app/Contents/MacOS/ferrispass",
                false,
            ),
        ] {
            assert_eq!(is_installed_app(Path::new(path)), installed, "{path}");
        }
    }

    #[test]
    fn the_numbers_of_macos_mean_what_its_header_says() {
        assert_eq!(from_status(0), LoginItem::Off);
        assert_eq!(from_status(1), LoginItem::On);
        assert_eq!(from_status(2), LoginItem::NeedsApproval);
        assert_eq!(from_status(3), LoginItem::Off);
        assert_eq!(from_status(77), LoginItem::Off);
    }
}
