//! The Auto-Type actions and the typing run behind them.

use std::sync::{Arc, Weak};

use super::*;
use crate::app::services::system_state;
use crate::ui::shown::line;
use crate::ui::vm::hud::{Said, Why};
use crate::ui::windows::hud;
use crate::{tp, tr};

/// The longest window title a notification shows.
const AUTO_TYPE_TITLE_CHARS: usize = 80;

/// One run is typing for as long as this is alive. It goes with the task that
/// types, however that ends, so it can never stay behind and stop the next one.
#[derive(Default)]
struct TypesNow(Weak<()>);

impl gpui::Global for TypesNow {}

fn is_typing(cx: &gpui::App) -> bool {
    cx.try_global::<TypesNow>()
        .is_some_and(|now| now.0.strong_count() > 0)
}

impl AppShell {
    /// Global-hotkey route. Reads the window in front, finds the one entry
    /// that matches it (`autotype::matcher`), and types the configured
    /// sequence into it. When it types nothing, it says why: without a word
    /// the shortcut would look broken.
    pub(super) fn on_action_perform_auto_type(
        &mut self,
        _: &PerformAutoType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cancellation = self.state.read(cx).auto_type_cancellation();
        self.perform_auto_type(None, cancellation, window, cx);
    }

    /// Every press of ⌘⇧T comes here first, also one that a dialog, the lock
    /// screen or the entry on the screen turns away. It ends the countdown
    /// from before: an entry somebody picked earlier is not typed after they
    /// were told why nothing is. While a run types, it does nothing.
    pub(super) fn before_auto_type_for_selected(
        &mut self,
        _: &PerformAutoTypeForSelected,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if is_typing(cx) {
            cx.stop_propagation();
        } else {
            hud::close(cx);
            // Without an entry only a countdown gave this a meaning.
            cx.notify();
        }
    }

    /// In-app ⌘⇧T route: types the *currently-selected* entry after a
    /// short countdown. The countdown is what lets the user press the
    /// shortcut from inside FerrisPass and still aim the keystrokes
    /// at a different window - the global hotkey is the better
    /// ergonomic, but this is the discoverable in-app entry point.
    pub(super) fn on_action_perform_auto_type_for_selected(
        &mut self,
        _: &PerformAutoTypeForSelected,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The view lets the command go on only with an entry in it.
        let Some(entry_id) = self.main_view.read(cx).entry_to_type() else {
            return;
        };
        // With nothing to type somebody would wait for a countdown in vain,
        // so the window says at once why. Which window it would go to shows
        // only when it is time to type.
        let order = self.settings(cx).auto_type_sequence.clone();
        let stands_in_the_way = match self.state.read(cx).vault_status() {
            crate::app::VaultStatus::Open { document, .. } => {
                autotype::stands_in_the_way(&entry_id, &document.snapshot_rc(), &order)
            }
            _ => Some(autotype::Outcome::VaultLocked),
        };
        if let Some(outcome) = stands_in_the_way {
            let no_window_yet = autotype::ForegroundInfo::default();
            if let Some(words) = what_became_of(&outcome, &no_window_yet) {
                self.tell(words, cx);
            }
            return;
        }
        // The permission comes last, since macOS is asked for it when it is
        // missing, and nobody should answer that for an entry with nothing to
        // type. macOS may show its dialog only once, so the window says it as
        // well.
        if !system_state::may_type_or_asks(cx) {
            self.tell(tr!("typing.needs_permission"), cx);
            return;
        }
        self.tell(starts_in(), cx);
        self.auto_type_after_countdown(entry_id, cx);
    }

