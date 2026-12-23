//! The panel's root view: the search field over the results, and the footer
//! that says what Return does. While no vault is open it is the locked panel
//! of `locked.rs`.
//!
//! Once something is typed, or a row is picked, the selected entry shows on
//! the right: its title and vault, the user name, the password as a secret
//! field and the one-time code as a ring, each under a label with the key
//! that copies it and with a button that does the same, through the
//! clipboard service. A copy leaves the panel open. The panel never
//! reveals the password and never unmasks the code; whether VoiceOver runs
//! comes from `a11y_prefs` alone, read when the panel opens and whenever it
//! becomes key, and the two components put a secret into the accessibility
//! tree only while it is revealed and VoiceOver runs, so in the panel never.
//! The password and the code are read by the selected entry's id while the
//! panel draws, never through the main window's selection, and kept nowhere.
//!
//! Everything that touches a secret, and the copy of the user name, passes
//! `PanelVm::permit` or `PanelVm::return_runs` first, whichever way it came:
//! Return, a key, the menu or a click. A key that comes too early is dropped;
//! for a copy the footer then says that nothing was copied, where it would
//! have confirmed it. In its last five seconds a one-time code is not copied:
//! the panel says when the next one starts, asks `PanelVm::permit` once more
//! and copies that (`copy_code`), unless something else is copied before, in
//! the panel or anywhere else.
//!
//! A search without a match names the vault and offers the main window, to
//! unlock other vaults or to add an entry. What failed stands in one carmine
//! line above the search, an alert, until the next key. The footer's menu
//! button opens the commands of the command table for the selected row, each
//! with its keys.
//!
//! The keyboard stays in the search field. Cmd+C, which the GPUI Kit input
//! binds to its own Copy, and Cmd+1 to Cmd+9 and Cmd+W, which an app-wide
//! binding would take, are bound in the context `Panel > Input`; so are ↑
//! and ↓, which reach the panel either way, because the Kit's single-line
//! input has no handler for them. The others go through `Panel`
//! (`app::actions::bind_panel_keys` says why).
//!
//! Cmd+C means two things. With text selected in the search field it copies
//! that text, and the field does so itself, as in any other app: an ordinary
//! copy that no rule here is about, since the text is what the user typed.
//! The preview shows Cmd+C next to the user name all the time, so the footer
//! says that it was the text. With nothing selected it copies the user name.
//! The field's own Copy and
//! Cut, which the menus send, are caught at the root before the field sees
//! them: Copy goes by the same two meanings, Cut does nothing. In the locked
//! panel all of them do nothing, so what is typed there never gets out.
//!
//! Every key and click in the window counts as activity for the auto-lock,
//! in `PanelView::new` and `input_activity`, and nowhere else.

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Action, Anchor, AnyElement, App, AppContext as _, Context, Div, Entity, FocusHandle,
    Focusable as _, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    RenderOnce, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    Subscription, Task, WeakEntity, Window, div, px,
};
use gpui_component::input::{Copy as FieldCopy, Cut as FieldCut, InputEvent, InputState};
use gpui_component::popover::Popover;
use zeroize::Zeroizing;

use crate::app::actions::{
    ClosePanel, NewEntry, OpenSettings, PANEL_CONTEXT, PanelCopyAddress, PanelCopyCode,
    PanelCopyPassword, PanelCopyUsername, PanelLockAll, PanelMoveDown, PanelMoveUp, PanelNewEntry,
    PanelOpenAddress, PanelPrimary, PanelSelect, PanelSettings, PanelShowInApp,
};
use crate::app::kinds::EntryKind;
use crate::app::registry::{self, CommandId};
use crate::app::services::activity::{self, ActivitySource};
use crate::app::services::clipboard::ClipboardService;
use crate::app::services::copy_clock::CopyClock;
use crate::app::services::menubar;
use crate::app::services::one_time_code::{self, Copying, Waiting};
use crate::app::services::settings::SettingsStore;
use crate::app::unlock::touch_id;
use crate::app::{AppState, LibrarySelection};
use crate::keepass::OtpDisplay;
use crate::launch::{self, LaunchError};
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::{
    AccessibilityId, Button, Chip, CopyState, CopyThread, IconButton, OtpRing, OtpSize,
    PanelFooter, ResultList, Row, RowDensity, SearchGroup, SecretField, Shortcut, TextField, Tile,
};
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::motion;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};
use crate::ui::vm::panel::{
    FooterModel, FooterNote, Hint, Hit, PanelError, PanelVm, Permit, PreviewModel, Value, web_url,
};

use super::locked::Locked;

/// The width of the preview next to the list, in points.
const PREVIEW_WIDTH: f32 = 280.0;

/// How often the one-time code ring is drawn again while it shows.
const OTP_TICK: Duration = Duration::from_millis(1000 / motion::TIMER_OTP_HZ as u64);

/// How long macOS may take to make a new panel the key window. It took at
/// most 50 ms when measured.
pub(super) const KEY_WAIT: Duration = Duration::from_secs(1);

/// The keys of the New button, bound to `PanelNewEntry` in the panel.
const NEW_ENTRY_KEYS: &str = "cmd-n";

