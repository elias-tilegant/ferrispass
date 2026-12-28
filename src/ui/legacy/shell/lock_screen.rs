//! What the lock screen remembers while one vault is on it, and what it
//! leaves behind as the vault opens.
//!
//! The rules for what shows are in `ui::vm::lock`; this gathers the facts
//! for them and does what they ask of the window: the caret goes into the
//! password field when that is the way in, the field shakes once for a wrong
//! password, and Ferris wakes up over the vault that has taken the screen's
//! place.
//!
//! The focus never stays on something that has left the screen. Buttons and
//! fields come and go here with every step, and GPUI keeps the focus on an
//! element that is no longer drawn, where no key reaches the shell and its
//! shortcuts. [`AppShell::follow_focus`] moves it on.

use std::time::SystemTime;

use gpui::{App, ScrollHandle};

use super::*;
use crate::app::unlock::failure::UnlockFailure;
use crate::app::{BiometricAttempt, VaultStatus};
use crate::tr;
use crate::ui::ds::components::main_window::gone_above;
use crate::ui::ds::components::{BreathPhase, No, Ride, WakeUp};
use crate::ui::ds::motion::{self, Input, Shake};
use crate::ui::vm::lock::{
    Ask, CostOnScreen, Facts, Figure, KeyFile, Progress, Sensor, Stage, shown_name, title,
};
use crate::ui::vm::panel::vault_name;
use crate::ui::widgets::key_file::KeyFileOnItsWay;
use crate::ui::windows::start;

/// What the lock screen keeps for as long as the window lives.
pub(super) struct LockParts {
    /// The frame of the switch that stores the password for Touch ID.
    switch: FocusHandle,
    scroll: ScrollHandle,
    /// The breath as Ferris last showed it. He wakes up out of it.
    breath: BreathPhase,
    /// The ride on the lid after a click on a lock button.
    ride: Ride,
    /// How the lock button was pressed, until the lock is done and the ride
    /// can begin.
    lock_click: Option<Input>,
    /// The vault this window shows, open or locked. While everything is
    /// locked it is the one from before the lock.
    on_screen: Option<PathBuf>,
    /// The frame of the buttons for the key file.
    pub(super) key_file_ways: FocusHandle,
}

impl LockParts {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            switch: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            breath: BreathPhase::default(),
            ride: Ride::default(),
            lock_click: None,
            on_screen: None,
            key_file_ways: cx.focus_handle(),
        }
    }
}

/// What stands on the screen, as far as the focus is concerned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Shown {
    /// No vault waits to be unlocked.
    #[default]
    Nothing,
    /// A dialog of the app lies over the screen and has the focus.
    Covered,
    /// macOS asks.
    Dialog,
    Opening,
    Controls(Controls),
}

/// The controls that come and go while the screen waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Controls {
    /// The password field stands there, with this about the key file.
    field: Option<KeyFile>,
    /// The one button chooses another vault.
    unusable: bool,
    /// A quiet button for another way in.
    second: bool,
    /// The button that forgets Touch ID.
    forget: bool,
}

impl Shown {
    fn has_field(self) -> bool {
        matches!(self, Self::Controls(Controls { field: Some(_), .. }))
    }
}

/// The vault's file, as the last look at the disk found it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VaultFile {
    Missing,
    /// Its size and when it was last written, if the disk says.
    There(Option<(u64, SystemTime)>),
}

impl VaultFile {
    /// Only a clear "not there" is one: a folder that cannot be read says
    /// nothing about the file, and the unlock reports what is wrong with it.
    fn look(path: &std::path::Path) -> Self {
        if matches!(path.try_exists(), Ok(false)) {
            return Self::Missing;
        }
        Self::There(
            std::fs::metadata(path)
                .and_then(|file| Ok((file.len(), file.modified()?)))
                .ok(),
        )
    }
}

