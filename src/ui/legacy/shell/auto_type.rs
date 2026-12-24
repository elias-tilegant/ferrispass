//! The Auto-Type actions and the typing run behind them.

use super::*;
use crate::ui::widgets::line;

/// Shown when the app in front has no window to type into.
const AUTO_TYPE_NO_WINDOW: &str =
    "No window is in front. Switch to the window you want to fill and try again.";

/// Shown when the entry was deleted after the user selected it.
const AUTO_TYPE_ENTRY_GONE: &str =
    "The selected entry was deleted or is in the Trash, so Auto-Type does not type it.";

/// The longest window title a notification shows.
const AUTO_TYPE_TITLE_CHARS: usize = 80;

impl AppShell {
    /// Global-hotkey route. Reads the window in front, finds the one entry
    /// that matches it (`autotype::matcher`), and types the configured
    /// sequence into it. All preconditions surface as
    /// a toast notification - silent failure here would have the
    /// feature looking broken (the user pressed the hotkey, nothing
    /// happened, no clue why).
    pub(super) fn on_action_perform_auto_type(
        &mut self,
        _: &PerformAutoType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cancellation = self.state.read(cx).auto_type_cancellation();
        self.perform_auto_type(None, cancellation, window, cx);
    }

    /// In-app ⌘⇧T route: types the *currently-selected* entry after a
    /// short countdown. The countdown is what lets the user press the
    /// shortcut from inside FerrisPass and still aim the keystrokes
    /// at a different window - the global hotkey is the better
    /// ergonomic, but this is the discoverable in-app entry point.
    pub(super) fn on_action_perform_auto_type_for_selected(
        &mut self,
        _: &PerformAutoTypeForSelected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry_id) = self.selected_entry_id(cx) else {
            window.push_notification("Select an entry first.", cx);
            return;
        };
        // Quick preconditions check before we surface a countdown the
        // user would be waiting for in vain. Permission + vault-open
        // are the load-bearing ones; foreground is deferred to the
        // moment the typing happens (it'll have changed by then).
        if !autotype::permissions::is_trusted() {
            window.push_notification(
                "Auto-Type needs Accessibility access. Open Settings → Auto-Type to grant.",
                cx,
            );
            return;
        }
        if !matches!(
            self.state.read(cx).vault_status(),
            crate::app::VaultStatus::Open { .. }
        ) {
            window.push_notification("Unlock the vault first.", cx);
            return;
        }
        window.push_notification(
            format!(
                "Auto-Type starting in {AUTO_TYPE_COUNTDOWN_SECS} s - switch to the target window."
            ),
            cx,
        );
        self.auto_type_after_countdown(entry_id, cx);
    }

    /// Types `entry_id` once the countdown has run out. A lock or another
    /// vault on the way ends the run silently, and so does the quick access
    /// panel opening meanwhile, unless it is still open when the countdown
    /// ends: then `perform_auto_type` says why nothing was typed.
    fn auto_type_after_countdown(&mut self, entry_id: String, cx: &mut Context<Self>) {
        let cancellation = self.state.read(cx).auto_type_cancellation();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(AUTO_TYPE_COUNTDOWN_SECS))
                .await;
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.perform_auto_type(Some(entry_id.clone()), cancellation.clone(), window, cx);
            });
        })
        .detach();
    }

    /// The way in for the global Auto-Type shortcut, from the app-level loop
    /// in `services::hotkeys`. The run needs this window (its notifications
    /// land there), so it goes through the window handle rather than
    /// `App::dispatch_action`, which routes through `active_window()`: that
    /// is `None` while another app holds the focus, which is exactly when
    /// the shortcut is pressed. A window that is gone ends it quietly.
    pub(crate) fn dispatch_global_auto_type(shell: Entity<AppShell>, cx: &mut gpui::App) {
        let window_handle = shell.read(cx).window_handle;
        let _ = window_handle.update(cx, |_root, window, app| {
            shell.update(app, |shell, cx| {
                let cancellation = shell.state.read(cx).auto_type_cancellation();
                shell.perform_auto_type(None, cancellation, window, cx);
            });
        });
    }

    /// Shared implementation between the global-hotkey and in-app
    /// routes. `force_entry_id` = `Some(id)` skips the URL-matching
    /// step and types the given entry's credentials regardless of
    /// the foreground app.
    ///
    /// Two-phase flow against `autotype`'s orchestrator: `prepare`
    /// validates everything and produces an owned `TypePlan` on the
    /// foreground (cheap, must hold the AppState borrow to read the
    /// cleartext password); `execute` runs the blocking typer on a
    /// background task. The completion result is mapped back through
    /// the same `Outcome` enum the orchestrator uses everywhere else, so
    /// `TypingFailed` actually reaches the user instead of being silently
    /// swallowed by a fire-and-forget spawn.
    pub(super) fn perform_auto_type(
        &mut self,
        force_entry_id: Option<String>,
        cancellation: autotype::CancellationToken,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(test)]
        tests::note_run(window.window_handle());
        // The quick access panel has the keyboard while the app behind it
        // stays in front: whatever Auto-Type typed now would land in the
        // panel's search field. Opening the panel stops a run
        // (`ui::windows::panel::open`), and no run types while it is open.
        let panel_open = crate::ui::windows::panel::is_open(cx);
        // Stale countdowns and queued hotkey work are deliberately silent,
        // except a run the panel stopped while the panel is still open.
        if cancellation.is_cancelled() {
            if panel_open {
                say_the_panel_is_open(window, cx);
            }
            return;
        }
        if panel_open {
            say_the_panel_is_open(window, cx);
            return;
        }
        let Some(foreground) = autotype::window::foreground() else {
            window.push_notification(AUTO_TYPE_NO_WINDOW, cx);
            return;
        };

        // Build the orchestrator input under a single AppState read.
        // The closure captures `&VaultDocument` for the password
        // resolver - that borrow is alive only while `prepare` runs,
        // which is synchronous.
        let template = self.settings(cx).auto_type_sequence.clone();
        let prepared: Result<autotype::TypePlan, autotype::Outcome> = {
            let state = self.state.read(cx);
            match state.vault_status() {
                crate::app::VaultStatus::Open { document, .. } => {
                    let snapshot = document.snapshot_rc();
                    autotype::prepare(autotype::PerformInput {
                        cancellation,
                        foreground: foreground.clone(),
                        snapshot: &snapshot,
                        resolve_password: &|id: &str| document.password_for_entry(id),
                        sequence_template: &template,
                        force_entry_id,
                    })
                }
                _ => Err(autotype::Outcome::VaultLocked),
            }
        };

        let plan = match prepared {
            Ok(plan) => plan,
            Err(outcome) => {
                self.notify_auto_type_outcome(outcome, &foreground, window, cx);
                return;
            }
        };

        // Mark recently-used now - the typing succeeds asynchronously,
        // but from the user's perspective they've authenticated with
        // this entry the moment they pressed the hotkey. (Background
        // task failure still surfaces via the notification.)
        self.state
            .update(cx, |state, _| state.mark_entry_used(&plan.entry_id));

        // Spawn the (blocking) typer on a background task. The plan
        // - and the cleartext password it carries inside its TypeOps
        // - is moved into the task and dropped when the task ends.
        let completion_cancellation = plan.cancellation.clone();
        let task = cx.background_spawn(async move { autotype::execute(plan) });
        let foreground_for_callback = foreground;
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                if completion_cancellation.is_cancelled() {
                    return;
                }
                shell.notify_auto_type_outcome(outcome, &foreground_for_callback, window, cx);
            });
        })
        .detach();
    }

    /// Translate an `autotype::Outcome` into a single user-facing
    /// toast. Centralised so the success and every failure path land
    /// through the same wording table, which makes copy-edits a
    /// one-place change and stops the UI from claiming success on a
    /// typer error.
    fn notify_auto_type_outcome(
        &mut self,
        outcome: autotype::Outcome,
        foreground: &autotype::ForegroundInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use autotype::Outcome;
        match outcome {
            Outcome::Cancelled => {}
            Outcome::Typed { entry_title } => {
                window.push_notification(format!("Auto-typed {}.", line(&entry_title)), cx);
            }
            Outcome::NotTrusted => {
                window.push_notification(
                    "Auto-Type needs Accessibility access. Open Settings → Auto-Type to grant.",
                    cx,
                );
            }
            Outcome::NoForeground => {
                window.push_notification(AUTO_TYPE_NO_WINDOW, cx);
            }
            Outcome::SelfForeground => {
                window.push_notification(
                    "Switch to your target window before triggering Auto-Type.",
                    cx,
                );
            }
            Outcome::VaultLocked => {
                window.push_notification("Unlock the vault first.", cx);
            }
            Outcome::NoMatch => {
                window.push_notification(no_match_message(foreground, false), cx);
            }
            Outcome::HeldBackInBrowser => {
                window.push_notification(no_match_message(foreground, true), cx);
            }
            Outcome::SeveralMatches => {
                window.push_notification(several_matches_message(foreground), cx);
            }
            Outcome::EntryGone => {
                window.push_notification(AUTO_TYPE_ENTRY_GONE, cx);
            }
            Outcome::NoPassword => {
                window.push_notification("The matched entry has no password set.", cx);
            }
            Outcome::AutoTypeDisabled { entry_title } => {
                window.push_notification(
                    format!(
                        "Auto-Type is disabled for \"{}\" (KeePass entry setting).",
                        line(&entry_title)
                    ),
                    cx,
                );
            }
            Outcome::BadSequence(error) => {
                // Cache for the Settings tab and surface inline so the
                // user knows which knob to turn.
                window.push_notification(format!("Auto-Type sequence invalid: {error}"), cx);
                self.auto_type_sequence_error = Some(error);
            }
            Outcome::TypingFailed(message) => {
                window.push_notification(format!("Auto-Type failed: {message}"), cx);
            }
            Outcome::FocusChanged { app_name } => {
                let message = if app_name.is_empty() {
                    "Auto-Type cancelled - the target window lost focus.".to_string()
                } else {
                    format!("Auto-Type cancelled - {app_name} has the keyboard focus.")
                };
                window.push_notification(message, cx);
            }
        }
    }
}