/// The panel's root view.
pub struct PanelView {
    pub(super) vm: Entity<PanelVm>,
    pub(super) state: Entity<AppState>,
    pub(super) search: Entity<InputState>,
    /// The locked panel's field. It has the keyboard while no vault is open
    /// and the search field is not shown.
    pub(super) focus: FocusHandle,
    /// What the locked panel holds; empty once a vault is open.
    pub(super) locked: Locked,
    /// VoiceOver runs, as `a11y_prefs` said when the panel opened or last
    /// became key. The preview's secret field and ring get it, and nothing
    /// else sets it.
    assistive: bool,
    /// The line remains on screen for this opening. Only its first paint
    /// should schedule a settings update.
    hint_painted: Rc<std::cell::Cell<bool>>,
    /// The entry and the value the last copy took, and what the copy button
    /// shows for it now.
    copied: Option<(String, Value, CopyState)>,
    /// The time the copy has left, for the thread under the search field.
    clock: Entity<CopyClock>,
    /// Moves `copied` from the flash to the tick and back to idle.
    _copy_flash: Option<Task<()>>,
    /// Copies the next one-time code when it starts, unless the model says
    /// by then that nobody waits for it any more.
    _code_wait: Option<Task<()>>,
    /// Draws the one-time code ring again, while one shows.
    _otp_tick: Option<Task<()>>,
    /// Waits for the panel to become key.
    _key_check: Option<Task<()>>,
    /// The locked panel's clock, while it is locked.
    _tick: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

/// Whether VoiceOver runs, as macOS says. The one source of the preview's
/// `assistive` flag; tests put their own answer in its place.
fn voiceover_running() -> bool {
    #[cfg(test)]
    {
        super::tests::apps::voiceover_running()
    }
    #[cfg(not(test))]
    {
        crate::ui::ds::a11y_prefs::read().voiceover
    }
}

impl PanelView {
    pub(super) fn new(
        vm: Entity<PanelVm>,
        state: Entity<AppState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = vm.read(cx).query().to_string();
        let search = cx.new(|cx| {
            let mut input =
                InputState::new(window, cx).placeholder(tr!("quick.search.placeholder"));
            input.set_value(query, window, cx);
            input
        });
        let focus = cx.focus_handle();
        let this_window = window.window_handle();
        let keyed_vm = vm.clone();
        let clock = cx.new(CopyClock::new);
        let subscriptions = vec![
            // The locked panel shows nothing of a copy.
            cx.observe(&clock, |view, _, cx| {
                if !view.is_locked(cx) {
                    cx.notify();
                }
            }),
            cx.subscribe_in(&search, window, Self::on_search_event),
            cx.observe_in(&vm, window, |view, _, window, cx| {
                view.keep_focus(window, cx);
                view.sync_otp_tick(cx);
                cx.notify();
            }),
            cx.observe_in(&state, window, |view, _, window, cx| {
                view.locked_state_changed(window, cx);
            }),
            // Taking the keyboard begins the locked panel's buffer. A click
            // into another app takes it away: the panel closes, as it does
            // on Escape, unless the Touch ID dialog took it (`locked.rs`).
            // Each time it is key, VoiceOver is asked again.
            cx.observe_window_activation(window, |view, window, cx| {
                let active = window.is_window_active();
                if active {
                    view._key_check = None;
                    view.assistive = voiceover_running();
                }
                view.on_activation(active, window, cx);
            }),
            // Every key press in this window, typed text and shortcuts alike,
            // before key bindings and the text field see it. It also takes
            // the line about what failed away.
            cx.intercept_keystrokes(move |_, window, cx| {
                if window.window_handle() == this_window {
                    activity::touch(ActivitySource::Panel);
                    keyed_vm.update(cx, |vm, cx| {
                        if vm.clear_error() {
                            cx.notify();
                        }
                    });
                }
            }),
        ];
        let mut view = Self {
            vm,
            state,
            search,
            focus,
            locked: Locked::default(),
            assistive: voiceover_running(),
            hint_painted: Rc::default(),
            copied: None,
            clock,
            _copy_flash: None,
            _code_wait: None,
            _otp_tick: None,
            _tick: None,
            _key_check: None,
            _subscriptions: subscriptions,
        };
        if view.is_locked(cx) {
            view.read_kind(cx);
            view._tick = Some(Self::start_tick(window, cx));
        }
        view.keep_focus(window, cx);
        view.sync_otp_tick(cx);
        view.close_unless_key(window, cx);
        view
    }