/// One stay of one vault on the lock screen. Another vault, a lock and an
/// unlock begin a new one, so nothing here outlives what it is about.
#[derive(Default)]
pub(super) struct LockVisit {
    vault: Option<PathBuf>,
    /// The person asked for the password field.
    password_wanted: bool,
    /// The key file that somebody chooses in the dialog of macOS or has just
    /// dropped. It is for this visit: it ends with it, and gets neither to another
    /// vault nor to this one once it was opened or locked again.
    key_file: Option<KeyFileOnItsWay>,
    pub(super) wrong_passwords: u32,
    pub(super) shake: Option<Shake>,
    /// What Ferris says to it, until somebody types again.
    no: Option<No>,
    /// The vault waits in memory with changes that are in no file.
    holds_changes: bool,
    /// `None` until someone has looked.
    file: Option<VaultFile>,
    /// What stood on the screen when the focus was last looked after.
    shown: Shown,
    /// The password field came up and waits for the caret, which goes only
    /// into the window in front.
    caret_due: bool,
    failure: Option<UnlockFailure>,
    /// Touch ID gave a password that no longer fits.
    saved_password_outdated: bool,
    /// What became of something other than a try to unlock.
    answer: Option<SharedString>,
    /// The prompt of macOS came by itself.
    pub(super) asked_by_itself: bool,
    /// macOS did not shield the password field when the caret came into it.
    pub(super) shield_refused: bool,
    /// The cost question, while it is on the screen.
    cost: Option<CostOnScreen>,
    /// What sent the attempt under way.
    sent_by: Option<Input>,
    look: Option<Task<()>>,
    /// Somebody has asked for that look, and hears if it changed nothing.
    looks_again: bool,
}

/// The lock screen on its way out.
pub(super) struct Leaving {
    pub(super) wake_up: WakeUp,
    pub(super) title: SharedString,
    pub(super) vault: SharedString,
    /// How far somebody had scrolled down before.
    pub(super) gone: gpui::Pixels,
    _end: Task<()>,
}

/// What the lock screen draws.
pub struct LockScreen {
    pub title: SharedString,
    pub vault: SharedString,
    pub path: SharedString,
    pub stage: Stage,
    /// Whether to offer another look for the vault's file.
    pub waits_for_the_file: bool,
    pub figure: Figure,
    pub shake: Option<Shake>,
    /// For [`Figure::SaysNo`]. None once somebody types again.
    pub no: Option<No>,
    /// The key file that goes with the password.
    pub key_file: Option<PathBuf>,
    pub password_focused: bool,
    pub enrolled: bool,
    pub enrolment_pending: bool,
    /// Whether nothing covers the screen, so that Ferris may breathe.
    pub uncovered: bool,
}

impl AppShell {
    /// The lock screen as it is right now, or `None` while no vault waits
    /// to be unlocked.
    pub fn lock_screen(&self, window: &Window, cx: &App) -> Option<LockScreen> {
        let state = self.state.read(cx);
        let path = locked_vault(state)?;
        let facts = self.lock_facts(window, cx);
        Some(LockScreen {
            title: self.title_over(path, cx),
            vault: self.shown_vault_name(path, cx),
            path: path.display().to_string().into(),
            stage: facts.stage(),
            waits_for_the_file: facts.waits_for_the_file(),
            figure: facts.figure(),
            shake: self.visit.shake,
            no: self.visit.no.clone(),
            key_file: self.key_file(cx),
            password_focused: facts.password_focused,
            enrolled: facts.enrolled,
            enrolment_pending: state.pending_biometric_enrollment(),
            uncovered: !self.is_covered(cx),
        })
    }

    /// What the lock screen of the vault at `path` says over its name.
    fn title_over(&self, path: &std::path::Path, cx: &App) -> SharedString {
        let unlocked = self.state.read(cx).unlocked_paths();
        title(unlocked.iter().any(|other| other != path))
    }

    /// The name of the vault at `path`, told apart from the other vaults the
    /// app knows.
    pub(super) fn shown_vault_name(&self, path: &std::path::Path, cx: &App) -> SharedString {
        let state = self.state.read(cx);
        let unlocked = state.unlocked_paths();
        let recent = state.recents().iter().map(|recent| recent.path.as_path());
        shown_name(path, recent.chain(unlocked.iter().map(PathBuf::as_path)))
    }