/// Tells the main window that Auto-Type typed nothing because the quick
/// access panel is open.
fn say_the_panel_is_open(window: &mut Window, cx: &mut gpui::App) {
    #[cfg(test)]
    tests::note_held_back();
    window.push_notification("Auto-Type typed nothing because Quick Access is open.", cx);
}

/// The app in front, and its window with the title if there is one.
fn in_words(foreground: &autotype::ForegroundInfo) -> (&str, String) {
    let app = match foreground.app_name.trim() {
        "" => "the app in front",
        name => name,
    };
    // The title is another app's text: one line, and not a page of it.
    let mut title = foreground
        .window_title
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if let Some((end, _)) = title.char_indices().nth(AUTO_TYPE_TITLE_CHARS) {
        title.truncate(end);
        title.push('…');
    }
    if title.is_empty() {
        (app, app.to_string())
    } else {
        (app, format!("\"{title}\" in {app}"))
    }
}

fn several_matches_message(foreground: &autotype::ForegroundInfo) -> String {
    let (_, window) = in_words(foreground);
    format!(
        "More than one entry matches {window}. Select the right one in FerrisPass and press ⌘⇧T."
    )
}

/// Says what the hotkey saw and what to do about it.
///
/// Matching is strict on purpose, and the KeePass way to widen it is a window
/// association. FerrisPass has no editor for those, so the text names the app
/// that does. In a browser no association is used; `held_back` says that one
/// would have matched, and then the text gives that as the reason. Without a
/// title none can match, and the text does not send anyone to add one.
fn no_match_message(foreground: &autotype::ForegroundInfo, held_back: bool) -> String {
    let (app, window) = in_words(foreground);

    if foreground.browser {
        let what = if held_back {
            format!("A window association matches {window}, but is not used there.")
        } else {
            format!("No entry is picked for {window}.")
        };
        format!(
            "{what} {app} opens web pages, and a page chooses its own title. Check the address, \
             select the entry in FerrisPass and press ⌘⇧T."
        )
    } else if window == app {
        format!(
            "No matching entry for {app}: its window has no title FerrisPass can read. Select \
             the entry in FerrisPass and press ⌘⇧T."
        )
    } else {
        format!(
            "No matching entry for {window}. To match this window, add an Auto-Type window \
             association to the entry in KeePassXC."
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
    use gpui::TestAppContext;

    use super::*;
    use crate::app::services::hotkeys;
    use crate::app::services::settings::change_in_memory;
    use crate::autotype::hotkey::fake;
    use crate::clipboard::{AccessBehavior, fake::FakePasteboard};

    thread_local! {
        static RUNS: RefCell<Vec<AnyWindowHandle>> = const { RefCell::new(Vec::new()) };
        static HELD_BACK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Called where a run types nothing because the quick access panel is
    /// open, in test builds.
    pub(super) fn note_held_back() {
        HELD_BACK.with(|held| held.set(held.get() + 1));
    }

    fn held_back() -> usize {
        HELD_BACK.with(std::cell::Cell::get)
    }

    /// Called at the top of `perform_auto_type` in test builds, with the
    /// window it runs in.
    pub(super) fn note_run(window: AnyWindowHandle) {
        RUNS.with(|runs| runs.borrow_mut().push(window));
    }

    fn runs() -> Vec<AnyWindowHandle> {
        RUNS.with(|runs| runs.borrow().clone())
    }

    fn pressed(id: u32) -> GlobalHotKeyEvent {
        GlobalHotKeyEvent {
            id,
            state: HotKeyState::Pressed,
        }
    }

    /// The Auto-Type shortcut used to have a loop of its own on the main
    /// window. It now shares the app-level loop with the quick access
    /// shortcut, and a press still runs Auto-Type once, in the main window.
    /// A press of the quick access shortcut does not.
    #[gpui::test]
    fn the_auto_type_hotkey_still_reaches_the_shell(cx: &mut TestAppContext) {
        fake::reset();
        RUNS.with(|runs| runs.borrow_mut().clear());
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::app::actions::init(cx);
            ClipboardService::install_for_test(
                cx,
                Box::new(FakePasteboard::new(AccessBehavior::Default)),
            );
        });
        let state = cx.new(|_| AppState::default());
        cx.update(|cx| crate::app::open_main_window_for_test(cx, state));
        cx.run_until_parked();
        let shell = cx
            .update(|cx| crate::app::with_shared_shell(cx, |_, cx| cx.entity()))
            .expect("the main window's shell");
        let main_window = shell.read_with(cx, |shell, _| shell.window_handle);
        shell.update(cx, |shell, cx| {
            change_in_memory(cx, |settings| {
                settings.quick_access_hotkey_enabled = true;
                settings.auto_type_enabled = true;
            });
            shell.sync_auto_type_listener(cx);
        });
        let registered = cx.update(|cx| hotkeys::registered(cx));
        let auto_type = registered.auto_type.expect("Auto-Type registered");
        let quick_access = registered.quick_access.expect("quick access registered");

        // Two presses: the first opens the panel, the second closes it.
        for _ in 0..2 {
            fake::send(pressed(quick_access));
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
        }
        assert!(runs().is_empty(), "the quick access shortcut ran Auto-Type");
        assert!(!cx.update(|cx| crate::ui::windows::panel::is_open(cx)));

        fake::send(pressed(auto_type));
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        assert_eq!(
            runs(),
            vec![main_window],
            "one press, one Auto-Type run, in the main window"
        );
    }

    /// A shortcut switched off reacts to nothing: an event with the id it
    /// had while it was registered neither opens the panel nor moves the
    /// idle clock, and neither runs Auto-Type. The other shortcut keeps the
    /// loop running meanwhile, and once both are on again, each press does
    /// its work.
    #[gpui::test]
    fn a_switched_off_shortcut_does_nothing_with_its_old_id(cx: &mut TestAppContext) {
        use crate::app::services::activity;
        use crate::ui::windows::panel;
        use std::time::SystemTime;

        let _app = panel::tests::open_app(cx, &[panel::tests::entry("Zq panel fixture")]);
        RUNS.with(|runs| runs.borrow_mut().clear());
        let shell = cx
            .update(|cx| crate::app::with_shared_shell(cx, |_, cx| cx.entity()))
            .expect("the main window's shell");
        let switch = |cx: &mut TestAppContext, quick_access: bool, auto_type: bool| {
            shell.update(cx, |shell, cx| {
                change_in_memory(cx, |settings| {
                    settings.quick_access_hotkey_enabled = quick_access;
                    settings.auto_type_enabled = auto_type;
                });
                shell.sync_auto_type_listener(cx);
            });
        };
        let press = |cx: &mut TestAppContext, id: u32| {
            fake::send(pressed(id));
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
        };
        switch(cx, true, true);
        let registered = cx.update(|cx| hotkeys::registered(cx));
        let quick_access = registered.quick_access.expect("quick access registered");
        let auto_type = registered.auto_type.expect("Auto-Type registered");
        let ten_minutes = Duration::from_secs(600);

        switch(cx, false, true);
        assert_eq!(cx.update(|cx| hotkeys::registered(cx)).quick_access, None);
        activity::reset(SystemTime::now() - ten_minutes);
        press(cx, quick_access);
        assert!(
            !cx.update(|cx| panel::is_open(cx)),
            "the switched-off shortcut opened the panel"
        );
        assert!(
            activity::idle_for(SystemTime::now()) >= ten_minutes,
            "the switched-off shortcut counted as activity"
        );

        switch(cx, true, false);
        assert_eq!(cx.update(|cx| hotkeys::registered(cx)).auto_type, None);
        press(cx, auto_type);
        assert!(runs().is_empty(), "the switched-off shortcut ran Auto-Type");

        switch(cx, true, true);
        press(cx, auto_type);
        assert_eq!(runs().len(), 1, "Auto-Type on again, a press runs it");
        press(cx, quick_access);
        assert!(cx.update(|cx| panel::is_open(cx)), "quick access on again");
    }

    /// The quick access panel takes the keyboard while the app behind it
    /// stays in front. Auto-Type reads that app, so a run would find its
    /// entry and type the user name and the password into the panel's
    /// search field. While the panel is open the shortcut runs nothing; once
    /// it is closed, a press runs Auto-Type as before.
    #[gpui::test]
    fn the_auto_type_hotkey_types_nothing_while_the_panel_is_open(cx: &mut TestAppContext) {
        use crate::ui::windows::panel;

        // No address and no window pattern: no app in front matches it.
        let app = panel::tests::open_app(cx, &[panel::tests::entry("Zq panel fixture")]);
        RUNS.with(|runs| runs.borrow_mut().clear());
        let shell = cx
            .update(|cx| crate::app::with_shared_shell(cx, |_, cx| cx.entity()))
            .expect("the main window's shell");
        let main_window = shell.read_with(cx, |shell, _| shell.window_handle);
        shell.update(cx, |shell, cx| {
            change_in_memory(cx, |settings| {
                settings.quick_access_hotkey_enabled = true;
                settings.auto_type_enabled = true;
            });
            shell.sync_auto_type_listener(cx);
        });
        let auto_type = cx
            .update(|cx| hotkeys::registered(cx))
            .auto_type
            .expect("Auto-Type registered");
        let press = |cx: &mut TestAppContext| {
            fake::send(pressed(auto_type));
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
        };

        let panel_window = app.open_panel(cx);
        panel_window
            .update(cx, |_, window, _| window.activate_window())
            .expect("the panel");
        cx.run_until_parked();
        assert!(cx.update(|cx| panel::is_open(cx)));
        press(cx);
        assert!(
            runs().is_empty(),
            "Auto-Type ran while the panel had the keyboard"
        );
        assert!(cx.update(|cx| panel::is_open(cx)), "the panel stays open");

        cx.update(panel::close);
        cx.run_until_parked();
        press(cx);
        assert_eq!(
            runs(),
            vec![main_window],
            "with the panel closed, a press runs Auto-Type in the main window"
        );
    }

    /// Shift-Command-T types after a countdown. When quick access opens
    /// meanwhile, the run stops: the countdown ends without typing, and the
    /// main window says why. A run that reaches the main window while the
    /// panel is open, as the Auto-Type shortcut's would if its loop let it
    /// through, types nothing either and says so.
    #[gpui::test]
    fn the_countdown_types_nothing_when_the_panel_opened_meanwhile(cx: &mut TestAppContext) {
        use crate::ui::windows::panel;

        let app = panel::tests::open_app(cx, &[panel::tests::entry("Zq panel fixture")]);
        RUNS.with(|runs| runs.borrow_mut().clear());
        HELD_BACK.with(|held| held.set(0));
        let shell = cx
            .update(|cx| crate::app::with_shared_shell(cx, |_, cx| cx.entity()))
            .expect("the main window's shell");
        let main_window = shell.read_with(cx, |shell, _| shell.window_handle);
        let notices = |cx: &mut TestAppContext| {
            main_window
                .update(cx, |_, window, cx| window.notifications(cx).len())
                .expect("the main window")
        };
        let before = notices(cx);

        // The countdown for an entry the vault does not hold: a run that
        // went on anyway would find nothing to type.
        shell.update(cx, |shell, cx| {
            shell.auto_type_after_countdown("not-in-the-vault".to_string(), cx);
        });
        // On a Mac the panel is key by then; one that is not closes itself.
        app.open_panel(cx)
            .update(cx, |_, window, _| window.activate_window())
            .expect("the panel");
        cx.run_until_parked();
        cx.executor()
            .advance_clock(Duration::from_secs(AUTO_TYPE_COUNTDOWN_SECS));
        cx.run_until_parked();
        assert_eq!(runs(), vec![main_window], "the countdown did not end");
        assert_eq!(held_back(), 1, "the countdown went on into the panel");
        assert_eq!(notices(cx), before + 1, "the main window does not say why");
        assert!(cx.update(|cx| panel::is_open(cx)));

        cx.update(|cx| AppShell::dispatch_global_auto_type(shell.clone(), cx));
        cx.run_until_parked();
        assert_eq!(runs().len(), 2);
        assert_eq!(held_back(), 2, "a run went on while the panel was open");
        assert_eq!(notices(cx), before + 2);
    }

    /// Opening quick access stops an Auto-Type run that is still typing,
    /// before the panel takes the keyboard. The run holds the token it
    /// started with, as `autotype::execute` does: a key already on its way
    /// out reaches the app it was meant for before the panel opens, and no
    /// key goes out after that. A run that starts later is not stopped.
    #[gpui::test]
    fn opening_the_panel_cancels_a_running_auto_type(cx: &mut TestAppContext) {
        use crate::ui::windows::panel;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, mpsc};

        let app = panel::tests::open_app(cx, &[panel::tests::entry("Zq panel fixture")]);
        let run = app
            .state
            .read_with(cx, |state, _| state.auto_type_cancellation());
        // The typer sends every character inside the token's dispatch gate.
        let (inside, entered) = mpsc::channel();
        let sent = Arc::new(AtomicBool::new(false));
        let typer = {
            let (run, sent) = (run.clone(), sent.clone());
            std::thread::spawn(move || {
                run.dispatch_if_active(|| {
                    inside.send(()).expect("the test waits");
                    std::thread::sleep(Duration::from_millis(50));
                    sent.store(true, Ordering::SeqCst);
                })
            })
        };
        entered.recv().expect("a key on its way out");
        app.open_panel(cx);
        assert!(
            sent.load(Ordering::SeqCst),
            "the panel took the keyboard while a key was still going out"
        );
        assert!(run.is_cancelled(), "the run goes on typing into the panel");
        assert_eq!(
            run.dispatch_if_active(|| ()),
            None,
            "a key went out after the panel opened"
        );
        assert_eq!(typer.join().expect("the typer"), Some(()));
        let later = app
            .state
            .read_with(cx, |state, _| state.auto_type_cancellation());
        assert!(
            !later.is_cancelled(),
            "a run that starts later is stopped too"
        );
    }

    fn in_front(app_name: &str, window_title: &str) -> autotype::ForegroundInfo {
        autotype::ForegroundInfo {
            pid: 42,
            app_name: app_name.into(),
            window_title: window_title.into(),
            browser: app_name == "Safari",
        }
    }

    #[test]
    fn no_match_names_the_window_title_it_saw() {
        let message = no_match_message(&in_front("TextEdit", "ferrispass-autotype.txt"), false);
        assert!(message.contains("\"ferrispass-autotype.txt\" in TextEdit"));
        assert!(message.contains("add an Auto-Type window association"));
    }

    #[test]
    fn no_match_without_a_title_does_not_advise_an_association() {
        let message = no_match_message(&in_front("Citrix Viewer", ""), false);
        assert!(message.contains("Citrix Viewer"));
        assert!(!message.contains("association"));
        assert!(message.contains("⌘⇧T"));
    }

    #[test]
    fn in_a_browser_the_message_says_what_to_do_instead() {
        let message = no_match_message(&in_front("Safari", "Sign in to GitHub"), false);
        assert!(message.contains("\"Sign in to GitHub\" in Safari"));
        assert!(message.contains("Check the address"));
        assert!(message.contains("⌘⇧T"));
        // Nothing to add, and no association that was passed over.
        assert!(!message.contains("association"));
    }

    #[test]
    fn an_association_that_was_held_back_is_named_as_the_reason() {
        let message = no_match_message(&in_front("Safari", "Sign in to GitHub"), true);
        assert!(message.starts_with(
            "A window association matches \"Sign in to GitHub\" in Safari, but is not used there."
        ));
        assert!(message.contains("a page chooses its own title"));
        assert!(message.contains("⌘⇧T"));
    }

    #[test]
    fn several_matches_ask_for_a_choice_and_not_for_an_association() {
        let message = several_matches_message(&in_front("TextEdit", "GitHub login"));
        assert!(message.starts_with("More than one entry matches \"GitHub login\" in TextEdit."));
        assert!(message.contains("⌘⇧T"));
        assert!(!message.contains("association"));
    }

    #[test]
    fn no_match_keeps_a_long_title_to_one_short_line() {
        let title = format!("Save\n\u{0} as {}", "ä".repeat(500));
        let message = no_match_message(&in_front("TextEdit", &title), false);
        assert!(message.contains("\"Save as ä"));
        assert!(!message.contains('\n') && !message.contains('\u{0}'));
        assert!(message.contains("…\""));
        assert!(!message.contains(&"ä".repeat(AUTO_TYPE_TITLE_CHARS)));
    }
}
