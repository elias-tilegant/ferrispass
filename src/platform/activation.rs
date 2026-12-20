//! Showing the quick access panel while FerrisPass is hidden.
//!
//! macOS shows no window of a hidden app. Opening the panel over a hidden
//! FerrisPass, hidden from the Dock or with Cmd+W, unhides the whole app, and
//! the main window comes back on screen with the panel. So when the app is
//! hidden, the panel takes these steps, in this order:
//!
//! 1. [`app_is_hidden`] says whether it is; only then do the next steps run.
//! 2. [`unhide_without_activation`] unhides the app without making it the
//!    active app, so the app the user works in stays in front.
//! 3. Before opening the panel, [`order_out_app_windows`] orders out
//!    non-minimized windows that hide with the app and are either visible
//!    or the app's single GPUIWindow. Skip the menu bar item in both cases.
//! 4. When the panel has closed, [`order_front`] puts back the windows step
//!    3 took away, and [`hide_app`] hides the app again right after. An
//!    unhide brings back only the windows that were on screen when the app
//!    was hidden, so a window still ordered out at the hide would stay off
//!    the screen when the user brings the app back with a click in the Dock
//!    or Cmd+Tab, and the next panel over the hidden app would find it
//!    missing too. When the panel closes because the user asked for the
//!    main window (Cmd+O, Unlock, New, the menu's Settings), the app is not
//!    hidden again: [`order_front`] puts back the windows, and the panel
//!    activates the app as it always does for that.
//!
//! A visible, minimized or windowless app needs none of this: there the panel
//! opens and closes as it always does.
//!
//! Every call here is a safe AppKit call through objc2-app-kit, and each one
//! first makes sure it runs on the main thread (`MainThreadMarker::new()`);
//! off the main thread it does nothing and [`app_is_hidden`] says no. No
//! window handle or pointer comes from GPUI: the windows are the ones
//! `NSApplication` lists, each held only for the call and released after it.
//! The AppKit types come with the objc2-app-kit features GPUI and the GPUI Kit
//! turn on for their own use of the crate.
//!
//! Tests put a fake in place of AppKit for the whole test build
//! (`fake::hide_for_test`): the fake notes the calls in the order they come,
//! and in place of hiding the app, which the test platform cannot do, it
//! keeps AppKit's rule for which windows a hide takes along and an unhide
//! brings back.

#![forbid(unsafe_code)]

use gpui::App;

/// The windows [`order_out_app_windows`] took off the screen, by their
/// window numbers, so that [`order_front`] can put them back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeptOut(Vec<isize>);

/// Whether FerrisPass is hidden, as after Hide in the Dock. `false` off the main thread
/// and on other platforms.
pub fn app_is_hidden() -> bool {
    system::app_is_hidden()
}

/// Unhides FerrisPass without making it the active app.
pub fn unhide_without_activation() {
    system::unhide_without_activation();
}

/// Applies the window filter after unhide and keeps the selected window
/// numbers for the next hide.
pub fn order_out_app_windows() -> KeptOut {
    KeptOut(system::order_out_app_windows())
}

/// Puts the windows of `kept` back on screen, in front.
pub fn order_front(kept: &KeptOut) {
    system::order_front(&kept.0);
}

/// Hides FerrisPass again.
pub fn hide_app(cx: &mut App) {
    system::hide_app(cx);
}

#[cfg(any(test, target_os = "macos"))]
#[derive(Clone, Copy)]
struct WindowFacts {
    number: isize,
    visible: bool,
    can_hide: bool,
    minimized: bool,
    is_gpui_window: bool,
}

#[cfg(any(test, target_os = "macos"))]
fn goes_off_screen(window: WindowFacts, item: Option<isize>) -> bool {
    // The app creates one GPUIWindow. It stays open until quit and
    // hides with the app. A panel or a native dialog can also become
    // main, so that capability alone cannot identify the window.
    Some(window.number) != item
        && window.can_hide
        && !window.minimized
        && (window.visible || window.is_gpui_window)
}

/// AppKit, on the main thread.
#[cfg(all(target_os = "macos", not(test)))]
mod system {
    use super::{WindowFacts, goes_off_screen};
    use crate::platform::status_item;
    use gpui::App;
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;

    pub(super) fn app_is_hidden() -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        NSApplication::sharedApplication(mtm).isHidden()
    }

    pub(super) fn unhide_without_activation() {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        NSApplication::sharedApplication(mtm).unhideWithoutActivation();
    }

    pub(super) fn order_out_app_windows() -> Vec<isize> {
        let Some(mtm) = MainThreadMarker::new() else {
            return Vec::new();
        };
        let mut kept = Vec::new();
        let item = status_item::window_number();
        for window in NSApplication::sharedApplication(mtm).windows().iter() {
            let facts = WindowFacts {
                number: window.windowNumber(),
                visible: window.isVisible(),
                can_hide: window.canHide(),
                minimized: window.isMiniaturized(),
                // gpui-pre-macos 0.3.8 registers GPUIWindow and GPUIPanel
                // separately. Recheck this when updating GPUI.
                is_gpui_window: window.class().name() == c"GPUIWindow",
            };
            if goes_off_screen(facts, item) {
                kept.push(facts.number);
                window.orderOut(None);
            }
        }
        kept
    }

    pub(super) fn order_front(kept: &[isize]) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        for window in NSApplication::sharedApplication(mtm).windows().iter() {
            if kept.contains(&window.windowNumber()) {
                window.orderFront(None);
            }
        }
    }

    pub(super) fn hide_app(cx: &mut App) {
        cx.hide();
    }
}