    /// Losing the keyboard closes the panel, but a panel that never got it
    /// has nothing to lose: it would stay in front with the vault's entries,
    /// deaf to Escape, and no longer goes away when the app is hidden. So it
    /// closes when macOS has not made it key by then. The Touch ID dialog
    /// holds the keyboard as long as it is up; `on_answered` starts the wait
    /// again.
    pub(super) fn close_unless_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._key_check = Some(cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(KEY_WAIT).await;
            let _ = view.update_in(cx, |view, window, cx| {
                if !window.is_window_active() && !view.locked.prompt_is_up() {
                    view.locked.wipe();
                    super::remove_from_inside(window, cx);
                }
            });
        }));
    }

    #[cfg(test)]
    pub(super) fn waits_for_key(&self) -> bool {
        self._key_check.is_some()
    }

    /// Draws the panel again ten times a second while the preview shows a
    /// one-time code, and not at all otherwise.
    fn sync_otp_tick(&mut self, cx: &mut Context<Self>) {
        let shows_code = self
            .vm
            .read(cx)
            .preview()
            .is_some_and(|preview| preview.has_code);
        match (shows_code, self._otp_tick.is_some()) {
            (true, false) => {
                self._otp_tick = Some(cx.spawn(async move |view, cx| {
                    loop {
                        cx.background_executor().timer(OTP_TICK).await;
                        let drawn = view.update(cx, |_, cx| {
                            #[cfg(test)]
                            super::tests::apps::note_otp_tick();
                            cx.notify();
                        });
                        if drawn.is_err() {
                            break;
                        }
                    }
                }));
            }
            (false, true) => self._otp_tick = None,
            _ => {}
        }
    }

    /// The keyboard goes to the search field, or to the locked panel's field
    /// while no vault is open.
    fn keep_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.vm.read(cx).vault_name().is_some() {
            if !self.search.read(cx).focus_handle(cx).is_focused(window) {
                self.search.update(cx, |input, cx| input.focus(window, cx));
            }
        } else if !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
    }

    fn on_search_event(
        &mut self,
        search: &Entity<InputState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let query = search.read(cx).value().to_string();
        let state = self.state.clone();
        self.vm.update(cx, |vm, cx| {
            vm.set_query(query, state.read(cx));
            cx.notify();
        });
    }

    fn update_vm(&self, cx: &mut Context<Self>, update: impl FnOnce(&mut PanelVm)) {
        self.vm.update(cx, |vm, cx| {
            update(vm);
            cx.notify();
        });
    }

    /// Says in the line above the search what failed, until the next key.
    /// The tick of an earlier copy goes with its confirmation.
    fn fail(&mut self, error: PanelError, cx: &mut Context<Self>) {
        self.copied = None;
        self._copy_flash = None;
        self.update_vm(cx, |vm| {
            vm.flash(None);
            vm.fail(error);
        });
    }

    /// Escape closes the footer's menu first, then ends a wait for the next
    /// one-time code, then clears a search that holds text; Cmd+W and Escape
    /// on an empty search close the panel, and nothing else.
    fn on_close(&mut self, action: &ClosePanel, window: &mut Window, cx: &mut Context<Self>) {
        if action.clear_search_first && self.vm.read(cx).menu_open() {
            self.update_vm(cx, |vm| vm.set_menu_open(false));
            return;
        }
        if action.clear_search_first && self.vm.read(cx).waiting_code().is_some() {
            self._code_wait = None;
            self.update_vm(cx, PanelVm::cancel_waiting_code);
            return;
        }
        if self.is_locked(cx) {
            // Under the panel's own prompt, Escape is meant for the dialog.
            if action.clear_search_first
                && (self.locked.prompt_is_up() || self.escape_locked(window, cx))
            {
                return;
            }
            self.close(window, cx);
            return;
        }
        if action.clear_search_first && !self.vm.read(cx).query().is_empty() {
            self.search
                .update(cx, |input, cx| input.set_value("", window, cx));
            let state = self.state.clone();
            self.vm.update(cx, |vm, cx| {
                vm.set_query("", state.read(cx));
                cx.notify();
            });
            return;
        }
        self.close(window, cx);
    }

    /// Closes the panel from inside its window. What was typed while locked
    /// is wiped first.
    pub(super) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.locked.wipe();
        super::close_from(window, cx);
    }

    fn on_move_up(&mut self, _: &PanelMoveUp, _: &mut Window, cx: &mut Context<Self>) {
        self.update_vm(cx, |vm| vm.move_selection(-1));
    }

    fn on_move_down(&mut self, _: &PanelMoveDown, _: &mut Window, cx: &mut Context<Self>) {
        self.update_vm(cx, |vm| vm.move_selection(1));
    }

    fn on_select(&mut self, action: &PanelSelect, _: &mut Window, cx: &mut Context<Self>) {
        let number = action.number;
        self.update_vm(cx, |vm| vm.select_number(number));
    }

    fn on_copy_password(&mut self, _: &PanelCopyPassword, _: &mut Window, cx: &mut Context<Self>) {
        self.copy(Value::Password, cx);
    }

    /// Cmd+C: the user name, unless text is selected in the search field.
    /// Then the key goes back to the field, which copies that text itself.
    fn on_copy_username(
        &mut self,
        _: &PanelCopyUsername,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.search_text_is_selected(window, cx) {
            window.dispatch_action(Box::new(FieldCopy), cx);
            return;
        }
        self.copy(Value::User, cx);
    }

    /// Whether the open panel's search field has the keyboard and text
    /// selected in it. The locked panel has no such field. Tab can take the
    /// keyboard to a button; the text stays selected then, but no Copy
    /// reaches the field.
    fn search_text_is_selected(&self, window: &Window, cx: &App) -> bool {
        let search = self.search.read(cx);
        !self.is_locked(cx) && search.is_copyable() && search.focus_handle(cx).is_focused(window)
    }

    fn on_copy_code(&mut self, _: &PanelCopyCode, _: &mut Window, cx: &mut Context<Self>) {
        self.copy(Value::Code, cx);
    }

    fn on_show_in_app(&mut self, _: &PanelShowInApp, window: &mut Window, cx: &mut Context<Self>) {
        self.show_in_app(None, window, cx);
    }

    fn on_copy_address(&mut self, _: &PanelCopyAddress, _: &mut Window, cx: &mut Context<Self>) {
        self.copy(Value::Address, cx);
    }

    fn on_open_address(
        &mut self,
        _: &PanelOpenAddress,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_address(window, cx);
    }

    /// Cmd+L while any vault is unlocked. That can be one behind the unlock
    /// screen of another, over which the panel is locked.
    fn on_lock_all(&mut self, _: &PanelLockAll, _: &mut Window, cx: &mut Context<Self>) {
        if self.state.read(cx).has_any_unlocked() {
            Self::lock_all(cx);
        }
    }

    /// Cmd+, in the open and in the locked panel.
    fn on_settings(&mut self, _: &PanelSettings, window: &mut Window, cx: &mut Context<Self>) {
        self.show_in_app(Some(Box::new(OpenSettings)), window, cx);
    }

    /// Cmd+N and the New button: the main window, with a new entry.
    fn on_new_entry(&mut self, _: &PanelNewEntry, window: &mut Window, cx: &mut Context<Self>) {
        self.show_in_app(Some(Box::new(NewEntry)), window, cx);
    }

    /// The search field's own Copy, from the Edit menu, the field's edit
    /// menu or `on_copy_username`. Selected text goes on to the field, which
    /// copies it the ordinary way, and the footer says so. That is a copy
    /// like any other, so it ends a wait for the next one-time code. Without
    /// any, where the field would do nothing, Copy means what Cmd+C means.
    /// Caught on the way down, because the field keeps the action to itself.
    fn on_field_copy(&mut self, _: &FieldCopy, window: &mut Window, cx: &mut Context<Self>) {
        if self.search_text_is_selected(window, cx) {
            self.copied = None;
            self._copy_flash = None;
            self.update_vm(cx, |vm| vm.note(FooterNote::CopiedText));
            return;
        }
        cx.stop_propagation();
        self.copy(Value::User, cx);
    }

    /// The search field's own Cut does nothing in the panel: the only text
    /// that goes from here to the pasteboard past the clipboard service is
    /// the one Cmd+C was pressed for.
    fn on_field_cut(&mut self, _: &FieldCut, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
    }

    /// Return: the main action of the selected entry, when Return may run
    /// one, and in the locked panel Touch ID. A copy keeps the panel open;
    /// signing in and opening a website hand over to another app and close
    /// it, and showing the entry hands over to the main window.
    fn on_primary(&mut self, _: &PanelPrimary, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_locked(cx) {
            self.on_return(window, cx);
            return;
        }
        // Return acts on what was on screen: not before the results are
        // drawn, not within 300 ms of that, and not while a vault is still
        // being unlocked. What touches a secret needs the row itself in view
        // for that long; for the rest, one exact match may take it at once.
        let now = cx.background_executor().now();
        let under_way = touch_id::unlock_under_way(self.state.read(cx));
        let vm = self.vm.read(cx);
        let (Some(command), Some(hit)) = (vm.return_runs(under_way, now), vm.selected()) else {
            self.show_selected_row(cx);
            return;
        };
        let entry_id = hit.entry_id.clone();
        if command == CommandId::ENTRY_COPY_PASSWORD {
            self.copy(Value::Password, cx);
        } else if command == CommandId::ENTRY_SAP_LOGIN {
            self.sign_in(&entry_id, window, cx);
        } else if command == CommandId::ENTRY_OPEN_WEBSITE {
            self.open_website(&entry_id, window, cx);
        } else if command == CommandId::ENTRY_SHOW_IN_APP {
            self.show_in_app(None, window, cx);
        }
    }

    /// Scrolls the list back to the selected row, for a key that was dropped
    /// because the row was not in view. The next one finds it there.
    fn show_selected_row(&self, cx: &mut Context<Self>) {
        self.update_vm(cx, |vm| vm.in_view().reveal());
    }

    /// Copies a value of the selected entry: the keys, and the menu.
    fn copy(&mut self, what: Value, cx: &mut Context<Self>) {
        let Some(entry_id) = self.vm.read(cx).selected().map(|hit| hit.entry_id.clone()) else {
            return;
        };
        self.copy_entry(&entry_id, what, cx);
    }

    /// Copies a value of the entry with `entry_id`: the keys and the menu
    /// for the selected entry, the preview's buttons for the one they show.
    /// The two are the same unless the selection has just moved, and then
    /// the click is dropped.
    fn copy_entry(&mut self, entry_id: &str, what: Value, cx: &mut Context<Self>) {
        if !self.may_copy(entry_id, what, cx) {
            return;
        }
        let state = self.state.read(cx);
        let value = match what {
            Value::Code => {
                self.copy_code(entry_id, cx);
                return;
            }
            Value::Password => state.password_for_entry(entry_id),
            Value::User => entry_of(state, entry_id)
                .map(|entry| entry.username)
                .filter(|user| !user.trim().is_empty())
                .map(Zeroizing::new),
            Value::Address => entry_of(state, entry_id)
                .map(|entry| entry.url)
                .filter(|url| !url.trim().is_empty())
                .map(Zeroizing::new),
        };
        match value {
            Some(value) => {
                let clear_after = Self::clear_after(cx);
                self.write(entry_id, what, value, clear_after, cx);
            }
            None => self.fail_to_copy(entry_id, what, cx),
        }
    }

    /// Whether a value of the entry with `entry_id` may be copied now. Every
    /// copy asks here when it starts, and one that waited for the next
    /// one-time code asks again before that is written: a password, a user
    /// name or a one-time code leaves the panel only when the model permits
    /// it for the selected row at that moment. Otherwise the clipboard stays
    /// as it was, and the panel says that nothing was copied.
    fn may_copy(&mut self, entry_id: &str, what: Value, cx: &mut Context<Self>) -> bool {
        let now = cx.background_executor().now();
        let under_way = touch_id::unlock_under_way(self.state.read(cx));
        let vm = self.vm.read(cx);
        let permit = if vm.selected().is_some_and(|hit| hit.entry_id == entry_id) {
            vm.permit(what.command(), under_way, now)
        } else {
            Permit::NotSeenYet
        };
        match permit {
            Permit::Granted => {}
            Permit::NotOffered => self.fail_to_copy(entry_id, what, cx),
            Permit::PickFirst => self.refuse_copy(FooterNote::PickBeforeCopying, cx),
            Permit::NotSeenYet => self.refuse_copy(FooterNote::CopyAgain, cx),
        }
        permit == Permit::Granted
    }

    /// The clipboard stays as it was, and the footer says so where it would
    /// have confirmed the copy. The tick of an earlier one goes, or it would
    /// stand for this one, and the row comes back into view.
    fn refuse_copy(&mut self, note: FooterNote, cx: &mut Context<Self>) {
        self.copied = None;
        self._copy_flash = None;
        self.update_vm(cx, |vm| vm.note(note));
        self.show_selected_row(cx);
    }

    /// Copies the one-time code of `entry_id`, for a copy that was permitted.
    /// A code in its last five seconds is let go: the preview counts down to
    /// the next one, and that one is copied when it starts, unless Escape,
    /// another selection, a new search, another copy, here or in another
    /// app, a lock or closing the panel ends the wait before. The row has to
    /// be in view when that code starts, as for any copy.
    fn copy_code(&mut self, entry_id: &str, cx: &mut Context<Self>) {
        let Some(starts_in) = self.copy_code_now(entry_id, cx) else {
            return;
        };
        self.copied = None;
        self.update_vm(cx, |vm| vm.wait_for_code());
        let waiting = Waiting::new(entry_id, cx);
        self._code_wait = Some(cx.spawn(async move |view, cx| {
            let mut wait = starts_in;
            loop {
                cx.background_executor()
                    .timer(Waiting::next_look(wait))
                    .await;
                let again = view.update(cx, |view, cx| {
                    if view.vm.read(cx).waiting_code() != Some(waiting.entry_id.as_str()) {
                        return None;
                    }
                    if waiting.overtaken(cx) {
                        view.update_vm(cx, PanelVm::cancel_waiting_code);
                        return None;
                    }
                    // While the old code is still there, this says how long
                    // it has left.
                    view.copy_code_now(&waiting.entry_id, cx)
                });
                match again {
                    Ok(Some(rest)) => wait = rest,
                    _ => break,
                }
            }
        }));
    }

    /// Copies the current code of `entry_id`, or says how long it is until
    /// the next one starts when this one is about to end. The copy is
    /// cleared when the code ends, if the settings do not clear it earlier.
    fn copy_code_now(&mut self, entry_id: &str, cx: &mut Context<Self>) -> Option<Duration> {
        let now = one_time_code::now(cx);
        let Some(otp) = self.state.read(cx).totp_for_entry(entry_id, now) else {
            self.fail_to_copy(entry_id, Value::Code, cx);
            return None;
        };
        match one_time_code::copying(&otp) {
            Copying::WhenNextStarts { starts_in } => Some(starts_in),
            Copying::Now { code, ends_in } => {
                // A wait gets here seconds after the key was allowed.
                if self.may_copy(entry_id, Value::Code, cx) {
                    let clear_after = one_time_code::clear_after(Self::clear_after(cx), ends_in);
                    self.write(entry_id, Value::Code, code, Some(clear_after), cx);
                }
                None
            }
        }
    }

    /// After how long the settings clear a copy; `None` is never.
    fn clear_after(cx: &mut Context<Self>) -> Option<Duration> {
        SettingsStore::handle(cx)
            .read(cx)
            .get()
            .clipboard_clear_secs
            .map(Duration::from_secs)
    }

    /// The line above the search says that the entry has no such value, or
    /// that the copy failed, and names which value it was.
    fn fail_to_copy(&mut self, entry_id: &str, what: Value, cx: &mut Context<Self>) {
        let error = match entry_of(self.state.read(cx), entry_id) {
            Some(entry) if !has_value(&entry, what) => PanelError::NothingToCopy(what),
            _ => PanelError::CopyFailed(what),
        };
        self.fail(error, cx);
    }

    /// Hands `value` to the clipboard service, which clears it after
    /// `clear_after`, and says so in the footer. The panel stays open. A
    /// password or a user name copied counts as using the entry.
    fn write(
        &mut self,
        entry_id: &str,
        what: Value,
        value: Zeroizing<String>,
        clear_after: Option<Duration>,
        cx: &mut Context<Self>,
    ) {
        let written = ClipboardService::handle(cx).update(cx, |service, cx| {
            service.write_secret(value, clear_after, cx)
        });
        if written.is_err() {
            self.fail(PanelError::CopyFailed(what), cx);
            return;
        }
        let note = match what {
            Value::Password => FooterNote::CopiedPassword,
            Value::User => FooterNote::CopiedUser,
            Value::Code => FooterNote::CopiedCode,
            Value::Address => FooterNote::CopiedAddress,
        };
        if matches!(what, Value::Password | Value::User) {
            self.state
                .update(cx, |state, _| state.mark_entry_used(entry_id));
        }
        self.update_vm(cx, |vm| vm.note(note));
        self.flash_copy(entry_id, what, cx);
    }

    /// Says in the footer that what was typed while locked is gone.
    pub(super) fn note_typed_dropped(&mut self, cx: &mut Context<Self>) {
        self.update_vm(cx, |vm| vm.note(FooterNote::TypedDropped));
    }

    /// The copy shows on the entry's row, on the value and on its button: row
    /// and value change their color for [`motion::HOLD_COPY_FLASH`], then the
    /// button shows a tick for a moment. Nothing moves, so it is the same
    /// after a key, after a click and with Reduce Motion.
    fn flash_copy(&mut self, entry_id: &str, what: Value, cx: &mut Context<Self>) {
        self.copied = Some((entry_id.to_string(), what, CopyState::Flash));
        self.update_vm(cx, |vm| vm.flash(Some(entry_id.to_string())));
        self._copy_flash = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(motion::HOLD_COPY_FLASH)
                .await;
            let _ = view.update(cx, |view, cx| {
                if let Some((_, _, state)) = &mut view.copied {
                    *state = CopyState::Check;
                }
                view.update_vm(cx, |vm| vm.flash(None));
            });
            cx.background_executor()
                .timer(motion::HOLD_COPY_CHECK)
                .await;
            let _ = view.update(cx, |view, cx| {
                view.copied = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The thread under the search field. A click on it clears the copy.
    fn thread(&self, cx: &App) -> CopyThread {
        let clock = self.clock.clone();
        CopyThread::new("panel-copy-thread", self.clock.read(cx).thread(cx))
            .on_clear(move |_, _, cx| clock.update(cx, |clock, cx| clock.clear_now(cx)))
    }

    /// What the copy button of `what` shows for the entry `entry_id`.
    fn copied_state(&self, entry_id: &str, what: Value) -> CopyState {
        match &self.copied {
            Some((copied, value, state)) if copied == entry_id && *value == what => *state,
            _ => CopyState::Idle,
        }
    }

    /// Signs in to the selected SAP system through SAP GUI, with the entry
    /// the panel selected, then closes the panel. When SAP GUI cannot be
    /// started for it, the panel stays open and the line above the search
    /// says so, without the entry's title or any of its values; a password
    /// SAP GUI cannot take gets a sentence of its own, which does not name
    /// the character. Nothing counts as used then.
    fn sign_in(&mut self, entry_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = entry_of(self.state.read(cx), entry_id) else {
            self.fail(PanelError::SignInFailed, cx);
            return;
        };
        let Some(target) = launch::primary_launcher_for(&entry) else {
            self.fail(PanelError::SignInFailed, cx);
            return;
        };
        let password = self.state.read(cx).password_for_entry(entry_id);
        let context = launch::LaunchContext {
            entry: &entry,
            password: password.as_deref().map(String::as_str),
            custom_fields: &entry.custom_fields,
        };
        match super::sign_in(target, context, cx) {
            Ok(()) => {
                self.state
                    .update(cx, |state, _| state.mark_entry_used(entry_id));
                self.close(window, cx);
            }
            Err(LaunchError::UnsupportedCharacter { field: "password" }) => {
                self.fail(PanelError::PasswordRefused, cx);
            }
            Err(_) => self.fail(PanelError::SignInFailed, cx),
        }
    }

    /// Opens the address of the selected entry: Option+Return, and the menu.
    fn open_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry_id) = self.vm.read(cx).selected().map(|hit| hit.entry_id.clone()) {
            self.open_website(&entry_id, window, cx);
        }
    }

    /// Locks as Lock all in the menu bar does, once this window's update is
    /// over: the panel closes, and a lock that has to wait shows why in the
    /// main window.
    fn lock_all(cx: &mut Context<Self>) {
        cx.defer(|cx| {
            menubar::lock_all(cx);
        });
    }

    /// Opens the selected web login's website, if its address is http or
    /// https, then closes the panel. Any other address is refused, and the
    /// line above the search says that the website did not open.
    fn open_website(&mut self, entry_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let url = entry_of(self.state.read(cx), entry_id).and_then(|entry| web_url(&entry.url));
        let Some(url) = url else {
            self.fail(PanelError::WebsiteFailed, cx);
            return;
        };
        cx.open_url(&url);
        self.state
            .update(cx, |state, _| state.mark_entry_used(entry_id));
        self.close(window, cx);
    }

    /// ⌘O: closes the panel and shows the selected entry in the main window,
    /// or just the main window when no vault is open. With `then`, the main
    /// window gets that action instead of the entry: a new entry, the
    /// settings. The one way of the panel that brings FerrisPass to the
    /// front, because the user asked, and that brings back a hidden app.
    pub(super) fn show_in_app(
        &mut self,
        then: Option<Box<dyn Action>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entry_id = then
            .is_none()
            .then(|| self.vm.read(cx).selected().map(|hit| hit.entry_id.clone()))
            .flatten();
        self.locked.wipe();
        super::remove_from_inside(window, cx);
        if let Some(entry_id) = entry_id {
            self.state.update(cx, |state, cx| {
                let listed = state
                    .vault_browser()
                    .is_some_and(|browser| browser.entries.iter().any(|e| e.id == entry_id));
                if !listed {
                    state.select_library(LibrarySelection::AllItems, cx);
                }
                state.select_entry(entry_id, cx);
            });
        }
        crate::app::show_main_window(cx);
        if let Some(action) = then
            && let Some(main) = crate::app::actions::main_window(cx)
        {
            let _ = main.update(cx, |_, window, cx| window.dispatch_action(action, cx));
        }
    }

    /// A row of the footer's menu: runs its command, as its keys would.
    pub(super) fn run_menu_command(
        &mut self,
        command: CommandId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_vm(cx, |vm| vm.set_menu_open(false));
        match command {
            CommandId::ENTRY_SAP_LOGIN | CommandId::ENTRY_OPEN_WEBSITE => {
                self.on_primary(&PanelPrimary, window, cx);
            }
            CommandId::ENTRY_COPY_PASSWORD => self.copy(Value::Password, cx),
            CommandId::ENTRY_COPY_USERNAME => self.copy(Value::User, cx),
            CommandId::ENTRY_COPY_CODE => self.copy(Value::Code, cx),
            CommandId::ENTRY_COPY_URL => self.copy(Value::Address, cx),
            CommandId::ENTRY_OPEN_URL => self.open_address(window, cx),
            CommandId::ENTRY_SHOW_IN_APP => self.show_in_app(None, window, cx),
            CommandId::APP_SETTINGS => self.show_in_app(Some(Box::new(OpenSettings)), window, cx),
            CommandId::APP_LOCK_ALL => Self::lock_all(cx),
            CommandId::PANEL_CLOSE => self.close(window, cx),
            _ => {}
        }
    }
}