    /// Types `entry_id` once the countdown has run out. A lock or another
    /// vault on the way ends the run silently, and so does the quick access
    /// panel opening meanwhile, unless it is still open when the countdown
    /// ends: then `perform_auto_type` says why nothing was typed. What the
    /// window said about the countdown goes with it.
    fn auto_type_after_countdown(&mut self, entry_id: String, cx: &mut Context<Self>) {
        let cancellation = self.state.read(cx).auto_type_cancellation();
        let lasts = Duration::from_secs(AUTO_TYPE_COUNTDOWN_SECS);
        let run = hud::count_down(lasts, cancellation.clone(), cx);
        let words = starts_in();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(lasts).await;
            let _ = this.update_in(cx, |shell, window, cx| {
                cx.notify();
                if hud::is_the_last_countdown(run, cx) {
                    (shell.main_view).update(cx, |view, cx| view.says_no_longer(&words, cx));
                }
                // Somebody may have called it off, or typed something else.
                if hud::is_newest(run, cx) {
                    let entry_id = Some(entry_id.clone());
                    shell.perform_auto_type(entry_id, cancellation.clone(), window, cx);
                }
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
                self.say_the_panel_is_open(window, cx);
            }
            return;
        }
        if panel_open {
            self.say_the_panel_is_open(window, cx);
            return;
        }
        // Two at once would type into each other: a password into the field for
        // the user name, and a Return behind it. Nothing is said here, because
        // what became of the first one is said at its end.
        if is_typing(cx) {
            return;
        }
        let run = hud::begin(cx);
        let Some(foreground) = autotype::window::foreground() else {
            let said = Said::Not(Why::NoWindow);
            self.tell_in_front(run, tr!("typing.no_window"), said, window, cx);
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
                self.notify_auto_type_outcome(run, outcome, &foreground, window, cx);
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
        let types = Arc::new(());
        cx.set_global(TypesNow(Arc::downgrade(&types)));
        let task = cx.background_spawn(async move { (autotype::execute(plan), types) });
        let foreground_for_callback = foreground;
        cx.spawn_in(window, async move |this, cx| {
            let (outcome, _types) = task.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                if completion_cancellation.is_cancelled() {
                    return;
                }
                let foreground = &foreground_for_callback;
                shell.notify_auto_type_outcome(run, outcome, foreground, window, cx);
            });
        })
        .detach();
    }

    /// Says what became of a run. Every end goes through here and has its
    /// words in one place, so none can claim a success that was none.
    pub(super) fn notify_auto_type_outcome(
        &mut self,
        run: hud::Run,
        outcome: autotype::Outcome,
        foreground: &autotype::ForegroundInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Whoever watched it type in front of this window needs no word that it
        // did.
        let is_seen =
            window.is_window_active() && matches!(outcome, autotype::Outcome::Typed { .. });
        let words = what_became_of(&outcome, foreground).filter(|_| !is_seen);
        if let Some((words, said)) = words.zip(Said::of(&outcome, foreground)) {
            self.tell_in_front(run, words, said, window, cx);
        }
    }

    /// Says what became of a run where somebody looks: in the main window if
    /// that is in front, and otherwise in the small display over the app that
    /// is. That one has words of its own, without the name of an entry or a
    /// window.
    fn tell_in_front(
        &mut self,
        run: hud::Run,
        words: SharedString,
        said: Said,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.is_window_active() {
            self.tell(words, cx);
        } else {
            hud::say(run, said, cx);
        }
    }

    /// Says that Auto-Type typed nothing because the quick access panel is
    /// open.
    fn say_the_panel_is_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(test)]
        tests::note_held_back();
        let (run, said) = (hud::begin(cx), Said::Not(Why::QuickAccessIsOpen));
        self.tell_in_front(run, tr!("typing.quick_access_is_open"), said, window, cx);
    }
}