    fn lock_facts(&self, window: &Window, cx: &App) -> Facts {
        let state = self.state.read(cx);
        let prompt = state.unlock_prompt();
        let store = state.biometric_store();
        let password_focused = self.password_has_caret(window, cx);
        let password_typed = !self.password_input.read(cx).value().is_empty();
        let enrolment = state.biometric_for_pending();
        Facts {
            progress: if matches!(state.vault_status(), VaultStatus::Opening { .. })
                || state.biometric_answer_is_in()
            {
                Progress::Opening
            } else if matches!(state.biometric_attempt(), BiometricAttempt::InFlight { .. }) {
                Progress::Confirm
            } else {
                Progress::Idle
            },
            file_missing: self.visit.file == Some(VaultFile::Missing),
            enrolled: enrolment.is_some(),
            password_is_new: (state.pending_unlock_path())
                .is_some_and(|vault| !state.may_offer_touch_id(&vault)),
            // Two questions, because the answers differ: whether the sensor
            // can be reached right now, and whether the Mac has one. With
            // the lid closed it has one that cannot be reached.
            sensor: if store.is_available() {
                Sensor::Ready
            } else if store.is_supported() {
                Sensor::OutOfReach
            } else {
                Sensor::Missing
            },
            mac_password_allowed: self.settings(cx).biometric_allow_passcode_fallback,
            cost: prompt.as_ref().and_then(|prompt| prompt.kdf_confirmation),
            failure: prompt.as_ref().and_then(|prompt| prompt.error),
            touch_id_failure: state.biometric_failure().cloned(),
            answer: self.visit.answer.clone(),
            saved_password_outdated: self.visit.saved_password_outdated,
            vault: self
                .visit
                .vault
                .as_deref()
                .map(vault_name)
                .unwrap_or_default(),
            wrong_passwords: self.visit.wrong_passwords,
            password_wanted: self.visit.password_wanted || password_focused || password_typed,
            key_file_known: self.key_file(cx).is_some(),
            key_file_said: state.key_file_was_said(),
            password_focused,
            caps_lock: window.capslock().on,
            shield_refused: self.visit.shield_refused,
            holds_changes: self.visit.holds_changes,
            draft_waits: (self.visit.vault.as_deref())
                .is_some_and(|vault| state.has_a_draft_of(vault)),
            loses_a_draft: state.speaks_of_a_lost_draft(),
        }
    }

    /// The key file that goes with the password. The screen names it.
    pub(super) fn key_file(&self, cx: &App) -> Option<PathBuf> {
        self.state.read(cx).key_file_to_unlock_with()
    }

    fn password_has_caret(&self, window: &Window, cx: &App) -> bool {
        let password = self.password_input.read(cx);
        password.focus_handle(cx).is_focused(window)
    }

    fn focus_password(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.password_input
            .update(cx, |input, cx| input.focus(window, cx));
    }

    pub(crate) fn lock_switch(&self) -> &FocusHandle {
        &self.lock_parts.switch
    }

    pub(crate) fn key_file_ways(&self) -> &FocusHandle {
        &self.lock_parts.key_file_ways
    }

    pub(crate) fn lock_scroll(&self) -> &ScrollHandle {
        &self.lock_parts.scroll
    }

    pub(crate) fn breath(&self) -> &BreathPhase {
        &self.lock_parts.breath
    }

    pub(crate) fn ride(&self) -> &Ride {
        &self.lock_parts.ride
    }

    /// Keeps how the lock button was pressed for [`Self::ride_the_lid_down`].
    pub(super) fn note_lock_click(&mut self, click: &ClickEvent) {
        self.lock_parts.lock_click = Some(motion::input_of(click));
    }

    /// After a click on a lock button Ferris rides the lid of the chest down.
    /// The vault is locked before this is called, and the screen is complete
    /// under the ride. A lock that still waits for a save has another screen
    /// first, and `show_what_was_locked` ends the ride when this one follows.
    pub(super) fn ride_the_lid_down(&mut self, reason: LockReason, cx: &App) {
        // Spent with the first lock after it, whatever that lock was for.
        let click = self.lock_parts.lock_click.take();
        if let (LockReason::Click, Some(input)) = (reason, click) {
            self.lock_parts.ride.begin(input, cx);
        }
    }

    /// Remembers which vault this window is about. A lock leads back to it,
    /// and nothing does to one that somebody has just removed.
    /// Runs with every change of the state, and once more before each lock,
    /// which can come in the same update as a change.
    pub(super) fn note_vault_on_screen(&mut self, cx: &App) {
        let state = self.state.read(cx);
        let before = &mut self.lock_parts.on_screen;
        *before = match state.vault_status() {
            VaultStatus::Open { path, .. }
            | VaultStatus::Opening { path }
            | VaultStatus::AwaitingPassword { path, .. } => Some(path.clone()),
            // Everything is locked, or will be after the last save.
            VaultStatus::Empty | VaultStatus::LockedPendingSave => {
                before.take().filter(|path| !state.is_being_removed(path))
            }
        };
    }