/// The digits of a one-time code, without the space the display puts in. The
/// ring gets them to know that there is a code; masked, it shows none.
fn digits_of(otp: &OtpDisplay) -> Zeroizing<String> {
    Zeroizing::new(otp.code.chars().filter(|c| !c.is_whitespace()).collect())
}

/// Whether the entry has this value at all.
fn has_value(entry: &crate::domain::VaultEntry, what: Value) -> bool {
    match what {
        Value::Password => entry.has_password,
        Value::User => !entry.username.trim().is_empty(),
        Value::Code => entry.has_otp,
        Value::Address => !entry.url.trim().is_empty(),
    }
}

/// The entry with this id in the open vault, as the snapshot holds it.
fn entry_of(state: &AppState, entry_id: &str) -> Option<crate::domain::VaultEntry> {
    state
        .vault_browser()?
        .snapshot
        .find_entry(entry_id)
        .cloned()
}

/// Every click and scroll in the panel counts as activity. The listeners go
/// on the window, painted by an empty canvas, so nothing drawn above them
/// can keep a click from counting.
fn input_activity() -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        |_, _, window, _| {
            window.on_mouse_event(|_: &gpui::MouseDownEvent, phase, _, _| {
                if phase == gpui::DispatchPhase::Capture {
                    activity::touch(ActivitySource::Panel);
                }
            });
            window.on_mouse_event(|_: &gpui::ScrollWheelEvent, phase, _, _| {
                if phase == gpui::DispatchPhase::Capture {
                    activity::touch(ActivitySource::Panel);
                }
            });
        },
    )
    .absolute()
    .size_full()
}