/// What the main window says about the end of a run. A run that was called
/// off, as by a lock, ends without a word.
fn what_became_of(
    outcome: &autotype::Outcome,
    foreground: &autotype::ForegroundInfo,
) -> Option<SharedString> {
    use autotype::Outcome;
    Some(match outcome {
        Outcome::Cancelled => return None,
        Outcome::Typed { entry_title } => tr!("typing.done", entry = line(entry_title)),
        Outcome::NotTrusted => tr!("typing.needs_permission"),
        Outcome::NoForeground => tr!("typing.no_window"),
        Outcome::SelfForeground => tr!("typing.own_window"),
        Outcome::VaultLocked => tr!("typing.unlock_first"),
        Outcome::NoMatch => no_match_message(foreground, false),
        Outcome::HeldBackInBrowser => no_match_message(foreground, true),
        Outcome::SeveralMatches => several_matches_message(foreground),
        Outcome::EntryGone => tr!("typing.entry_gone"),
        Outcome::NoPassword => tr!("typing.no_password"),
        Outcome::AutoTypeDisabled { entry_title } => {
            tr!("typing.turned_off", entry = line(entry_title))
        }
        Outcome::BadSequence(_) => tr!("typing.order_not_understood"),
        Outcome::TypingFailed(_) => tr!("typing.failed"),
        Outcome::FocusChanged { app_name } if app_name.is_empty() => tr!("typing.stopped"),
        Outcome::FocusChanged { app_name } => tr!("typing.stopped_by", app = line(app_name)),
    })
}

/// What the main window says as a countdown begins.
fn starts_in() -> SharedString {
    tp!("typing.starts", AUTO_TYPE_COUNTDOWN_SECS as usize)
}

/// The window in front as the sentences name it, and whether it has a title.
fn in_words(foreground: &autotype::ForegroundInfo) -> (SharedString, bool) {
    let app = match foreground.app_name.trim() {
        "" => tr!("typing.window.unnamed"),
        name => line(name).into(),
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
        (app, false)
    } else {
        (tr!("typing.window.titled", title = title, app = app), true)
    }
}

fn several_matches_message(foreground: &autotype::ForegroundInfo) -> SharedString {
    tr!("typing.several_fit", window = in_words(foreground).0)
}

