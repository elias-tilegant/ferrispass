//! Which process may get the keystrokes of one run.
//!
//! The app in front does not always have the keyboard. A panel can take it and
//! leave the app behind it in front: Spotlight, the login window of a menu bar
//! app, a floating terminal. Who picked the entry decides what that means:
//!
//! - The user selected it (⌘⇧T) and had time to click the place. Whoever has
//!   the keyboard then is the target, a panel as well.
//! - The hotkey picked it by the window in front. That says nothing about a
//!   panel on top of it, so the panel gets nothing.
//!
//! The target is found once, before the first step, and checked before every
//! step. FerrisPass itself is never the target.

use crate::autotype::{
    Outcome,
    window::{self, ForegroundInfo, FrontApp},
};
#[cfg(not(test))]
use crate::platform::front_window;

/// What macOS says about the focus.
pub(super) trait Focus {
    /// The process with the keyboard, or `None` if macOS does not say.
    fn keyboard(&self) -> Option<i32>;
    fn front_app(&self) -> Option<FrontApp>;
    /// `true` if `process` is the app or shows a part of its window.
    fn is_part_of(&self, process: i32, app: i32) -> bool;
}

pub(super) struct MacOs;

/// In a unit test the keyboard stays with the app that
/// [`window::foreground`] names there. The Mac is not asked.
#[cfg(test)]
impl Focus for MacOs {
    fn keyboard(&self) -> Option<i32> {
        Some(window::IN_FRONT_OF_TESTS)
    }

    fn front_app(&self) -> Option<FrontApp> {
        let front = window::foreground()?;
        Some(FrontApp {
            pid: front.pid,
            name: front.app_name,
            id: String::new(),
            path: std::path::PathBuf::new(),
        })
    }

    fn is_part_of(&self, process: i32, app: i32) -> bool {
        process == app
    }
}

#[cfg(not(test))]
impl Focus for MacOs {
    fn keyboard(&self) -> Option<i32> {
        front_window::keyboard()
    }

    fn front_app(&self) -> Option<FrontApp> {
        window::front_app()
    }

    fn is_part_of(&self, process: i32, app: i32) -> bool {
        front_window::is_part_of(process, app)
    }
}

pub(super) struct Target<'a> {
    front: &'a ForegroundInfo,
    /// The process that had the keyboard at the start, if macOS said.
    kept: Option<i32>,
    /// That process is not part of the app in front.
    is_panel: bool,
}

impl<'a> Target<'a> {
    /// `chosen` says that the user selected the entry.
    pub(super) fn find(
        front: &'a ForegroundInfo,
        chosen: bool,
        focus: &impl Focus,
    ) -> Result<Self, Outcome> {
        let kept = focus.keyboard();
        if kept.is_some_and(window::is_own_process) {
            return Err(Outcome::SelfForeground);
        }
        let panel = kept.filter(|&holder| !focus.is_part_of(holder, front.pid));
        match panel {
            Some(panel) if !chosen => Err(Outcome::FocusChanged {
                app_name: window::name_of(panel),
            }),
            // The user can open a panel while FerrisPass stays in front. Only
            // then is there a target.
            None if front.is_self() => Err(Outcome::SelfForeground),
            _ => Ok(Self {
                front,
                kept,
                is_panel: panel.is_some(),
            }),
        }
    }

    /// The focus guard, asked before every step. `Err` carries the name of the
    /// app that is in front or has the keyboard instead.
    pub(super) fn check(&self, focus: &impl Focus) -> Result<(), String> {
        // The keyboard first, because that answer can take a while. AppKit
        // renews its idea of the app in front only when the main thread gets
        // to it, and in this order it has had that while.
        let holder = focus.keyboard();
        match focus.front_app() {
            Some(now) if self.front.same_app(&now) => {}
            Some(now) => return Err(now.name),
            // Foreground became unreadable mid-run - we can no longer prove
            // the target is still focused, so abort rather than type blind.
            None => return Err(String::new()),
        }
        match holder {
            // Not asked again whether it is part of the app: that takes an
            // answer from an app that is busy with our keystrokes.
            Some(holder) if self.kept == Some(holder) => Ok(()),
            // The focus may move within the app. When a panel closes, the app
            // behind it gets the keyboard, and nobody chose that one.
            Some(holder) if !self.is_panel && focus.is_part_of(holder, self.front.pid) => Ok(()),
            Some(holder) => Err(window::name_of(holder)),
            // Not every app answers, and that is no reason to refuse it. The
            // app in front has to do then, and FerrisPass will not.
            None if self.front.is_self() => Err(String::new()),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, path::PathBuf, time::Duration};

    use super::*;
    use crate::autotype::{CancellationToken, TypeOp, TypePlan, run, typer};

    const APP: i32 = 42;
    const HELPER: i32 = 43;
    const PANEL: i32 = 99;
    const OTHER: i32 = 100;

    fn own() -> i32 {
        i32::try_from(std::process::id()).expect("a process id")
    }

    #[derive(Clone, Copy)]
    struct Moment {
        keyboard: Option<i32>,
        front: i32,
        /// The process the app in front names for its focused control.
        control: Option<i32>,
    }

    /// Nothing special: the app in front has the keyboard.
    const USUAL: Moment = Moment {
        keyboard: Some(APP),
        front: APP,
        control: Some(APP),
    };

    const PANEL_ON_TOP: Moment = Moment {
        keyboard: Some(PANEL),
        ..USUAL
    };

    const NO_ANSWER: Moment = Moment {
        keyboard: None,
        control: None,
        ..USUAL
    };

    /// Every question for the keyboard brings the next moment, and the last
    /// one stays. The first is the start of the run, then comes one per step.
    struct Script<'a> {
        moments: &'a [Moment],
        asked: Cell<usize>,
    }