/// The tile of a row: the id of an SAP system, or its glyph while no id is
/// known, the glyph of remote access, and the icon a web login has in the
/// vault, or its glyph.
fn tile(hit: &Hit) -> Tile {
    let tile = match &hit.kind {
        EntryKind::Sap(sap) => match &sap.sid {
            Some(sid) => Tile::monogram(sid),
            None => Tile::new(FpIcon::TypeSap),
        },
        EntryKind::Remote(_) => Tile::new(FpIcon::TypeRemote),
        EntryKind::Web(_) => Tile::website(hit.icon.clone()),
    };
    tile.production(hit.production)
}

/// The footer for `model`. Its menu button opens the footer's menu.
pub(super) fn footer(model: &FooterModel) -> PanelFooter {
    let mut footer = PanelFooter::new("panel-footer", |_, _, cx| super::toggle_menu(cx))
        .tone(model.tone.clone());
    if let Some((keys, words)) = &model.main {
        footer = footer.primary(Shortcut::from_keystroke(keys, words.clone()));
    }
    for command in &model.more {
        footer = footer.more(Shortcut::for_command(*command));
    }
    if let Some(note) = &model.note {
        footer = footer.sentence(note.clone());
    }
    if let Some(confirmed) = &model.confirmed {
        footer = footer.confirmed(confirmed.clone());
    }
    if let Some(refused) = &model.refused {
        footer = footer.refused(refused.clone());
    }
    footer
}