    /// The person leaves the lock screen for the list of vaults, and nothing
    /// brings it back.
    pub(super) fn leave_lock_screen(&mut self) {
        self.lock_parts.on_screen = None;
    }

    /// A lock leads to the lock screen of the vault that was on the screen,
    /// whoever locked it and however long its last save took. That holds for
    /// a vault that was open and for one that waited for its password: a
    /// second lock changes nothing but what was typed. Touch ID waits there
    /// until someone asks for it, since a lock is not a wish to unlock.
    ///
    /// Runs when the lock service says that everything is locked, and with
    /// every change of the state: after a lock that had to wait for a save,
    /// and once a dialog that opened over the lock is closed.
    ///
    /// Nothing leads back to a vault that somebody has removed. The window goes
    /// on to the next one then, and has no page for no vault at all: the first
    /// start takes its place.
    pub(super) fn show_what_was_locked(&mut self, cx: &mut Context<Self>) {
        self.note_vault_on_screen(cx);
        let state = self.state.read(cx);
        // A dialog that is open already would go with the request.
        let shows_nothing = matches!(state.vault_status(), VaultStatus::Empty);
        // So would the wait for a file that has another window.
        if !shows_nothing || state.overlay().is_active() {
            return;
        }
        let before = self.lock_parts.on_screen.take();
        let Some(path) = before.or_else(|| state.next_vault()) else {
            start::takes_the_place_of(self.window_handle, &self.state, cx);
            return;
        };
        self.visit = LockVisit::default();
        // Only the click that begins a ride right after this has one, not
        // one from before a save that took its time.
        self.lock_parts.ride.end();
        self.state
            .update(cx, |state, cx| state.ask_again_after_lock(path, cx));
    }

    /// Notes since when the screen asks about the cost. Under a dialog of the
    /// app nobody reads it.
    fn sync_cost_question(&mut self, cx: &App) {
        let state = self.state.read(cx);
        let cost = state
            .kdf_confirmation_for_pending()
            .filter(|_| !self.is_covered(cx));
        let typing = !self.password_input.read(cx).value().is_empty();
        let now = cx.background_executor().now();
        self.visit.cost = CostOnScreen::next(self.visit.cost, cost, typing, now);
    }