/// Elsewhere an app is never hidden this way, and there is nothing to do.
#[cfg(all(not(target_os = "macos"), not(test)))]
mod system {
    use gpui::App;

    pub(super) fn app_is_hidden() -> bool {
        false
    }

    pub(super) fn unhide_without_activation() {}

    pub(super) fn order_out_app_windows() -> Vec<isize> {
        Vec::new()
    }

    pub(super) fn order_front(_: &[isize]) {}

    pub(super) fn hide_app(_: &mut App) {}
}

#[cfg(test)]
use fake as system;

/// The stand-in for AppKit in the test build. Its state belongs to the
/// thread, so each test sees only its own calls.
///
/// It notes each call in the order it comes, and keeps AppKit's rule for a
/// hidden app as far as the panel meets it: hiding takes the app's windows
/// that are on the screen off it, and unhiding brings back exactly those,
/// not a window that was already ordered out when the app was hidden. The
/// main window starts on screen. Two auxiliary windows stay out of sight,
/// one ordered out and one minimized. The menu bar item stays on screen.
#[cfg(test)]
pub(crate) mod fake {
    use super::{WindowFacts, goes_off_screen};
    use crate::platform::status_item;
    use std::cell::{Cell, RefCell};

    use gpui::App;

    /// One call into `activation`, as the fake noted it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Step {
        Unhide,
        OrderOut,
        OrderFront,
        /// Hiding the app, with the number of windows GPUI listed then.
        Hide {
            windows: usize,
        },
    }

    /// The number the fake gives the main window.
    pub(crate) const MAIN_WINDOW: isize = 1;

    thread_local! {
        static DELAY_VISIBILITY: Cell<bool> = const { Cell::new(false) };
        static RESTORING: Cell<bool> = const { Cell::new(false) };
        static HIDDEN: Cell<bool> = const { Cell::new(false) };
        /// The app's windows on the screen.
        static ON_SCREEN: RefCell<Vec<isize>> = RefCell::new(vec![MAIN_WINDOW]);
        /// The windows the last hide took off the screen.
        static BACK_ON_UNHIDE: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
        static STEPS: RefCell<Vec<Step>> = const { RefCell::new(Vec::new()) };
    }

    /// A visible app with its main window on the screen, and no calls, as
    /// at the start of a test.
    pub(crate) fn reset() {
        DELAY_VISIBILITY.set(false);
        RESTORING.set(false);
        HIDDEN.set(false);
        ON_SCREEN.set(vec![MAIN_WINDOW]);
        BACK_ON_UNHIDE.set(Vec::new());
        STEPS.set(Vec::new());
    }

    /// The user hides the app from the Dock.
    pub(crate) fn hide_for_test() {
        hide();
    }

    /// The main window is on its way back but isVisible still says no
    /// when the panel checks. It will appear unless ordered out.
    pub(crate) fn delay_visibility_for_test() {
        DELAY_VISIBILITY.set(true);
    }

    /// The user brings the hidden app back, as a click in the Dock or
    /// Cmd+Tab does.
    pub(crate) fn unhide_for_test() {
        unhide();
    }

    /// The calls so far, in the order they came.
    pub(crate) fn steps() -> Vec<Step> {
        STEPS.with_borrow(Clone::clone)
    }

    /// The menu bar item stays on screen even while the app is hidden.
    pub(crate) fn on_screen() -> Vec<isize> {
        ON_SCREEN.with_borrow(Clone::clone)
    }

    fn note(step: Step) {
        STEPS.with_borrow_mut(|steps| steps.push(step));
    }

    /// AppKit's hide: the windows on the screen go off it, and are the ones
    /// the next unhide brings back.
    fn hide() {
        if !HIDDEN.replace(true) {
            let item = status_item::window_number();
            let (remaining, hidden) = ON_SCREEN
                .take()
                .into_iter()
                .partition(|&number| Some(number) == item);
            ON_SCREEN.set(remaining);
            BACK_ON_UNHIDE.set(hidden);
        }
    }

    fn unhide() {
        if HIDDEN.replace(false) {
            let back = BACK_ON_UNHIDE.take();
            RESTORING.set(DELAY_VISIBILITY.replace(false) && back.contains(&MAIN_WINDOW));
            put_on_screen(&back);
        }
    }

    pub(crate) fn put_on_screen(windows: &[isize]) {
        ON_SCREEN.with_borrow_mut(|shown| {
            for window in windows {
                if !shown.contains(window) {
                    shown.push(*window);
                }
            }
        });
    }

    pub(super) fn app_is_hidden() -> bool {
        HIDDEN.get()
    }

    pub(super) fn unhide_without_activation() {
        note(Step::Unhide);
        unhide();
    }

    pub(super) fn order_out_app_windows() -> Vec<isize> {
        note(Step::OrderOut);
        let item = status_item::window_number();
        let restoring = RESTORING.replace(false);
        let (mut kept, remaining): (Vec<_>, Vec<_>) =
            ON_SCREEN.take().into_iter().partition(|&number| {
                goes_off_screen(
                    WindowFacts {
                        number,
                        visible: !restoring || number != MAIN_WINDOW,
                        can_hide: true,
                        minimized: false,
                        is_gpui_window: number == MAIN_WINDOW,
                    },
                    item,
                )
            });
        ON_SCREEN.set(remaining);
        // AppKit also lists windows that were off screen before Hide.
        // Neither one should be brought forward when the panel closes.
        for (number, minimized) in [(3, false), (4, true)] {
            debug_assert_ne!(Some(number), item);
            if goes_off_screen(
                WindowFacts {
                    number,
                    visible: false,
                    can_hide: true,
                    minimized,
                    is_gpui_window: false,
                },
                item,
            ) {
                kept.push(number);
            }
        }
        kept
    }

    pub(super) fn order_front(kept: &[isize]) {
        note(Step::OrderFront);
        put_on_screen(kept);
    }

    pub(super) fn hide_app(cx: &mut App) {
        // Hiding the app can cancel a tracked menu.
        status_item::fake::dismiss_menu();
        note(Step::Hide {
            windows: cx.windows().len(),
        });
        hide();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::status_item;

    #[test]
    fn only_a_main_window_can_bypass_the_visibility_check() {
        let restoring = WindowFacts {
            number: fake::MAIN_WINDOW,
            visible: false,
            can_hide: true,
            minimized: false,
            is_gpui_window: true,
        };
        assert!(goes_off_screen(restoring, None));
        assert!(!goes_off_screen(restoring, Some(restoring.number)));
        let other = WindowFacts {
            is_gpui_window: false,
            ..restoring
        };
        assert!(!goes_off_screen(other, None));
        assert!(goes_off_screen(
            WindowFacts {
                visible: true,
                ..other
            },
            None
        ));
        for visible in [false, true] {
            assert!(!goes_off_screen(
                WindowFacts {
                    visible,
                    minimized: true,
                    ..restoring
                },
                None
            ));
            assert!(!goes_off_screen(
                WindowFacts {
                    visible,
                    can_hide: false,
                    ..restoring
                },
                None
            ));
        }
    }

    #[test]
    fn the_shared_rule_never_takes_the_menu_bar_item_off_the_screen() {
        let window = WindowFacts {
            number: 42,
            is_gpui_window: false,
            visible: true,
            can_hide: true,
            minimized: false,
        };
        assert!(goes_off_screen(window, None));
        assert!(goes_off_screen(window, Some(41)));
        assert!(!goes_off_screen(window, Some(42)));
        for excluded in [
            WindowFacts {
                visible: false,
                ..window
            },
            WindowFacts {
                can_hide: false,
                ..window
            },
            WindowFacts {
                minimized: true,
                ..window
            },
        ] {
            assert!(!goes_off_screen(excluded, None));
        }
    }

    #[test]
    fn the_menu_bar_item_stays_when_the_app_windows_are_ordered_out() {
        fake::reset();
        status_item::fake::enable();
        let _events = status_item::install().unwrap();
        fake::hide_for_test();
        assert!(status_item::fake::item_on_screen());
        unhide_without_activation();
        let kept = order_out_app_windows();
        assert_eq!(kept, KeptOut(vec![fake::MAIN_WINDOW]));
        assert!(status_item::fake::item_on_screen());
        assert_eq!(fake::on_screen(), [status_item::window_number().unwrap()]);
    }

    #[test]
    fn macos_checks_the_same_window_facts_before_ordering_out() {
        let code = crate::ui::ds::components::probe::code_only(include_str!("activation.rs"));
        let body: String = code
            .split_once("#[cfg(all(target_os = \"macos\", not(test)))]")
            .unwrap()
            .1
            .split_once("fn order_out_app_windows()")
            .unwrap()
            .1
            .split_once("fn order_front(")
            .unwrap()
            .0
            .split_whitespace()
            .collect();
        assert!(body.contains("letitem=status_item::window_number();"));
        assert!(body.contains(concat!(
            "letfacts=WindowFacts{number:window.windowNumber(),visible:window.isVisible(),can_hide:window.canHide(),",
            "minimized:window.isMiniaturized(),is_gpui_window:window.class().name()==c\"GPUIWindow\",};",
            "ifgoes_off_screen(facts,item){kept.push(facts.number);window.orderOut(None);}"
        )));
        for call in ["isVisible(", "canHide(", "orderOut(", "letitem=", "if"] {
            assert_eq!(body.matches(call).count(), 1, "{call}");
        }
    }
}