/// The row for `hit` at `index` of `count`. The selected row carries the
/// footer's sentence as its description. Its id is
/// `fp.panel.row.<index>`.
pub(super) fn row(
    hit: &Hit,
    index: usize,
    count: usize,
    selected: bool,
    description: &SharedString,
) -> Row {
    let mut row = Row::new(
        ("panel-row", index),
        index,
        count,
        hit.parts.clone(),
        tile(hit),
        // Vaults carry no kind yet: the same mark on every row says nothing.
        None,
    )
    .density(RowDensity::Panel48)
    .selected(selected)
    .accessibility_id(AccessibilityId::new("panel", "row", index));
    if let Some((tone, letters)) = &hit.chip {
        row = row.chip(Chip::new(*tone, letters.clone()));
    }
    if let Ok(number) = u8::try_from(index + 1)
        && number <= 9
    {
        row = row.shortcut_index(number);
    }
    if selected && !description.is_empty() {
        row = row.description(description.clone());
    }
    row
}

/// The search field over the results, under one node that carries the
/// footer's sentence while the list is empty and no row can.
pub(super) fn search_group(
    vm: &PanelVm,
    search: &Entity<InputState>,
    vault: &SharedString,
) -> SearchGroup {
    let description = footer(&vm.footer()).description_text();
    let hits: Vec<Hit> = vm.results().to_vec();
    let count = hits.len();
    let selected = vm.selection().index();
    let flashing = vm.flashing_row();
    let row_description = description.clone();
    let list = ResultList::new(
        "panel-results",
        tr!("a11y.results"),
        count,
        move |index, _, _| {
            row(
                &hits[index],
                index,
                count,
                selected == Some(index),
                &row_description,
            )
            .copied(flashing == Some(index))
        },
    )
    .selected(selected)
    .report_drawn(vm.drawn())
    .report_in_view(vm.in_view());
    let field = TextField::new(
        "panel-search",
        search,
        tr!("quick.header.searching_vault", vault = vault),
    )
    .ring_while_focused()
    .accessibility_id(AccessibilityId::new("panel", "search", 0));
    let group = SearchGroup::new("panel-search-group", tr!("a11y.search"), field, list);
    if count == 0 && !description.is_empty() {
        group.description(description)
    } else {
        group
    }
}

/// What a copy button does: copies the value it is for.
pub(super) type CopyHandler = Rc<dyn Fn(Value, &mut Window, &mut App)>;

/// The secret values of the previewed entry, read by its id for one frame.
pub(super) struct PreviewValues {
    pub(super) password: Option<Zeroizing<String>>,
    pub(super) otp: Option<OtpDisplay>,
}

/// Every element of the preview, before they are put in place: the title,
/// the user name with its copy button, the password as a secret field with
/// its own copy button, and the one-time code as a ring, or the countdown to
/// the next one, with a copy button.
pub(super) struct PreviewParts {
    pub(super) title: SharedString,
    pub(super) user: Option<(SharedString, IconButton)>,
    pub(super) password: Option<SecretField>,
    pub(super) code: Option<(CodeShown, IconButton)>,
}

/// What stands in the preview's place for the one-time code.
pub(super) enum CodeShown {
    /// The masked code and the time it has left.
    Ring(OtpRing),
    /// "New code in 3 s", while a copy waits for the next code.
    NextIn(SharedString),
}

/// The glyph of a copy button: a tick right after a copy.
fn copy_glyph(copied: CopyState) -> FpIcon {
    match copied {
        CopyState::Idle => FpIcon::Copy,
        CopyState::Flash | CopyState::Check => FpIcon::Check,
    }
}

/// Builds the preview of `model` with `values`. `assistive` says whether
/// VoiceOver runs; the secret field and the ring get it as it is. The
/// secret field is never revealed and the ring stays masked, so neither
/// puts its secret into the accessibility tree. `copied` says what each
/// copy button shows; `on_copy` copies.
pub(super) fn preview(
    model: &PreviewModel,
    values: PreviewValues,
    assistive: bool,
    copied: impl Fn(Value) -> CopyState,
    on_copy: CopyHandler,
) -> PreviewParts {
    let masked = true;
    #[cfg(test)]
    note_preview_flags(PreviewFlags {
        assistive,
        revealed: false,
        masked,
    });
    let copy = |what: Value| {
        let on_copy = on_copy.clone();
        move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| on_copy(what, window, cx)
    };
    let user = model.user.clone().map(|user| {
        let button = IconButton::new(
            "panel-preview-copy-user",
            copy_glyph(copied(Value::User)),
            tr!("action.copy_username.label"),
        )
        .on_click(copy(Value::User));
        (user, button)
    });
    let password = model.has_password.then(|| {
        let field = SecretField::new("panel-preview-password", tr!("quick.preview.password"))
            .assistive(assistive)
            .fill()
            .copied(copied(Value::Password))
            .on_copy(copy(Value::Password));
        match values.password {
            Some(password) => field.value(password),
            None => field,
        }
    });
    let code = values.otp.filter(|_| model.has_code).map(|otp| {
        let shown = if model.waits_for_code && one_time_code::about_to_end(&otp) {
            let seconds = one_time_code::countdown_seconds(otp.remaining);
            CodeShown::NextIn(tr!("quick.preview.code_next_in", seconds = seconds))
        } else {
            CodeShown::Ring(
                OtpRing::new("panel-preview-code", otp.remaining, otp.period)
                    .code(digits_of(&otp))
                    .masked(masked)
                    .assistive(assistive)
                    .size(OtpSize::Detail18),
            )
        };
        let button = IconButton::new(
            "panel-preview-copy-code",
            copy_glyph(copied(Value::Code)),
            tr!("action.copy_code.label"),
        )
        .on_click(copy(Value::Code));
        (shown, button)
    });
    PreviewParts {
        title: model.title.clone(),
        user,
        password,
        code,
    }
}