    impl Script<'_> {
        fn now(&self) -> Moment {
            let asked = self.asked.get().saturating_sub(1);
            self.moments[asked.min(self.moments.len() - 1)]
        }
    }

    impl Focus for Script<'_> {
        fn keyboard(&self) -> Option<i32> {
            self.asked.set(self.asked.get() + 1);
            self.now().keyboard
        }

        fn front_app(&self) -> Option<FrontApp> {
            let pid = self.now().front;
            Some(FrontApp {
                pid,
                name: format!("app {pid}"),
                id: String::new(),
                path: PathBuf::new(),
            })
        }

        fn is_part_of(&self, process: i32, app: i32) -> bool {
            process == app || (app == self.now().front && self.now().control == Some(process))
        }
    }

    /// A whole run of four steps. Returns the outcome and how many were typed.
    fn run_in(front: &ForegroundInfo, chosen: bool, moments: &[Moment]) -> (Outcome, usize) {
        let plan = TypePlan {
            cancellation: CancellationToken::new(),
            entry_title: "GitHub".into(),
            entry_id: "id".into(),
            ops: vec![
                TypeOp::Text("alice".into()),
                TypeOp::Tab,
                TypeOp::SecretText("secret".into()),
                TypeOp::Return,
            ],
            expected_foreground: front.clone(),
            chosen,
        };
        let focus = Script {
            moments,
            asked: Cell::new(0),
        };
        let mut typed = 0;
        let outcome = run(plan, &focus, |plan, guard| {
            let count = |_: &TypeOp| {
                typed += 1;
                Ok(())
            };
            typer::perform_ops(&plan.ops, Duration::ZERO, guard, &plan.cancellation, count)
        });
        (outcome, typed)
    }

    fn front(pid: i32, app_name: &str) -> ForegroundInfo {
        ForegroundInfo {
            pid,
            app_name: app_name.into(),
            window_title: "Login".into(),
            browser: false,
        }
    }

    fn types_everything(chosen: bool, moments: &[Moment]) -> bool {
        let (outcome, typed) = run_in(&front(APP, "TextEdit"), chosen, moments);
        matches!(outcome, Outcome::Typed { .. }) && typed == 4
    }

    /// How many steps were typed before the focus was found elsewhere.
    fn stops_after(chosen: bool, moments: &[Moment]) -> Option<usize> {
        let (outcome, typed) = run_in(&front(APP, "TextEdit"), chosen, moments);
        matches!(outcome, Outcome::FocusChanged { .. }).then_some(typed)
    }

    #[test]
    fn the_app_in_front_gets_the_entry() {
        assert!(types_everything(true, &[USUAL]));
        assert!(types_everything(false, &[USUAL]));
    }

    #[test]
    fn a_chosen_entry_goes_into_the_panel_with_the_keyboard() {
        assert!(types_everything(true, &[PANEL_ON_TOP]));
    }

    #[test]
    fn the_hotkey_types_nothing_into_a_panel() {
        assert_eq!(stops_after(false, &[PANEL_ON_TOP]), Some(0));
        // It opens during the run.
        assert_eq!(stops_after(false, &[USUAL, USUAL, PANEL_ON_TOP]), Some(1));
    }

    #[test]
    fn a_chosen_entry_stops_when_the_keyboard_moves_on() {
        let third = Moment {
            keyboard: Some(OTHER),
            ..USUAL
        };
        let to_third = [PANEL_ON_TOP, PANEL_ON_TOP, PANEL_ON_TOP, third];
        assert_eq!(stops_after(true, &to_third), Some(2));
        // From the app to a panel nobody clicked at the start.
        assert_eq!(stops_after(true, &[USUAL, USUAL, PANEL_ON_TOP]), Some(1));
    }

    #[test]
    fn a_panel_that_closes_does_not_hand_the_rest_to_the_app_behind_it() {
        let closes = [PANEL_ON_TOP, PANEL_ON_TOP, USUAL];
        assert_eq!(stops_after(true, &closes), Some(1));
    }

    #[test]
    fn a_helper_confirmed_once_is_not_questioned_again() {
        let web_view = Moment {
            keyboard: Some(HELPER),
            control: Some(HELPER),
            ..USUAL
        };
        let app_is_busy = Moment {
            control: None,
            ..web_view
        };
        for chosen in [true, false] {
            assert!(types_everything(chosen, &[web_view, app_is_busy]));
            // Between a web view and a field of the app itself, both ways.
            assert!(types_everything(chosen, &[web_view, USUAL, web_view]));
            assert!(types_everything(chosen, &[USUAL, web_view]));
        }
        // Never confirmed.
        assert_eq!(stops_after(false, &[app_is_busy]), Some(0));
    }

    #[test]
    fn without_an_answer_the_app_in_front_decides() {
        for chosen in [true, false] {
            assert!(types_everything(chosen, &[NO_ANSWER]));
            assert!(types_everything(chosen, &[USUAL, NO_ANSWER]));
        }
        assert!(types_everything(true, &[PANEL_ON_TOP, NO_ANSWER]));
    }

    #[test]
    fn another_app_in_front_stops_the_run() {
        let switched = |keyboard| Moment {
            keyboard,
            front: OTHER,
            control: keyboard,
        };
        // With the keyboard, without an answer, and behind a panel that still
        // has it. The app changes while the keyboard is asked for.
        for start in [USUAL, NO_ANSWER, PANEL_ON_TOP] {
            for keyboard in [Some(OTHER), None, start.keyboard] {
                let moments = [start, start, switched(keyboard)];
                assert_eq!(stops_after(true, &moments), Some(1));
            }
        }
        let (outcome, _) = run_in(
            &front(APP, "TextEdit"),
            true,
            &[USUAL, switched(Some(OTHER))],
        );
        let named = "app 100";
        assert!(matches!(outcome, Outcome::FocusChanged { app_name } if app_name == named));
    }

    #[test]
    fn ferrispass_is_never_the_target() {
        let refused = |front: &ForegroundInfo, chosen, moment| {
            let (outcome, typed) = run_in(front, chosen, &[moment]);
            matches!(outcome, Outcome::SelfForeground) && typed == 0
        };
        // A panel of its own over another app.
        let own_panel = Moment {
            keyboard: Some(own()),
            ..USUAL
        };
        for chosen in [true, false] {
            assert!(refused(&front(APP, "TextEdit"), chosen, own_panel));
        }
        // Its window, with and without an answer, under any name.
        let own_window = |keyboard| Moment {
            keyboard,
            front: own(),
            control: keyboard,
        };
        for keyboard in [Some(own()), None] {
            assert!(refused(
                &front(own(), "Renamed"),
                true,
                own_window(keyboard)
            ));
        }
        // The window of a second FerrisPass.
        assert!(refused(&front(APP, "FerrisPass"), true, USUAL));
        assert!(refused(&front(APP, "FerrisPass"), true, NO_ANSWER));
    }

    #[test]
    fn a_panel_over_ferrispass_can_be_chosen() {
        let ferrispass = front(own(), "FerrisPass");
        let over_us = |keyboard| Moment {
            keyboard,
            front: own(),
            control: Some(own()),
        };
        let panel = over_us(Some(PANEL));
        let (outcome, typed) = run_in(&ferrispass, true, &[panel]);
        assert!(matches!(outcome, Outcome::Typed { .. }));
        assert_eq!(typed, 4);
        // The panel closes, or nobody knows whether it did.
        for keyboard in [Some(own()), None] {
            let (outcome, typed) = run_in(&ferrispass, true, &[panel, panel, over_us(keyboard)]);
            assert!(matches!(outcome, Outcome::FocusChanged { .. }));
            assert_eq!(typed, 1);
        }
    }

    #[test]
    fn a_vault_locked_while_the_keyboard_is_asked_for_stays_silent() {
        struct Locks<'a>(&'a CancellationToken);
        impl Focus for Locks<'_> {
            fn keyboard(&self) -> Option<i32> {
                self.0.cancel();
                Some(PANEL)
            }
            fn front_app(&self) -> Option<FrontApp> {
                None
            }
            fn is_part_of(&self, _: i32, _: i32) -> bool {
                false
            }
        }
        let cancellation = CancellationToken::new();
        let plan = TypePlan {
            cancellation: cancellation.clone(),
            entry_title: "GitHub".into(),
            entry_id: "id".into(),
            ops: vec![TypeOp::Tab],
            expected_foreground: front(APP, "TextEdit"),
            chosen: false,
        };
        let outcome = run(plan, &Locks(&cancellation), |_, _| {
            panic!("there is no target")
        });
        assert!(matches!(outcome, Outcome::Cancelled));
    }
}