/// Says what the hotkey saw and what to do about it.
///
/// Matching is strict on purpose, and the KeePass way to widen it is a window
/// association. FerrisPass has no editor for those, so the text names the app
/// that does. In a browser no association is used; `held_back` says that one
/// would have matched, and then the text gives that as the reason. Without a
/// title none can match, and the text does not send anyone to add one.
fn no_match_message(foreground: &autotype::ForegroundInfo, held_back: bool) -> SharedString {
    let (window, has_title) = in_words(foreground);
    match (foreground.browser, held_back, has_title) {
        (true, true, _) => tr!("typing.not_used_in_a_browser", window = window),
        (true, false, _) => tr!("typing.in_a_browser", window = window),
        (false, _, true) => tr!("typing.none_fits", window = window),
        (false, _, false) => tr!("typing.no_title", window = window),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
    use gpui::TestAppContext;

    use super::*;
    use crate::app::services::clipboard::ClipboardService;
    use crate::app::services::hotkeys;
    use crate::app::services::settings::change_in_memory;
    use crate::autotype::hotkey::fake;
    use crate::clipboard::{AccessBehavior, fake::FakePasteboard};
    use crate::i18n::{Language, shown_in};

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
    /// display says why, because the main window is not in front. A run that
    /// reaches the main window while the panel is open, as the Auto-Type
    /// shortcut's would if its loop let it through, types nothing either and
    /// says so.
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
        let why = Some(Said::Not(Why::QuickAccessIsOpen));
        assert_eq!(cx.update(|cx| hud::said_for_test(cx)), why);
        assert!(cx.update(|cx| panel::is_open(cx)));

        cx.update(hud::close);
        cx.update(|cx| AppShell::dispatch_global_auto_type(shell.clone(), cx));
        cx.run_until_parked();
        assert_eq!(runs().len(), 2);
        assert_eq!(held_back(), 2, "a run went on while the panel was open");
        assert_eq!(cx.update(|cx| hud::said_for_test(cx)), why);
        let says = crate::ui::windows::main::tests::window_says(cx);
        assert_eq!(says, [None, None], "it is said once");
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

    /// Without the permission a press of ⇧⌘T asks macOS for it, once however
    /// long the key is held, and the window says it as well. Nothing else
    /// asks: not the start, not an entry that is shown, and not a press that
    /// types.
    #[gpui::test]
    fn typing_without_the_permission_asks_macos_for_it(cx: &mut TestAppContext) {
        use crate::app::services::system_state::fake as accessibility;
        use crate::ui::windows::main::tests::{consultant, open, window_says};

        accessibility::reset();
        let app = open(cx, consultant());
        let says = |cx: &mut TestAppContext| {
            let [answer, _] = window_says(cx);
            answer.is_some_and(|answer| answer == tr!("typing.needs_permission"))
        };
        app.pick(cx, "NHQ 100");
        app.wait(cx, Duration::from_secs(1));
        assert_eq!(accessibility::asked(), 0, "nobody pressed anything");
        for presses in 1..=2 {
            app.keys(cx, "cmd-shift-t");
            assert_eq!(accessibility::asked(), presses);
            assert!(says(cx), "press {presses}");
        }
        app.hold(cx, "cmd-shift-t", 5);
        assert_eq!(accessibility::asked(), 3, "a key that is held asked again");
        app.dispatch(cx, &PerformAutoTypeForSelected);
        assert_eq!(accessibility::asked(), 4, "the menu bar");
        assert_eq!(cx.update(|cx| hud::said_for_test(cx)), None);

        accessibility::trust(true);
        app.keys(cx, "cmd-shift-t");
        assert_eq!(accessibility::asked(), 4, "macOS had said yes");
        assert!(!says(cx));
        let [answer, _] = window_says(cx);
        assert_eq!(answer, Some(starts_in()));
    }

    /// macOS is asked only when there is something to type. What stands in the
    /// way of that is said at once and not after a countdown, with the
    /// permission and without it.
    #[gpui::test]
    fn macos_is_asked_only_with_something_to_type(cx: &mut TestAppContext) {
        use crate::app::services::system_state::fake as accessibility;
        use crate::ui::windows::main::tests::{open, some_cannot_be_typed, window_says};

        accessibility::reset();
        let app = open(cx, some_cannot_be_typed());
        let says = |cx: &mut TestAppContext| window_says(cx)[0].clone();
        let order = |cx: &mut TestAppContext, order: &str| {
            cx.update(|cx| {
                change_in_memory(cx, |settings| settings.auto_type_sequence = order.into());
            });
        };
        let usual = autotype::sequence::DEFAULT_SEQUENCE;
        for trusted in [false, true] {
            accessibility::trust(trusted);
            for (entry, typed, why) in [
                ("Door", usual, tr!("typing.no_password")),
                ("Router", usual, tr!("typing.turned_off", entry = "Router")),
                ("Mailbox", "{NOPE}", tr!("typing.order_not_understood")),
            ] {
                order(cx, typed);
                app.pick(cx, entry);
                app.wait(cx, Duration::from_secs(1));
                app.keys(cx, "cmd-shift-t");
                assert_eq!(says(cx), Some(why), "{entry}, trusted: {trusted}");
                assert_eq!(accessibility::asked(), 0, "{entry}");
            }
        }
        accessibility::trust(false);
        order(cx, usual);
        app.keys(cx, "cmd-shift-t");
        assert_eq!(accessibility::asked(), 1, "the mailbox has a password");
        app.lock(cx);
        app.keys(cx, "cmd-shift-t");
        assert_eq!(accessibility::asked(), 1, "behind the lock");
    }

    /// What became of typing is said where somebody looks: in the main
    /// window while that is in front, and in the display otherwise.
    #[gpui::test]
    fn it_is_said_in_the_window_that_is_in_front(cx: &mut TestAppContext) {
        use crate::ui::windows::panel;

        let app = panel::tests::open_app(cx, &[panel::tests::entry("Zq panel fixture")]);
        let shell = cx
            .update(|cx| crate::app::with_shared_shell(cx, |_, cx| cx.entity()))
            .expect("the main window's shell");
        let type_now = |cx: &mut TestAppContext| {
            cx.update(|cx| AppShell::dispatch_global_auto_type(shell.clone(), cx));
            cx.run_until_parked();
            let [answer, _] = crate::ui::windows::main::tests::window_says(cx);
            let said = cx.update(|cx| hud::said_for_test(cx));
            (answer.is_some(), said.is_some())
        };
        let to_the_front = |cx: &mut TestAppContext| {
            let front = app.main.update(cx, |_, window, _| window.activate_window());
            front.expect("the main window");
            cx.run_until_parked();
        };
        gpui::VisualTestContext::from_window(app.main, cx).deactivate_window();
        assert_eq!(
            type_now(cx),
            (false, true),
            "the main window says it as well"
        );
        to_the_front(cx);
        assert_eq!(type_now(cx), (true, false), "the display is still there");
    }

    /// The button "Cancel" ends a countdown without a word, whatever is open
    /// by its end. The next countdown takes its place, and so does the
    /// shortcut: a second password would go into the same window.
    #[gpui::test]
    fn a_countdown_can_be_called_off(cx: &mut TestAppContext) {
        use crate::ui::windows::hud::Press;
        use crate::ui::windows::panel;

        let app = panel::tests::open_app(cx, &[panel::tests::entry("Zq panel fixture")]);
        gpui::VisualTestContext::from_window(app.main, cx).deactivate_window();
        RUNS.with(|runs| runs.borrow_mut().clear());
        let shell = cx
            .update(|cx| crate::app::with_shared_shell(cx, |_, cx| cx.entity()))
            .expect("the main window's shell");
        let count = |cx: &mut TestAppContext| {
            shell.update(cx, |shell, cx| {
                shell.auto_type_after_countdown("not-in-the-vault".to_string(), cx);
            });
        };
        let wait = |cx: &mut TestAppContext, seconds: u64| {
            for _ in 0..seconds * 10 {
                cx.executor().advance_clock(Duration::from_millis(100));
                cx.run_until_parked();
            }
        };
        let said = |cx: &mut TestAppContext| cx.update(|cx| hud::said_for_test(cx));
        count(cx);
        wait(cx, 1);
        assert_eq!(said(cx), Some(Said::Starts(2)));
        cx.update(|cx| hud::press_for_test(Press::Cancel, cx));
        app.open_panel(cx)
            .update(cx, |_, window, _| window.activate_window())
            .expect("the panel");
        wait(cx, 3);
        assert_eq!((said(cx), runs()), (None, Vec::new()));
        cx.update(panel::close);

        count(cx);
        wait(cx, 1);
        count(cx);
        wait(cx, 2);
        assert_eq!(said(cx), Some(Said::Starts(1)), "the first one ended it");
        wait(cx, 1);
        assert!(matches!(said(cx), Some(Said::Not(_))), "the second one ran");
        assert_eq!(runs().len(), 1);

        count(cx);
        wait(cx, 1);
        cx.update(|cx| AppShell::dispatch_global_auto_type(shell.clone(), cx));
        wait(cx, 3);
        assert_eq!(runs().len(), 2, "the countdown went on behind the shortcut");
    }

    /// Somebody who presses the shortcut twice wants one login typed. Two runs
    /// at once would type into each other, and the password could stand in the
    /// field for the user name, for everybody to read. Any other press while a
    /// run types does nothing, and what became of that run is still said. The
    /// next one after it types, whatever ended the one before.
    #[gpui::test]
    fn nothing_else_is_typed_while_a_run_types(cx: &mut TestAppContext) {
        use crate::autotype::typer::fake::take_typed;
        use crate::ui::windows::main::tests::{consultant, open};

        const LOGIN: &str = "NWEISS_TEST\tpw-nhq\n";
        let app = open(cx, consultant());
        app.pick(cx, "Mailbox");
        gpui::VisualTestContext::from_window(app.window, cx).deactivate_window();
        let shell = cx
            .update(|cx| crate::app::with_shared_shell(cx, |_, cx| cx.entity()))
            .expect("the main window's shell");
        let id = app.id(cx, "NHQ 100").as_str().to_string();
        let type_it = |cx: &mut gpui::App| {
            let typing = app.window.update(cx, |_, window, cx| {
                shell.update(cx, |shell, cx| {
                    let cancellation = shell.state.read(cx).auto_type_cancellation();
                    shell.perform_auto_type(Some(id.clone()), cancellation, window, cx);
                });
            });
            typing.expect("the main window");
        };
        let selected = |cx: &mut gpui::App| {
            let pressed = app.window.update(cx, |_, window, cx| {
                window.dispatch_action(Box::new(PerformAutoTypeForSelected), cx);
            });
            pressed.expect("the main window");
        };
        let said = |cx: &mut TestAppContext| cx.update(|cx| hud::said_for_test(cx));
        take_typed();
        // The first one types only after all of this: a task of the test's
        // executor runs once the app is done.
        cx.update(|cx| {
            type_it(cx);
            type_it(cx);
            AppShell::dispatch_global_auto_type(shell.clone(), cx);
            selected(cx);
        });
        cx.run_until_parked();
        assert_eq!(take_typed(), LOGIN);
        assert_eq!(said(cx), Some(Said::Typed), "the end of the first one");
        app.wait(cx, Duration::from_secs(4));
        assert_eq!(take_typed(), "", "no countdown began");

        cx.update(type_it);
        cx.run_until_parked();
        assert_eq!(take_typed(), LOGIN);
        // What a lock does to a run.
        cx.update(|cx| {
            type_it(cx);
            app.state
                .update(cx, |state, _| state.rotate_auto_type_context());
        });
        cx.run_until_parked();
        assert_eq!(take_typed(), "");
        cx.update(type_it);
        cx.run_until_parked();
        assert_eq!(take_typed(), LOGIN);
        // One that finds nothing to type.
        cx.update(|cx| {
            AppShell::dispatch_global_auto_type(shell.clone(), cx);
            type_it(cx);
        });
        cx.run_until_parked();
        assert_eq!(take_typed(), LOGIN);
    }

    /// The shortcut is heard as well where there is no main window yet, and
    /// while the panel is open.
    #[gpui::test]
    fn the_shortcut_never_ends_without_a_word(cx: &mut TestAppContext) {
        use crate::ui::windows::panel;

        let _state = panel::tests::open_app_without_a_window(cx, &[]);
        cx.update(|cx| {
            change_in_memory(cx, |settings| settings.auto_type_enabled = true);
            let settings = crate::app::services::settings::SettingsStore::handle(cx);
            let settings = settings.read(cx).get().clone();
            hotkeys::reconcile(&settings, cx);
        });
        let auto_type = cx.update(|cx| hotkeys::registered(cx)).auto_type;
        let press = |cx: &mut TestAppContext| {
            fake::send(pressed(auto_type.expect("Auto-Type registered")));
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
            cx.update(|cx| hud::said_for_test(cx))
        };
        assert_eq!(press(cx), Some(Said::Not(Why::NotSetUp)));
        cx.update(panel::open);
        cx.run_until_parked();
        assert_eq!(press(cx), Some(Said::Not(Why::QuickAccessIsOpen)));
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
        assert!(message.contains("“ferrispass-autotype.txt” in TextEdit"));
        assert!(message.contains("⇧⌘T") && message.contains("KeePassXC"));
        let message = shown_in::with(Language::German, || {
            no_match_message(&in_front("TextEdit", "ferrispass-autotype.txt"), false)
        });
        assert!(
            message.starts_with("Zu „ferrispass-autotype.txt“ in TextEdit passt kein Eintrag.")
        );
    }

    #[test]
    fn no_match_without_a_title_does_not_advise_to_set_one_up() {
        for held_back in [false, true] {
            let message = no_match_message(&in_front("Citrix Viewer", ""), held_back);
            assert!(message.contains("Citrix Viewer"));
            assert!(!message.contains("KeePassXC"));
            assert!(message.contains("⇧⌘T"));
        }
    }

    #[test]
    fn in_a_browser_the_message_says_what_to_do_instead() {
        let safari = in_front("Safari", "Sign in to GitHub");
        let plain = no_match_message(&safari, false);
        let held_back = no_match_message(&safari, true);
        for message in [&plain, &held_back] {
            assert!(message.contains("“Sign in to GitHub” in Safari"));
            assert!(message.contains("Check the address"));
            assert!(message.contains("⇧⌘T"));
            assert!(message.contains("any title"));
        }
        // An entry that was set up for this title and was passed over is
        // named, and one that is not there is not.
        assert!(held_back.starts_with("An entry is set up for"));
        assert!(!plain.contains("set up"));
    }

    #[test]
    fn several_matches_ask_for_a_choice_and_not_to_set_one_up() {
        let message = several_matches_message(&in_front("TextEdit", "GitHub login"));
        assert!(message.starts_with("More than one entry fits “GitHub login” in TextEdit."));
        assert!(message.contains("⇧⌘T"));
        assert!(!message.contains("KeePassXC"));
    }

    #[test]
    fn no_match_keeps_a_long_title_to_one_short_line() {
        let title = format!("Save\n\u{0} as {}", "ä".repeat(500));
        let message = no_match_message(&in_front("TextEdit", &title), false);
        assert!(message.contains("“Save as ä"));
        assert!(!message.contains('\n') && !message.contains('\u{0}'));
        assert!(message.contains("…”"));
        assert!(!message.contains(&"ä".repeat(AUTO_TYPE_TITLE_CHARS)));
    }

    /// Every end of a run is said in the language of the app, and none with
    /// words that only a program understands.
    #[test]
    fn every_end_of_a_run_is_said_in_words() {
        use autotype::Outcome;
        let ends = [
            Outcome::Typed {
                entry_title: "Zq".into(),
            },
            Outcome::NotTrusted,
            Outcome::NoForeground,
            Outcome::SelfForeground,
            Outcome::VaultLocked,
            Outcome::NoMatch,
            Outcome::HeldBackInBrowser,
            Outcome::SeveralMatches,
            Outcome::EntryGone,
            Outcome::NoPassword,
            Outcome::AutoTypeDisabled {
                entry_title: "Zq".into(),
            },
            Outcome::BadSequence(autotype::ParseError::UnbalancedBrace),
            Outcome::TypingFailed("failed to dispatch keystroke".into()),
            Outcome::FocusChanged {
                app_name: String::new(),
            },
            Outcome::FocusChanged {
                app_name: "Zq".into(),
            },
        ];
        let number = ends.len();
        let mut said = Vec::new();
        for (at, end) in ends.iter().enumerate() {
            // An entry is held back in a browser only.
            let app = match end {
                Outcome::HeldBackInBrowser => "Safari",
                _ => "TextEdit",
            };
            let front = in_front(app, "Zq letter");
            let [en, de] = [Language::English, Language::German].map(|language| {
                shown_in::with(language, || what_became_of(end, &front)).expect("an end is said")
            });
            assert_ne!(en, de, "end {at}");
            for words in [&en, &de] {
                for never in ["Auto-Type", "keystroke", "unbalanced", "sequence", "\""] {
                    assert!(!words.contains(never), "end {at} says {never:?}");
                }
            }
            said.push(en);
        }
        said.sort();
        said.dedup();
        assert_eq!(said.len(), number, "each end has its own words");
        let front = in_front("TextEdit", "Zq letter");
        assert_eq!(what_became_of(&Outcome::Cancelled, &front), None);
    }
}