/// Puts the preview's parts in place, next to the list.
fn assemble_preview(parts: PreviewParts, primary: Hsla, secondary: Hsla, rule: Hsla) -> Div {
    let PreviewParts {
        title,
        user,
        password,
        code,
    } = parts;
    // The label with the key that copies the value: "Password · ⇧⌘C". The
    // key comes from the command table, so it is always the one that works.
    let label = |text: SharedString, what: Value| {
        let keys = Shortcut::for_command(what.command()).keys_text();
        div()
            .whitespace_nowrap()
            .text_style(TextStyle::Callout)
            .text_color(secondary)
            .child(SharedString::from(format!("{text} \u{b7} {keys}")))
    };
    let field = |label: Div, value: Div| div().flex().flex_col().child(label).child(value);
    let line = || {
        div()
            .flex()
            .items_center()
            .gap(u(dimension::SPACE_8))
            .min_h(u(dimension::HEIGHT_CONTROL))
    };
    let heading = div()
        .debug_selector(|| "fp-preview-title".into())
        .overflow_hidden()
        .whitespace_nowrap()
        .text_style(TextStyle::Headline)
        .text_color(primary)
        .text_ellipsis()
        .child(title);
    div()
        .w(u(PREVIEW_WIDTH))
        .flex_none()
        .flex()
        .flex_col()
        .gap(u(dimension::SPACE_12))
        .pl(u(dimension::SPACE_12))
        .border_l_1()
        .border_color(rule)
        .child(heading)
        .children(user.map(|(user, button)| {
            field(
                label(tr!("quick.preview.user"), Value::User),
                line()
                    .child(
                        div()
                            .debug_selector(|| "fp-preview-user".into())
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis_middle()
                            .text_style(TextStyle::Body)
                            .text_color(primary)
                            .child(user),
                    )
                    .child(
                        div()
                            .debug_selector(|| "fp-preview-copy-user".into())
                            .child(button),
                    ),
            )
        }))
        .children(password.map(|secret| {
            field(
                label(tr!("quick.preview.password"), Value::Password),
                // The value is a button with room around its dots; without
                // that room they line up with the user name above.
                line().child(
                    div()
                        .debug_selector(|| "fp-preview-password".into())
                        .flex()
                        .flex_1()
                        .min_w(px(0.))
                        .ml(-u(dimension::SPACE_6))
                        .child(secret),
                ),
            )
        }))
        .children(code.map(|(shown, button)| {
            let shown = match shown {
                CodeShown::Ring(ring) => ring.into_any_element(),
                CodeShown::NextIn(text) => div()
                    .debug_selector(|| "fp-preview-code-next".into())
                    .whitespace_nowrap()
                    .text_style(TextStyle::Body)
                    .text_color(primary)
                    .child(text)
                    .into_any_element(),
            };
            field(
                label(tr!("quick.preview.code"), Value::Code),
                line()
                    .child(div().flex().flex_1().min_w(px(0.)).child(shown))
                    .child(
                        div()
                            .debug_selector(|| "fp-preview-copy-code".into())
                            .child(button),
                    ),
            )
        }))
}

/// What a search without a match shows: the sentence that names the vault,
/// the button that unlocks other vaults in the main window, only while
/// another vault is unlocked besides the open one, and the button for a new
/// entry with its keys.
pub(super) struct NoMatchParts {
    pub(super) text: SharedString,
    pub(super) unlock: Option<Button>,
    pub(super) new_entry: Button,
}

pub(super) fn no_match(vm: &PanelVm, vault: &SharedString) -> NoMatchParts {
    NoMatchParts {
        text: tr!("quick.no_match.text", vault = vault),
        unlock: (vm.parked_vaults() > 0)
            .then(|| Button::secondary("panel-no-match-unlock", tr!("quick.no_match.unlock"))),
        new_entry: Button::secondary("panel-no-match-new", tr!("quick.no_match.new_entry"))
            .shortcut(NEW_ENTRY_KEYS),
    }
}

/// What the panel shows for a vault without an entry: the sentence that
/// names the vault, and the button for a new entry.
pub(super) fn nothing_saved(vault: &SharedString) -> NoMatchParts {
    NoMatchParts {
        text: tr!("quick.empty.text", vault = vault),
        unlock: None,
        new_entry: Button::secondary("panel-empty-new", tr!("quick.no_match.new_entry"))
            .shortcut(NEW_ENTRY_KEYS),
    }
}

/// The line above the search that says what failed: an alert, in carmine.
/// Its text is one of the panel's fixed sentences and names no entry.
pub(super) fn error_line(error: PanelError) -> Stateful<Div> {
    let text = error.text();
    div()
        .id("panel-error")
        .debug_selector(|| "fp-panel-error".into())
        .role(Role::Alert)
        .aria_label(text.clone())
        .text_style(TextStyle::Callout)
        .child(text)
}

/// A row of the footer's menu: the command's keys and its word, both from
/// the command table. Signing in and opening the website have no keys there,
/// because Return runs them as the main action: their row shows Return's.
pub(super) fn menu_row(command: CommandId) -> Shortcut {
    let pair = Shortcut::for_command(command);
    if !pair.keys_text().is_empty() {
        return pair;
    }
    let keys = registry::command(CommandId::ENTRY_PRIMARY)
        .and_then(|spec| spec.keys.first().copied())
        .unwrap_or_default();
    Shortcut::from_keystroke(keys, pair.label().clone())
}

/// The footer's menu: a GPUI Kit popover over the end of the footer, with
/// one row per command. Focus stays where it is, in the search field or the
/// locked panel's field.
fn footer_menu(
    commands: Vec<CommandId>,
    open: bool,
    focus: &FocusHandle,
    view: WeakEntity<PanelView>,
    vm: Entity<PanelVm>,
    hover: Hsla,
) -> Popover {
    Popover::new("panel-menu")
        .anchor(Anchor::BottomRight)
        .trigger(MenuAnchor { open })
        .open(open)
        .track_focus(focus)
        .on_open_change(move |open, _, cx| {
            let open = *open;
            vm.update(cx, |vm, cx| {
                vm.set_menu_open(open);
                cx.notify();
            });
        })
        .content(move |_, _, _| {
            div()
                .debug_selector(|| "fp-panel-menu".into())
                .flex()
                .flex_col()
                .gap(u(dimension::SPACE_2))
                .children(commands.iter().enumerate().map(|(index, command)| {
                    let command = *command;
                    let view = view.clone();
                    let pair = menu_row(command);
                    div()
                        .id(("panel-menu-row", index))
                        .debug_selector(move || format!("fp-panel-menu-row-{index}"))
                        .role(Role::MenuItem)
                        .aria_label(pair.label().clone())
                        .px(u(dimension::SPACE_8))
                        .py(u(dimension::SPACE_4))
                        .rounded(px(dimension::RADIUS_SM))
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .on_click(move |_, window, cx| {
                            let _ = view.update(cx, |view, cx| {
                                view.run_menu_command(command, window, cx);
                            });
                        })
                        .child(pair)
                }))
        })
}

impl PanelView {
    /// The open panel: `group`, the search over the list, then a search
    /// without a match, and the preview next to them.
    fn render_open(
        &mut self,
        group: SearchGroup,
        vault: &SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.ds().colors;
        let (missing, shown) = {
            let vm = self.vm.read(cx);
            let missing = if vm.no_match() {
                Some(no_match(vm, vault))
            } else {
                vm.nothing_saved().then(|| nothing_saved(vault))
            };
            (missing, vm.preview())
        };
        let missing = missing.map(|parts| {
            let NoMatchParts {
                text,
                unlock,
                new_entry,
            } = parts;
            let unlock = unlock.map(|button| {
                button.on_click(cx.listener(|view, _, window, cx| {
                    view.show_in_app(None, window, cx);
                }))
            });
            let new_entry = new_entry.on_click(cx.listener(|view, _, window, cx| {
                view.show_in_app(Some(Box::new(NewEntry)), window, cx);
            }));
            div()
                .debug_selector(|| "fp-panel-missing".into())
                .flex()
                .flex_col()
                .gap(u(dimension::SPACE_8))
                .child(
                    div()
                        .text_style(TextStyle::Body)
                        .text_color(colors.text_secondary.hsla)
                        .child(text),
                )
                .child(
                    div()
                        .flex()
                        .gap(u(dimension::SPACE_8))
                        .children(unlock)
                        .child(new_entry),
                )
        });
        let list = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            // As far from the field as the first row, past the thread.
            .gap(u(dimension::SPACE_12))
            .child(group)
            .children(missing);
        let Some(model) = shown else {
            return list.into_any_element();
        };
        let values = {
            let now = one_time_code::now(cx);
            let state = self.state.read(cx);
            PreviewValues {
                password: model
                    .has_password
                    .then(|| state.password_for_entry(&model.entry_id))
                    .flatten(),
                otp: model
                    .has_code
                    .then(|| state.totp_for_entry(&model.entry_id, now))
                    .flatten(),
            }
        };
        let view = cx.entity().downgrade();
        let entry_id = model.entry_id.clone();
        let on_copy: CopyHandler = Rc::new(move |what, _, cx| {
            let _ = view.update(cx, |view, cx| {
                view.copy_entry(&entry_id, what, cx);
            });
        });
        let parts = preview(
            &model,
            values,
            self.assistive,
            |what| self.copied_state(&model.entry_id, what),
            on_copy,
        );
        div()
            .flex()
            .size_full()
            .gap(u(dimension::SPACE_12))
            .child(list)
            .child(assemble_preview(
                parts,
                colors.text_primary.hsla,
                colors.text_secondary.hsla,
                colors.border_separator.hsla,
            ))
            .into_any_element()
    }
}