    /// The window is in front again, and may show something else than when it
    /// went: the lid was opened or closed, the file is back, Caps Lock is on.
    pub(super) fn lock_screen_is_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(cost) = &mut self.visit.cost {
            cost.back_in_front(cx.background_executor().now());
        }
        self.follow_focus(window, cx);
        self.put_caret_into_password(window, cx);
        self.look_for_vault_file(window, cx);
        self.note_modifiers(window, cx);
    }

    /// Whether what was just pressed may answer the cost question, if there
    /// is one. A click always does, a key only once someone can have read
    /// it.
    pub(super) fn answers_cost_question(&mut self, window: &Window, cx: &App) -> bool {
        if motion::last_input(cx) != Input::Keyboard {
            return true;
        }
        let in_field = self.password_has_caret(window, cx);
        let now = cx.background_executor().now();
        self.visit
            .cost
            .as_mut()
            .is_none_or(|cost| cost.takes_key(in_field, now))
    }

    /// Keeps the visit in step with the state: a new one for another vault,
    /// the wake-up when the vault opened, a look at the disk, the focus and
    /// the caret. Runs on every change of the state and of what was asked
    /// for on the screen, not while drawing.
    pub(super) fn sync_lock_visit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_what_was_locked(cx);
        let (vault, open) = {
            let state = self.state.read(cx);
            let open = match state.vault_status() {
                VaultStatus::Open { path, .. } => Some(path.clone()),
                _ => None,
            };
            (locked_vault(state).cloned(), open)
        };
        let had_caret = self.password_has_caret(window, cx);
        if self.visit.vault != vault {
            let left = std::mem::take(&mut self.visit);
            self.leaving = None;
            if left.vault.is_some() && left.vault == open {
                self.wake_ferris(&left, window, cx);
                // It came while the vault was opening already.
                if let Some(words) = left.answer {
                    (self.main_view).update(cx, |view, cx| view.say(words, cx));
                }
            }
            // Whatever screen comes next begins at its top, the one of a lock
            // that waits for a save as well.
            self.lock_parts.scroll = ScrollHandle::new();
            if !self.is_covered(cx) {
                window.focus(&self.focus_handle, cx);
            }
            self.visit.vault = vault;
            self.look_for_vault_file(window, cx);
        }
        let holds_changes = (self.visit.vault.as_deref())
            .is_some_and(|vault| self.state.read(cx).holds_unsaved_changes_of(vault));
        if std::mem::replace(&mut self.visit.holds_changes, holds_changes) && !holds_changes {
            // They were saved, so the file is back in its place.
            self.visit.file = None;
            self.look_for_vault_file(window, cx);
        }
        self.sync_cost_question(cx);

        if self.unlock_form_paused(cx) {
            // What opens the vault now is the answer to the dialog.
            self.visit.sent_by = None;
            // Nobody has read the sentence yet if the dialog came by itself,
            // such as when a file brings the window to the front.
            if !self.visit.asked_by_itself {
                self.visit.answer = None;
            }
        } else {
            self.visit.asked_by_itself = false;
        }
        let failure = {
            let state = self.state.read(cx);
            state.unlock_prompt().and_then(|prompt| prompt.error)
        };
        if self.visit.failure != failure {
            self.visit.failure = failure;
            if failure.is_some() {
                self.visit.answer = None;
            }
            match failure {
                Some(UnlockFailure::FileMissing) => {
                    self.visit.file = Some(VaultFile::Missing);
                    self.take_empty_field_away(window, cx);
                }
                Some(UnlockFailure::SavedPassword) => self.visit.saved_password_outdated = true,
                Some(failure) if failure.is_about_the_vault() => {
                    // No password opens it, so none waits in a field that is
                    // no longer there.
                    self.clear_typed_password(window, cx);
                    // It is about the file as it is now, not as it was when
                    // the screen came up.
                    self.visit.file = None;
                    self.look_for_vault_file(window, cx);
                }
                _ => {}
            }
        }
        self.follow_focus(window, cx);
        // A lock lets go of secure input. When it leads back to the field
        // that had the caret, GPUI finds the focus where it was in the last
        // frame and reports nothing. Behind another app the caret can stay in
        // the field too, and nothing is held until the window is back.
        if had_caret
            && window.is_window_active()
            && self.secure_input.is_none()
            && self.password_has_caret(window, cx)
        {
            self.hold_secure_input(cx);
        }
    }

    fn shown(&self, window: &Window, cx: &App) -> Shown {
        let state = self.state.read(cx);
        if locked_vault(state).is_none() {
            return Shown::Nothing;
        }
        if self.is_covered(cx) {
            return Shown::Covered;
        }
        let facts = self.lock_facts(window, cx);
        let controls = Controls {
            field: None,
            unusable: false,
            second: false,
            forget: facts.enrolled,
        };
        match facts.stage() {
            Stage::Confirm(_) => Shown::Dialog,
            Stage::Opening => Shown::Opening,
            Stage::Unusable { .. } => Shown::Controls(Controls {
                unusable: true,
                ..controls
            }),
            Stage::Ask(ask) => Shown::Controls(Controls {
                field: ask.password.map(|field| field.key_file),
                second: ask.second.is_some(),
                ..controls
            }),
        }
    }

    /// Moves the focus on when what stands on the screen has changed: to the
    /// shell, unless it is in a field that still shows, and from there into
    /// a password field.
    ///
    /// The caret stays out after a dialog of macOS that gave no answer: what
    /// is typed next was meant for that. One that did leads to the vault
    /// being opened, and what comes after that is about the password again.
    ///
    /// A key file that is on its way ends here too, with its dialog, once the
    /// screen takes none any more: it opens the vault, asks for a finger or
    /// cannot use the file.
    fn follow_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.visit.key_file.is_some() && !self.takes_a_key_file(window, cx) {
            self.visit.key_file = None;
        }
        let shown = self.shown(window, cx);
        let before = std::mem::replace(&mut self.visit.shown, shown);
        if shown == before {
            return;
        }
        self.visit.caret_due = shown.has_field() && before != Shown::Dialog;
        match shown {
            Shown::Nothing => return,
            Shown::Covered => {
                // Not every dialog takes the focus, and what is typed over
                // one is not for the field below it. The caret comes back
                // when the dialog goes.
                if self.password_has_caret(window, cx) {
                    window.focus(&self.focus_handle, cx);
                }
                return;
            }
            Shown::Dialog | Shown::Opening | Shown::Controls(_) => {}
        }
        if !shown.has_field() || !self.password_has_caret(window, cx) {
            window.focus(&self.focus_handle, cx);
        }
        self.put_caret_into_password(window, cx);
    }

    /// Puts the caret into the password field that came up, once, as soon as
    /// the window is in front.
    fn put_caret_into_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_window_active() || !std::mem::take(&mut self.visit.caret_due) {
            return;
        }
        if !self.password_has_caret(window, cx) {
            self.focus_password(window, cx);
        }
    }

    /// What had the keyboard on this screen is gone. The password field gets
    /// it, if there is one.
    pub(super) fn caret_comes_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shown(window, cx).has_field() {
            self.visit.caret_due = true;
            self.put_caret_into_password(window, cx);
        }
    }

    /// The file is gone, so the field is of no use, unless something is typed
    /// into it: sending that finds out about the file as well. The vault may
    /// also open without its file.
    fn take_empty_field_away(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = !self.password_input.read(cx).value().is_empty();
        if self.visit.holds_changes || typed {
            return;
        }
        self.visit.password_wanted = false;
        if self.password_has_caret(window, cx) {
            window.focus(&self.focus_handle, cx);
        }
    }

    /// "Look again" on the screen of a vault whose file is not there. A file
    /// that is back changes the screen, and one that is not gets a sentence.
    pub(crate) fn look_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // It goes before the look, so that a second press shows as well.
        self.visit.answer = None;
        self.visit.looks_again = true;
        self.look_for_vault_file(window, cx);
        cx.notify();
    }

    /// Looks whether the vault's file is where it was, and for a key file
    /// next to it if none is known, off the foreground: it may lie on a share
    /// that takes its time to answer. Nothing waits for the answer: until it
    /// is in, the file counts as being there.
    fn look_for_vault_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.visit.vault.clone() else {
            return;
        };
        let look = cx.background_spawn(async move {
            let key_file = KeePassRepository::suggested_keyfile(&path);
            (VaultFile::look(&path), key_file)
        });
        // Kept with the visit: a look for another vault ends with it.
        self.visit.look = Some(cx.spawn_in(window, async move |shell, cx| {
            let (file, key_file) = look.await;
            let _ = shell.update_in(cx, |shell, window, cx| {
                shell.take_key_file(key_file, cx);
                let is_asked = std::mem::take(&mut shell.visit.looks_again);
                let still_missing = crate::tr!("lock.still_missing");
                if file != VaultFile::Missing {
                    shell.says_no_longer(&still_missing, cx);
                } else if is_asked {
                    shell.answer(still_missing, cx);
                }
                let before = shell.visit.file.replace(file);
                if before == Some(file) {
                    return;
                }
                if file == VaultFile::Missing {
                    shell.take_empty_field_away(window, cx);
                } else if before.is_some()
                    && shell
                        .visit
                        .failure
                        .is_some_and(UnlockFailure::is_about_the_vault)
                {
                    // Another program wrote the file since, KeePassXC for
                    // one, which can turn an old format into a new one.
                    shell
                        .state
                        .update(cx, |state, cx| state.clear_unlock_error(cx));
                }
                shell.follow_focus(window, cx);
                cx.notify();
            });
        }));
    }

    /// A key file was found next to the vault. It is the one to use unless one
    /// is known already or somebody has said which one it is.
    fn take_key_file(&mut self, found: Option<PathBuf>, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let Some(path) = state.pending_unlock_path() else {
            return;
        };
        if found.is_none()
            || state.key_file_was_said()
            || state.pending_unlock_keyfile().is_some()
            || state.holds_unsaved_changes_of(&path)
        {
            return;
        }
        self.state
            .update(cx, |state, cx| state.set_unlock_keyfile(found, cx));
    }

    /// Whether nobody knows yet if a key file lies next to the vault. After
    /// a lock the screen is up before the disk was asked.
    pub(super) fn key_file_is_unknown(&self, cx: &App) -> bool {
        self.visit.file.is_none() && !self.state.read(cx).key_file_was_said()
    }

    /// Brings up the password field with the caret in it, for the quiet
    /// second way and for Return while another way is the first.
    pub fn show_password_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.visit.password_wanted = true;
        self.focus_password(window, cx);
        self.follow_focus(window, cx);
        cx.notify();
    }

    /// Asks macOS for the key file of the vault on the screen. A second press
    /// brings the dialog back in front, which can lie behind the window. Whoever
    /// closes it without a file goes on with the password, and nothing else has
    /// changed.
    pub fn choose_a_key_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.takes_a_key_file(window, cx) {
            return;
        }
        let asks = self.visit.key_file.as_ref();
        if asks.is_some_and(KeyFileOnItsWay::comes_to_the_front) {
            return;
        }
        self.visit.key_file = Some(KeyFileOnItsWay::asked_for(
            window,
            cx,
            |shell, file, window, cx| {
                shell.visit.key_file = None;
                match file {
                    Some(file) => shell.use_key_file(Some(file), window, cx),
                    // It comes only while there is a field for it.
                    None => shell.caret_comes_back(window, cx),
                }
            },
        ));
    }

    /// A file that is called a key file was dropped on the screen. If it is none,
    /// it is what any other file would have been.
    pub(super) fn drop_a_key_file(
        &mut self,
        file: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.visit.key_file = Some(KeyFileOnItsWay::dropped(
            file.clone(),
            window,
            cx,
            |shell, found, window, cx| {
                shell.visit.key_file = None;
                match found {
                    Some(file) => shell.use_key_file(Some(file), window, cx),
                    None => shell.open_vault_from_outside(file, window, cx),
                }
            },
        ));
    }

    /// Unlocks with `file` from now on, or without one. What went wrong before
    /// was about another key file, and the password comes next. One that is still
    /// on its way comes too late.
    ///
    /// Behind the dialog the vault can have begun to open, or its file can be
    /// gone. Then there is nothing the key file could be for.
    pub fn use_key_file(
        &mut self,
        file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.takes_a_key_file(window, cx) {
            return;
        }
        self.visit.key_file = None;
        // The one that is saved may fit this one.
        self.visit.saved_password_outdated = false;
        self.visit.password_wanted = true;
        self.visit.no = None;
        self.visit.answer = None;
        self.state
            .update(cx, |state, cx| state.say_key_file(file, cx));
        self.follow_focus(window, cx);
        self.caret_comes_back(window, cx);
        cx.notify();
    }

    /// Whether the screen waits for somebody to unlock its vault. With Touch ID
    /// first the field for the password comes with the key file.
    pub(super) fn takes_a_key_file(&self, window: &Window, cx: &App) -> bool {
        let is_locked = locked_vault(self.state.read(cx)).is_some();
        is_locked && matches!(self.lock_facts(window, cx).stage(), Stage::Ask(_))
    }

    /// Whether the lock screen still fades over the vault that has just
    /// opened. The vault takes keys and clicks below it, for the search and the
    /// list, but no command that is about an entry.
    pub(super) fn lock_screen_fades(&self) -> bool {
        self.leaving.is_some()
    }

    /// In a low window the end of the content lies below the edge. The buttons
    /// for the key file stand there and come into view with the focus.
    pub(super) fn show_end_of_lock_screen(&mut self, cx: &mut Context<Self>) {
        self.lock_parts.scroll.scroll_to_bottom();
        cx.notify();
    }

    /// The password was sent. The field stays the way in should it be
    /// wrong, and comes back with the caret in it then.
    pub(super) fn note_password_sent(&mut self, cx: &mut Context<Self>) {
        self.visit.password_wanted = true;
        self.visit.sent_by = Some(motion::last_input(cx));
        self.visit.shake = None;
        self.visit.no = None;
        self.visit.answer = None;
    }

    /// The typed password did not fit the vault on the screen.
    pub(super) fn note_wrong_password(&mut self, cx: &mut Context<Self>) {
        self.visit.wrong_passwords = self.visit.wrong_passwords.saturating_add(1);
        self.visit.shake = Shake::begin(cx);
        self.visit.no = Some(No::begin(cx));
        cx.notify();
    }

    /// The answer to "Forget Touch ID": whether the password is gone from
    /// the keychain.
    pub(super) fn note_forgetting_touch_id(&mut self, gone: bool, cx: &mut Context<Self>) {
        self.visit.answer = (!gone).then(|| tr!("lock.error.touch_id_kept"));
        cx.notify();
    }

    /// What somebody types next is about the password again.
    pub(super) fn password_changed(&mut self, cx: &mut Context<Self>) {
        if self.password_input.read(cx).value().is_empty() {
            return;
        }
        let (answer, no) = (self.visit.answer.take(), self.visit.no.take());
        if answer.is_some() || no.is_some() {
            cx.notify();
        }
    }

    /// Says what became of something that somebody has just done in this
    /// window: in the head of the list, or on the lock screen below the
    /// field. It stays there until the next thing is done. The page about a
    /// version makes room for it, as it does over a vault, and so does the list
    /// of the vaults.
    pub(super) fn answer(&mut self, words: SharedString, cx: &mut Context<Self>) {
        let is_open = matches!(self.state.read(cx).vault_status(), VaultStatus::Open { .. });
        if is_open {
            return (self.main_view).update(cx, |view, cx| view.say(words, cx));
        }
        if self.makes_room_for_an_answer(cx) {
            self.uncover(cx);
        }
        self.visit.answer = Some(words);
        cx.notify();
    }

    /// `words` are no longer true. Something newer in their place stays.
    pub(super) fn says_no_longer(&mut self, words: &SharedString, cx: &mut Context<Self>) {
        if self.visit.answer.as_ref() == Some(words) {
            self.visit.answer = None;
            cx.notify();
        }
        (self.main_view).update(cx, |view, cx| view.says_no_longer(words, cx));
    }

    /// What was answered last on this screen, for the one of a lock that waits.
    pub(crate) fn answer_on_the_lock_screen(&self) -> Option<SharedString> {
        self.visit.answer.clone()
    }

    /// Whether Return belongs to an element that has focus, such as a quiet
    /// button, rather than to the screen. A switch answers to Space, and
    /// Return next to it sends the password.
    pub(super) fn return_belongs_to_a_button(&self, window: &Window, cx: &App) -> bool {
        self.lock_screen(window, cx).is_some()
            && !self.password_has_caret(window, cx)
            && !self.lock_parts.switch.contains_focused(window, cx)
            && window
                .focused(cx)
                .is_some_and(|focused| focused != self.focus_handle)
    }

    /// Whether Return has nothing to send yet: the password field is empty
    /// and the caret is elsewhere.
    pub(super) fn return_asks_for_the_password(
        &self,
        ask: &Ask,
        window: &Window,
        cx: &App,
    ) -> bool {
        ask.password.is_some()
            && self.password_input.read(cx).value().is_empty()
            && !self.password_has_caret(window, cx)
    }

    /// Redraws the hint about Caps Lock when the key was pressed.
    pub(super) fn note_modifiers(&mut self, window: &Window, cx: &mut Context<Self>) {
        let on = window.capslock().on;
        if std::mem::replace(&mut self.caps_lock, on) != on && self.visit.vault.is_some() {
            cx.notify();
        }
    }

    /// Ferris wakes up over the open vault, if this window shows it. What
    /// Touch ID opened was completed by the finger, whatever key asked for
    /// it, and a vault the quick access panel opened leaves this window
    /// alone. One that comes back with changes that are in no file yet is
    /// there without him.
    fn wake_ferris(&mut self, left: &LockVisit, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(path), true) = (&left.vault, window.is_window_active()) else {
            return;
        };
        if self.is_covered(cx) || left.holds_changes {
            return;
        }
        let input = left.sent_by.unwrap_or(Input::System);
        let Some(wake_up) = WakeUp::begin(&mut self.moment, input, &self.lock_parts.breath, cx)
        else {
            return;
        };
        let end = cx.background_executor().timer(wake_up.takes());
        // A finger can push past either end, which only the next frame would
        // put right.
        let scroll = &self.lock_parts.scroll;
        let gone = gone_above(scroll).min(scroll.max_offset().y).max(px(0.));
        self.leaving = Some(Leaving {
            wake_up,
            title: self.title_over(path, cx),
            vault: self.shown_vault_name(path, cx),
            gone,
            _end: cx.spawn(async move |shell, cx| {
                end.await;
                let _ = shell.update(cx, |shell, cx| {
                    shell.leaving = None;
                    cx.notify();
                });
            }),
        });
    }
}

/// The vault on the lock screen: it waits for its password, or it is being
/// opened with one.
fn locked_vault(state: &AppState) -> Option<&PathBuf> {
    match state.vault_status() {
        VaultStatus::AwaitingPassword { path, .. } | VaultStatus::Opening { path } => Some(path),
        _ => None,
    }
}