/// Use the same keycap spelling as the footer. The global shortcut uses
/// physical key names and '+' where GPUI expects a key and '-' separators.
fn overflow_hint_text() -> SharedString {
    let keys = crate::app::services::hotkeys::QUICK_ACCESS_HOTKEY
        .split('+')
        .map(|part| match part {
            "super" => "cmd",
            key => key.strip_prefix("Key").unwrap_or(key),
        })
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    let shortcut = Shortcut::from_keystroke(&keys, tr!("action.quick_access.label")).keys_text();
    tr!("menubar.notch.maybe_hidden", shortcut = shortcut)
}

fn hint_line(hint: Hint, painted: Rc<std::cell::Cell<bool>>) -> Div {
    let text = match hint {
        Hint::MenuBarOverflow => overflow_hint_text(),
    };
    let line = div()
        .relative()
        .flex_none()
        .text_style(TextStyle::Callout)
        .child(text.clone());
    #[cfg(test)]
    let (role, node) = crate::ui::ds::components::probe::node_of(&line);
    // Opening a window can fail. Building its element tree alone does not
    // mean the person saw the hint. Wait for the line's own paint pass.
    line.child(
        gpui::canvas(
            |_, _, _| {},
            move |bounds, _, _, cx| {
                if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
                    return;
                }
                #[cfg(test)]
                {
                    if !painted.get() {
                        super::tests::check_before_first_paint(cx);
                    }
                    super::tests::record_hint(text, role, node.live().is_some());
                }
                if !painted.replace(true) {
                    cx.defer(crate::app::services::menubar::note_notch_hint_shown);
                }
            },
        )
        .absolute()
        .size_full(),
    )
}

impl Render for PanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.ds().colors;
        let open = self.vm.read(cx).vault_name().cloned();
        let (body, footer): (AnyElement, PanelFooter) = match open {
            Some(vault) => {
                let (group, footer) = {
                    let vm = self.vm.read(cx);
                    (search_group(vm, &self.search, &vault), footer(&vm.footer()))
                };
                let group = group.thread(self.thread(cx));
                (self.render_open(group, &vault, cx), footer)
            }
            None => self.render_locked(cx),
        };
        let (error, menu_open, commands) = {
            let vm = self.vm.read(cx);
            (vm.error(), vm.menu_open(), vm.menu())
        };
        let keyboard = if self.is_locked(cx) {
            self.focus.clone()
        } else {
            self.search.read(cx).focus_handle(cx)
        };
        let menu = footer_menu(
            commands,
            menu_open,
            &keyboard,
            cx.entity().downgrade(),
            self.vm.clone(),
            colors.bg_selected_unfocused.hsla,
        );
        div()
            .id("panel")
            .role(Role::Dialog)
            .aria_label(tr!("a11y.quick_access"))
            .key_context(PANEL_CONTEXT)
            .capture_action(cx.listener(Self::on_field_copy))
            .capture_action(cx.listener(Self::on_field_cut))
            .on_action(cx.listener(Self::on_close))
            .on_action(cx.listener(Self::on_move_up))
            .on_action(cx.listener(Self::on_move_down))
            .on_action(cx.listener(Self::on_select))
            .on_action(cx.listener(Self::on_primary))
            .on_action(cx.listener(Self::on_copy_password))
            .on_action(cx.listener(Self::on_copy_username))
            .on_action(cx.listener(Self::on_copy_code))
            .on_action(cx.listener(Self::on_copy_address))
            .on_action(cx.listener(Self::on_open_address))
            .on_action(cx.listener(Self::on_show_in_app))
            .on_action(cx.listener(Self::on_lock_all))
            .on_action(cx.listener(Self::on_settings))
            .on_action(cx.listener(Self::on_new_entry))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .gap(u(dimension::SPACE_8))
            .p(u(dimension::SPACE_12))
            .rounded(px(dimension::RADIUS_LG))
            .bg(colors.bg_surface.hsla)
            .child(input_activity())
            .children(self.vm.read(cx).hint.map(|hint| {
                hint_line(hint, self.hint_painted.clone()).text_color(colors.text_secondary.hsla)
            }))
            .children(
                error.map(|error| error_line(error).text_color(colors.status_danger_text.hsla)),
            )
            .child(div().flex_1().min_h(px(0.)).flex().flex_col().child(body))
            .child(footer.menu_open(menu_open))
            .child(
                div()
                    .absolute()
                    .right(u(dimension::SPACE_12))
                    .bottom(u(dimension::SPACE_12))
                    .child(menu),
            )
    }
}

/// Where the footer's menu hangs: an empty spot at the end of the footer,
/// under the footer's menu button, which opens the menu through
/// `toggle_menu`.
#[derive(IntoElement)]
struct MenuAnchor {
    open: bool,
}

impl gpui_base::Selectable for MenuAnchor {
    fn selected(mut self, selected: bool) -> Self {
        self.open = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.open
    }
}

impl RenderOnce for MenuAnchor {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div().size_0()
    }
}

/// What the copy button of the last copy shows, for the tests.
#[cfg(test)]
impl PanelView {
    pub(super) fn copied_for_test(&self) -> Option<CopyState> {
        self.copied.as_ref().map(|(_, _, state)| *state)
    }
}

/// The flags the preview last handed the secret field and the ring, for
/// the tests.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PreviewFlags {
    pub(super) assistive: bool,
    pub(super) revealed: bool,
    pub(super) masked: bool,
}

#[cfg(test)]
thread_local! {
    static PREVIEW_FLAGS: std::cell::Cell<Option<PreviewFlags>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn note_preview_flags(flags: PreviewFlags) {
    PREVIEW_FLAGS.set(Some(flags));
}

/// The flags of the preview built last on this thread, and forgets them.
#[cfg(test)]
pub(super) fn preview_flags() -> Option<PreviewFlags> {
    PREVIEW_FLAGS.take()
}

/// The row of each result, as the list draws it, for the tests.
#[cfg(test)]
pub(super) fn rows_of(vm: &PanelVm) -> Vec<Row> {
    let description = footer(&vm.footer()).description_text();
    let count = vm.results().len();
    vm.results()
        .iter()
        .enumerate()
        .map(|(index, hit)| {
            row(
                hit,
                index,
                count,
                vm.selection().index() == Some(index),
                &description,
            )
        })
        .collect()
}
