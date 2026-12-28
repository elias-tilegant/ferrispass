//! The panel's root view: the search line over the results with the preview
//! beside them, and the bar that says what Return does. While no vault is
//! open it is the locked panel of `locked.rs`. What it draws is built in
//! `parts.rs`; here is what a key and a click do.
//!
//! The preview shows the selected entry from the first row on: its title,
//! what it is, its vault, and a card for each value, which copies it with a
//! click, through the clipboard service. A copy leaves the panel open. The
//! panel never shows a password or a one-time code, and the cards never get
//! one: the password is read by the entry's id when it is copied or handed to
//! SAP GUI, and of the code only the time it has left reaches the card.
//!
//! Every command on an entry passes `PanelVm::press` first, whichever way it
//! came: Return, a key, a row of the action list or a click. A press that
//! comes too early is dropped, and the bar says to press again; for a copy it
//! says that nothing was copied, where it would have confirmed it. Before a
//! production system the bar asks, and the same press again is the answer.
//! `question_painted` tells the model that the question is on the screen, in
//! the paint pass; until then nothing answers it. In its last five seconds a
//! one-time code is not copied: the panel says when the next one starts, asks
//! the model once more (`PanelVm::may_run`) and copies that (`copy_code`),
//! unless something else is copied before, in the panel or anywhere else.
//!
//! Cmd+K and the button "Actions" open the action list, the command table's
//! commands for the selected row, each with its keys. While it is open the
//! arrows and Return are its own, and the bar says what Return does then. A
//! row that may not run yet, or that asks first, leaves the list open, so that
//! the next press means the same row. A row means the entry it was drawn for
//! and runs for no other. A press outside the list closes it and does nothing
//! else: the results take no click then, and neither do the buttons of the
//! bar. The list stands in the place of the preview's cards, so that press
//! copies nothing.
//!
//! One press does one thing. A held key sends its press again and again:
//! Return in the list would go on to the entry's main action, Escape would
//! close layer after layer, and a question would answer itself. So after
//! Return or Escape the same key counts again only once it has been let go
//! (`is_held_down`), and a repeat of any key that copies does nothing, by the
//! word of macOS (`platform::key_repeat`). A press of the mouse that began
//! while the action list was open does nothing more once the list is gone,
//! though its double click ends on the card in its place. A click counts from
//! when the button or the key went down, and VoiceOver's press, for which
//! neither does, from when it comes (`ui::windows::press`).
//!
//! A search without a match names the vault, has a row for each other vault
//! that is unlocked, and offers a new entry. The arrows and Return work on
//! those rows as on results. One shows its vault with the same search, here and
//! in the main window, as the vault menu does (`search_on`). While the main
//! window has an entry that is not saved yet, that would throw it away, so the
//! page says so instead and leads there. Nobody is asked in a window they do
//! not see. The name of a folder that is being written there needs no answer
//! and is kept. What failed stands in the bar until the next key, and VoiceOver
//! reads it out.
//!
//! The keyboard stays in the search field and comes back to it after a click,
//! with the keys that move the selection or open the action list, and when the
//! button that had it is gone. Tab takes it to a card or to a button of the
//! bar, where it stays: Return presses that one then, also the second time,
//! and the bar promises no other action. Cmd+C, which the GPUI Kit input
//! binds to its own Copy, and Cmd+1 to Cmd+9 and Cmd+W, which an app-wide
//! binding would take, are bound in the context `Panel > Input`; so are ↑
//! and ↓, which reach the panel either way, because the Kit's single-line
//! input has no handler for them. The others go through `Panel`
//! (`app::actions::bind_panel_keys` says why).
//!
//! Cmd+C means two things. With text selected in the search field it copies
//! that text, and the field does so itself, as in any other app: an ordinary
//! copy that no rule here is about, since the text is what the user typed.
//! The preview shows Cmd+C next to the user name all the time, so the bar
//! says that it was the text. With nothing selected it copies the user name.
//! The field's own Copy and Cut, which the menus send, are caught at the root
//! before the field sees them: Copy goes by the same two meanings, Cut does
//! nothing. In the locked panel all of them do nothing, so what is typed there
//! never gets out.
//!
//! Every key and click in the window counts as activity for the auto-lock,
//! in `PanelView::new` and `input_activity`, and nowhere else.

use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    Action, AnyElement, App, AppContext as _, ClickEvent, Context, ElementId, Entity, FocusHandle,
    Focusable as _, InteractiveElement as _, IntoElement, KeyUpEvent, MouseDownEvent,
    ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Task, Text, WeakEntity, Window, div, px,
};
use gpui_component::input::{Copy as FieldCopy, Cut as FieldCut, InputEvent, InputState};
use zeroize::Zeroizing;

use crate::app::AppState;
use crate::app::actions::{
    ClosePanel, GeneratePassword, NewEntry, PANEL_ACTIONS_KEYS, PANEL_CONTEXT, PanelActions,
    PanelCopyAddress, PanelCopyCode, PanelCopyPassword, PanelCopyUsername, PanelGeneratePassword,
    PanelLockAll, PanelMoveDown, PanelMoveUp, PanelNewEntry, PanelOpenAddress, PanelPrimary,
    PanelSelect, PanelSettings, PanelShowInApp,
};
use crate::app::kinds::{KEY_CVV, KEY_NUMBER, KEY_PIN, KEY_SSID};
use crate::app::registry::{self, CommandId};
use crate::app::services::activity::{self, ActivitySource};
use crate::app::services::clipboard::ClipboardService;
use crate::app::services::copy_clock::{CopyClock, CopyShown};
use crate::app::services::menubar;
use crate::app::services::one_time_code::{self, Copying, Waiting};
use crate::app::services::settings::SettingsStore;
use crate::app::unlock::touch_id;
use crate::launch;
use crate::platform::key_repeat;
use crate::tr;
use crate::ui::AppShell;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::{
    ActionKey, ActionList, Actions, BarNotice, BarStatus, CopyState, CopyThread,
};
use crate::ui::ds::motion;
use crate::ui::vm::panel::{
    BarModel, BarNote, PanelError, PanelVm, Press, PressedBy, Value, web_url,
};

use super::super::press::{Began, Presses};
use super::super::{hud, settings, start};
use super::SignedIn;
use super::locked::Locked;
use super::parts::{
    CodeTime, CopyHandler, action_bar, assemble_preview, missing, page_with_rows, preview,
    search_group, vault_rows,
};

/// How often the one-time code ring is drawn again while it shows.
const OTP_TICK: Duration = Duration::from_millis(1000 / motion::TIMER_OTP_HZ as u64);

/// How long macOS may take to make a new panel the key window. It took at
/// most 50 ms when measured.
pub(super) const KEY_WAIT: Duration = Duration::from_secs(1);

/// The longest pause between two repeats of a held key that macOS can be set
/// to is 1.8 seconds. The same key after a longer one is a new press, also
/// when the panel never heard that the last one ended: the Touch ID dialog
/// can take the keyboard in between.
const REPEAT_GAP: Duration = Duration::from_secs(2);

/// A key that does one thing for each press, however long it is held.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HeldKey {
    Return,
    Escape,
}

impl HeldKey {
    /// The key's name in a GPUI key event.
    fn name(self) -> &'static str {
        match self {
            Self::Return => "enter",
            Self::Escape => "escape",
        }
    }
}

/// What the main window shows when the panel hands over to it.
pub(super) enum InApp {
    /// The selected entry.
    Entry,
    /// Whatever it had.
    AsItIs,
    /// What this action opens, such as a new entry or the settings.
    Opening(Box<dyn Action>),
}

/// The action list was open when a press began ([`Presses`]).
#[derive(Clone, Copy)]
struct ListWasOpen;

/// A key on an element of the panel is Return for the model, whichever of the
/// two it was. VoiceOver presses like the mouse: Return would press something
/// else.
fn pressed_by(began: Began<ListWasOpen>) -> PressedBy {
    if began.by_key {
        PressedBy::Return
    } else {
        PressedBy::Click
    }
}

/// The panel's root view.
pub struct PanelView {
    pub(super) vm: Entity<PanelVm>,
    pub(super) state: Entity<AppState>,
    pub(super) search: Entity<InputState>,
    /// Whether the main window has an entry that is not saved yet, as it was
    /// when anything here changed last. `render` must not ask: a view that is
    /// read while a window draws counts as part of that window from then on,
    /// and the main window would take its focus and its waiting requests here.
    entry_waits: bool,
    /// The locked panel's field. It has the keyboard while no vault is open
    /// and the search field is not shown.
    pub(super) focus: FocusHandle,
    /// What the locked panel holds; empty once a vault is open.
    pub(super) locked: Locked,
    /// The guidance for this opening stays until something else takes its
    /// place. Only its first paint should schedule a settings update.
    hint_painted: Rc<std::cell::Cell<bool>>,
    /// Return or Escape while it is held down, and when it last sent a press.
    held_down: Option<(HeldKey, Instant)>,
    /// How the last press of a key and the last one of the mouse began.
    presses: Presses<ListWasOpen>,
    /// Whether the keyboard is where the locked panel wants it, or the open
    /// one.
    locked_focus: bool,
    /// The entry and the value the last copy took, and what its card shows
    /// for it now.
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

impl PanelView {
    pub(super) fn new(
        vm: Entity<PanelVm>,
        state: Entity<AppState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = vm.read(cx).query().to_string();
        let invites = invites(vm.read(cx));
        let search = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder(invites);
            input.set_value(query, window, cx);
            input
        });
        let search_focus = search.read(cx).focus_handle(cx);
        let focus = cx.focus_handle();
        let this_window = window.window_handle();
        let keyed_vm = vm.clone();
        let this = cx.weak_entity();
        let clock = cx.new(CopyClock::new);
        let subscriptions = vec![
            // The locked panel shows nothing of a copy.
            cx.observe(&clock, |view, _, cx| {
                if !view.is_locked(cx) {
                    cx.notify();
                }
            }),
            // "Clear now" goes when the copy ends, also while it has the
            // keyboard, and then the panel would hear no key at all.
            cx.on_focus_lost(window, |view, window, cx| view.keep_focus(window, cx)),
            cx.on_focus(&search_focus, window, |view, _, cx| {
                view.vm.update(cx, |vm, cx| {
                    if vm.keyboard_left_the_card() {
                        cx.notify();
                    }
                });
            }),
            cx.subscribe_in(&search, window, Self::on_search_event),
            // The keyboard stays where it is, or a sync would take it from a
            // card just before Return, which then means the main action.
            cx.observe_in(&vm, window, |view, _, window, cx| {
                view.follow_the_lock(window, cx);
                view.follow_the_vault(window, cx);
                view.entry_waits = view.an_entry_waits(cx);
                view.sync_otp_tick(cx);
                cx.notify();
            }),
            cx.observe_in(&state, window, |view, _, window, cx| {
                view.locked_state_changed(window, cx);
            }),
            // Taking the keyboard begins the locked panel's buffer. A click
            // into another app takes it away: the panel closes, as it does
            // on Escape, unless the Touch ID dialog took it (`locked.rs`).
            cx.observe_window_activation(window, |view, window, cx| {
                let active = window.is_window_active();
                if active {
                    view._key_check = None;
                }
                view.on_activation(active, window, cx);
            }),
            // Every key press in this window, typed text and shortcuts alike,
            // before key bindings and the text field see it. It also takes
            // away what the bar says about what failed, and any other key
            // ends the press of one that is held. A repeat of the key that
            // failed does not: nobody has read it by then.
            cx.intercept_keystrokes(move |event, window, cx| {
                if window.window_handle() == this_window {
                    activity::touch(ActivitySource::Panel);
                    if key_repeat::is_a_repeat() {
                        return;
                    }
                    let now = cx.background_executor().now();
                    let _ = this.update(cx, |view, _| {
                        view.presses.key_down(now);
                        view.held_down
                            .take_if(|(held, _)| held.name() != event.keystroke.key);
                    });
                    // Tab goes on to something else that Return would press.
                    let leaves = event.keystroke.key == "tab";
                    keyed_vm.update(cx, |vm, cx| {
                        let failed = vm.clear_error();
                        if (leaves && vm.answer_no()) || failed {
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
            entry_waits: false,
            focus,
            locked: Locked::default(),
            hint_painted: Rc::default(),
            held_down: None,
            presses: Presses::default(),
            locked_focus: false,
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
        view.locked_focus = view.is_locked(cx);
        view.keep_focus(window, cx);
        view.sync_otp_tick(cx);
        view.close_unless_key(window, cx);
        // Not at once: the main window may be what opens the panel, and cannot
        // be asked before it is done.
        cx.defer_in(window, |view, _, cx| {
            view.entry_waits = view.an_entry_waits(cx);
            cx.notify();
        });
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

    /// The time of the one-time code of `entry_id`, without the code, which
    /// goes no further than here. `None` when the entry has none, or one
    /// whose secret nobody can read.
    fn code_time(&self, entry_id: &str, cx: &mut Context<Self>) -> Option<CodeTime> {
        let now = one_time_code::now(cx);
        let otp = self.state.read(cx).totp_for_entry(entry_id, now)?;
        Some(CodeTime::of(&otp))
    }

    /// Draws the panel again ten times a second while the preview shows the
    /// time of a one-time code, and not at all otherwise. The open action list
    /// stands in the place of its card.
    fn sync_otp_tick(&mut self, cx: &mut Context<Self>) {
        let vm = self.vm.read(cx);
        let cards = vm.preview().filter(|_| vm.actions().is_none());
        let coded = cards.filter(|shown| shown.has_code);
        let shows_code = coded.is_some_and(|shown| self.code_time(&shown.entry_id, cx).is_some());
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

    /// The panel locked or a vault opened: the keyboard goes to the field
    /// that is there now.
    fn follow_the_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let locked = self.vm.read(cx).vault_name().is_none();
        if locked != self.locked_focus {
            self.locked_focus = locked;
            self.keep_focus(window, cx);
        }
    }

    /// The search field says which vault it searches.
    fn follow_the_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let invites = invites(self.vm.read(cx));
        if *self.search.read(cx).presentation().placeholder() != invites {
            self.search
                .update(cx, |input, cx| input.set_placeholder(invites, window, cx));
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

    /// The same for the keys that move the selection and open the action list:
    /// Return is for the row they go to. The locked panel has no rows.
    fn back_to_the_search(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_locked(cx) {
            self.keep_focus(window, cx);
        }
    }

    /// Whether the keyboard is on a card or on a button, where Tab took it.
    /// Return presses that one then.
    fn is_on_a_button(&self, window: &Window, cx: &App) -> bool {
        let field = if self.is_locked(cx) {
            self.focus.clone()
        } else {
            self.search.read(cx).focus_handle(cx)
        };
        !field.is_focused(window) && window.focused(cx).is_some()
    }

    /// Whether `key` is only being held down, so that this is no new press of
    /// it. The panel hears when either key is let go, and macOS says of the
    /// event itself whether it is a repeat: either is enough. The first one
    /// also holds for a key that was held before the panel was there.
    fn is_held_down(&mut self, key: HeldKey, cx: &App) -> bool {
        let now = cx.background_executor().now();
        let held = self.held_down.is_some_and(|(held, last)| {
            held == key && now.saturating_duration_since(last) < REPEAT_GAP
        });
        self.held_down = Some((key, now));
        held || key_repeat::is_a_repeat()
    }

    /// The next press of Return or Escape counts, whether or not the end of
    /// the last one was heard.
    pub(super) fn press_is_over(&mut self) {
        self.held_down = None;
    }

    /// A key was let go. The next press of it counts again.
    fn on_key_up(&mut self, event: &KeyUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.held_down
            .take_if(|(held, _)| held.name() == event.keystroke.key);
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

    /// Says in the bar what failed, until the next key. The tick of an
    /// earlier copy goes with its confirmation.
    fn fail(&mut self, error: PanelError, cx: &mut Context<Self>) {
        self.copied = None;
        self._copy_flash = None;
        self.update_vm(cx, |vm| {
            vm.flash(None);
            vm.fail(error);
        });
    }

    /// One press of Escape takes away one layer, the one on top: the question,
    /// a wait for the next one-time code, the action list, the text of the
    /// search, the panel. After a copy the text is no layer: the panel closes
    /// and keeps it, as with Cmd+W. Holding it takes away no more than that.
    /// Cmd+W closes the panel at once. Neither does anything else.
    fn on_close(&mut self, action: &ClosePanel, window: &mut Window, cx: &mut Context<Self>) {
        if action.clear_search_first && self.is_held_down(HeldKey::Escape, cx) {
            return;
        }
        if action.clear_search_first && self.vm.read(cx).asks() {
            self.update_vm(cx, |vm| {
                vm.answer_no();
            });
            return;
        }
        if action.clear_search_first && self.vm.read(cx).waiting_code().is_some() {
            self._code_wait = None;
            self.update_vm(cx, PanelVm::cancel_waiting_code);
            return;
        }
        if action.clear_search_first && self.close_actions(cx) {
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
        if action.clear_search_first && self.vm.read(cx).escape_empties_the_search() {
            self.search
                .update(cx, |input, cx| input.set_value("", window, cx));
            let state = self.state.clone();
            self.vm.update(cx, |vm, cx| {
                vm.set_query("", state.read(cx));
                cx.notify();
            });
            self.keep_focus(window, cx);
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

    fn on_move_up(&mut self, _: &PanelMoveUp, window: &mut Window, cx: &mut Context<Self>) {
        self.update_vm(cx, |vm| vm.arrow(-1));
        self.back_to_the_search(window, cx);
    }

    fn on_move_down(&mut self, _: &PanelMoveDown, window: &mut Window, cx: &mut Context<Self>) {
        self.update_vm(cx, |vm| vm.arrow(1));
        self.back_to_the_search(window, cx);
    }

    fn on_select(&mut self, action: &PanelSelect, window: &mut Window, cx: &mut Context<Self>) {
        let number = action.number;
        self.update_vm(cx, |vm| vm.select_number(number));
        self.back_to_the_search(window, cx);
    }

    /// A click on the row at `index` of the results.
    pub(super) fn pick(&mut self, index: usize, cx: &mut Context<Self>) {
        self.update_vm(cx, |vm| vm.pick(index));
    }

    /// Cmd+K: opens the action list, or closes it.
    fn on_actions(&mut self, _: &PanelActions, window: &mut Window, cx: &mut Context<Self>) {
        self.update_vm(cx, PanelVm::toggle_actions);
        self.back_to_the_search(window, cx);
    }

    /// The button "Actions" does what Cmd+K does. With the list open, the
    /// press on it has closed the list already, as any press outside the
    /// list does, and the click that follows must not open it again.
    fn on_actions_click(
        &mut self,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.began(event, cx).over.is_none() {
            self.update_vm(cx, PanelVm::toggle_actions);
        }
        self.keep_focus(window, cx);
    }

    /// The button "Clear now" and the thread. The press that closes the open
    /// action list does no more than that here either.
    fn on_clear_click(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.began(event, cx).over.is_none() {
            self.clock.update(cx, |clock, cx| clock.clear_now(cx));
        }
        self.keep_focus(window, cx);
    }

    /// The mouse went down anywhere in the panel, before anything there hears
    /// of it.
    fn on_mouse_down(&mut self, event: &MouseDownEvent, cx: &App) {
        let open = self.vm.read(cx).actions().map(|_| ListWasOpen);
        self.presses
            .mouse_down(event, cx.background_executor().now(), open);
    }

    /// How the click `event` began.
    fn began(&self, event: &ClickEvent, cx: &App) -> Began<ListWasOpen> {
        self.presses.began(event, cx.background_executor().now())
    }

    /// The mouse went down outside the open action list.
    fn on_press_outside(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.close_actions(cx);
    }

    /// Closes the action list. Says whether it was open.
    fn close_actions(&self, cx: &mut Context<Self>) -> bool {
        self.vm.update(cx, |vm, cx| {
            let closed = vm.close_actions();
            if closed {
                cx.notify();
            }
            closed
        })
    }

    fn on_copy_password(
        &mut self,
        _: &PanelCopyPassword,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_by_key(Value::Password, window, cx);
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
        self.copy_by_key(Value::User, window, cx);
    }

    /// Whether the open panel's search field has the keyboard and text
    /// selected in it. The locked panel has no such field. Tab can take the
    /// keyboard to a button; the text stays selected then, but no Copy
    /// reaches the field.
    fn search_text_is_selected(&self, window: &Window, cx: &App) -> bool {
        let search = self.search.read(cx);
        !self.is_locked(cx) && search.is_copyable() && search.focus_handle(cx).is_focused(window)
    }

    fn on_copy_code(&mut self, _: &PanelCopyCode, window: &mut Window, cx: &mut Context<Self>) {
        self.copy_by_key(Value::Code, window, cx);
    }

    fn on_show_in_app(&mut self, _: &PanelShowInApp, window: &mut Window, cx: &mut Context<Self>) {
        self.show_in_app(InApp::Entry, window, cx);
    }

    fn on_copy_address(
        &mut self,
        _: &PanelCopyAddress,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_by_key(Value::Address, window, cx);
    }

    /// Option+Return opens the address of the selected entry. One the panel
    /// does not open is not offered, and the bar says so.
    fn on_open_address(
        &mut self,
        _: &PanelOpenAddress,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run(CommandId::ENTRY_OPEN_URL, PressedBy::Keys, window, cx);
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
        self.settings(window, cx);
    }

    fn settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        settings::open(None, cx);
        self.close(window, cx);
    }

    /// Cmd+N while a vault is open: the main window, with a new entry.
    fn on_new_entry(&mut self, _: &PanelNewEntry, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_locked(cx) {
            self.show_in_app(InApp::Opening(Box::new(NewEntry)), window, cx);
        }
    }

    /// Option+Cmd+G while a vault is open: the main window, with the
    /// generator in the form for a new entry.
    fn on_generate_password(
        &mut self,
        _: &PanelGeneratePassword,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_locked(cx) {
            self.show_in_app(InApp::Opening(Box::new(GeneratePassword)), window, cx);
        }
    }

    /// The search field's own Copy, from the Edit menu, the field's edit
    /// menu or `on_copy_username`. Selected text goes on to the field, which
    /// copies it the ordinary way, and the bar says so. That is a copy
    /// like any other, so it ends a wait for the next one-time code. Without
    /// any, where the field would do nothing, Copy means what Cmd+C means.
    /// Caught on the way down, because the field keeps the action to itself.
    fn on_field_copy(&mut self, _: &FieldCopy, window: &mut Window, cx: &mut Context<Self>) {
        if self.search_text_is_selected(window, cx) {
            self.copied = None;
            self._copy_flash = None;
            self.update_vm(cx, |vm| {
                vm.flash(None);
                vm.note(BarNote::CopiedText);
            });
            return;
        }
        cx.stop_propagation();
        self.copy_by_key(Value::User, window, cx);
    }

    /// The search field's own Cut does nothing in the panel: the only text
    /// that goes from here to the pasteboard past the clipboard service is
    /// the one Cmd+C was pressed for.
    fn on_field_cut(&mut self, _: &FieldCut, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
    }

    /// The search goes on in the vault at `path`, which the main window shows
    /// from now on as well. A vault that was locked meanwhile is no row any
    /// more, and nothing happens.
    fn search_on(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        // Nobody could have written anything there while the panel has the
        // keyboard, but it is not for the panel to throw it away.
        if self.an_entry_waits(cx) {
            self.entry_waits = true;
            cx.notify();
            return;
        }
        if !AppShell::keeps_what_is_written(cx) {
            self.show_in_app(InApp::AsItIs, window, cx);
            return;
        }
        let state = self.state.clone();
        if !state.update(cx, |state, cx| state.switch_to_unlocked(path, cx)) {
            return;
        }
        self.copied = None;
        self._copy_flash = None;
        self._code_wait = None;
        // Before the panel hears that the vault is another one, which closes it
        // otherwise.
        self.vm.update(cx, |vm, cx| {
            vm.go_on_in_the_vault_that_is_shown(state.read(cx));
            cx.notify();
        });
        self.keep_focus(window, cx);
    }

    /// Whether the main window has an entry that is not saved yet. Not for
    /// `render`, see [`Self::entry_waits`].
    fn an_entry_waits(&self, cx: &App) -> bool {
        self.state.read(cx).has_open_editor(cx)
    }

    /// Return on the row of another vault.
    fn return_on_a_vault(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let under_way = touch_id::unlock_under_way(self.state.read(cx));
        // The page has no rows then.
        if self.entry_waits {
            return;
        }
        if self.vm.read(cx).may_go_on(under_way, now) {
            self.search_on(path, window, cx);
        } else {
            self.refuse(BarNote::PressAgain, cx);
        }
    }

    /// A click on the row that was drawn for the vault at `path`. The second
    /// half of a double click comes too early for the row that is there by
    /// then, and a press beside the open action list only closes that.
    fn click_vault(
        &mut self,
        path: &Path,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let began = self.began(event, cx);
        let under_way = touch_id::unlock_under_way(self.state.read(cx));
        if began.over.is_none() && self.vm.read(cx).may_go_on(under_way, began.at) {
            self.search_on(path, window, cx);
        }
    }

    /// Return: in the open action list its selected row, in the locked panel
    /// Touch ID, on the page without a match the next vault, and otherwise the
    /// main action of the selected entry. On a
    /// card or a button it goes on to that one, which presses itself. Holding
    /// it down does nothing more.
    fn on_primary(&mut self, _: &PanelPrimary, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.is_held_down(HeldKey::Return, cx);
        if self.is_on_a_button(window, cx) {
            cx.propagate();
            return;
        }
        if held {
            return;
        }
        if self.is_locked(cx) {
            self.on_return(window, cx);
            return;
        }
        match self.vm.update(cx, |vm, _| vm.return_in_actions()) {
            ActionKey::Run(command) => self.run_row(command, PressedBy::Return, window, cx),
            ActionKey::Other => {
                let vault = self
                    .vm
                    .read(cx)
                    .next_vault()
                    .map(|vault| vault.path.clone());
                match vault {
                    Some(path) => self.return_on_a_vault(&path, window, cx),
                    None => self.run(CommandId::ENTRY_PRIMARY, PressedBy::Return, window, cx),
                }
            }
            ActionKey::Taken | ActionKey::Close => {}
        }
    }

    /// One press of `command`, by a key or in the action list, which counts
    /// from now on.
    fn run(
        &mut self,
        command: CommandId,
        by: PressedBy,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        self.run_at(now, command, by, window, cx);
    }

    /// One press of `command` on the selected entry that began at `now`: runs
    /// it, or has the bar say why not. A copy keeps the panel open; signing in
    /// and opening a website hand over to another app and close it, and what
    /// needs the main window hands over to that.
    fn run_at(
        &mut self,
        now: Instant,
        command: CommandId,
        by: PressedBy,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let under_way = touch_id::unlock_under_way(self.state.read(cx));
        let press = self.vm.update(cx, |vm, cx| {
            cx.notify();
            vm.press(command, by, under_way, now)
        });
        let copies = |command| Value::copied_by(command);
        match press {
            Press::Run(runs) => {
                self.close_actions(cx);
                self.perform(runs, window, cx);
            }
            // The next press finds the row in view.
            Press::Asked => self.show_selected_row(cx),
            Press::NotSeenYet => {
                self.presses.ask_again();
                let runs = match command {
                    CommandId::ENTRY_PRIMARY => self.vm.read(cx).main_action(),
                    command => Some(command),
                };
                let copy = runs.is_some_and(|runs| copies(runs).is_some());
                self.refuse(
                    if copy {
                        BarNote::CopyAgain
                    } else {
                        BarNote::PressAgain
                    },
                    cx,
                );
            }
            Press::NotOffered => match (copies(command), self.selected_entry(cx)) {
                (Some(what), Some(entry_id)) => self.fail_to_copy(&entry_id, what, cx),
                (None, Some(_)) if command == CommandId::ENTRY_OPEN_URL => {
                    self.fail(PanelError::WebsiteFailed, cx);
                }
                _ => {}
            },
        }
    }

    /// Does what `command` says, with the selected entry. Only `run_at` calls
    /// it, once the model has said that it may run.
    fn perform(&mut self, command: CommandId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry_id) = self.selected_entry(cx) {
            if let Some(what) = Value::copied_by(command) {
                self.copy(&entry_id, what, cx);
                return;
            }
            match command {
                CommandId::ENTRY_SAP_LOGIN => {
                    self.sign_in(&entry_id, window, cx);
                    return;
                }
                CommandId::ENTRY_OPEN_WEBSITE | CommandId::ENTRY_OPEN_URL => {
                    self.open_website(&entry_id, window, cx);
                    return;
                }
                _ => {}
            }
        }
        match command {
            CommandId::ENTRY_SHOW_IN_APP => self.show_in_app(InApp::Entry, window, cx),
            CommandId::APP_NEW_ENTRY => {
                self.show_in_app(InApp::Opening(Box::new(NewEntry)), window, cx);
            }
            CommandId::APP_GENERATE_PASSWORD => {
                self.show_in_app(InApp::Opening(Box::new(GeneratePassword)), window, cx);
            }
            CommandId::APP_OPEN => self.show_in_app(InApp::AsItIs, window, cx),
            CommandId::APP_SETTINGS => self.settings(window, cx),
            CommandId::APP_LOCK_ALL => Self::lock_all(cx),
            CommandId::PANEL_CLOSE => self.close(window, cx),
            _ => {}
        }
    }

    /// Scrolls the list back to the selected row, for a key that was dropped
    /// because the row was not in view. The next one finds it there.
    fn show_selected_row(&self, cx: &mut Context<Self>) {
        self.update_vm(cx, |vm| vm.in_view().reveal());
    }

    /// A copy key. It is meant for the entry, so an open action list, whose
    /// row it may not be, goes. Held down it copies once, and it answers no
    /// question that it asked itself.
    fn copy_by_key(&mut self, what: Value, window: &mut Window, cx: &mut Context<Self>) {
        if key_repeat::is_a_repeat() {
            return;
        }
        self.close_actions(cx);
        let command = self.vm.read(cx).meant_by_keys(what.command());
        self.run(command, PressedBy::Keys, window, cx);
    }

    /// A click on the card of `what`, which was drawn for the entry
    /// `drawn_for`: with the mouse, or with Return, Space or VoiceOver on the
    /// card that has the keyboard. It copies like the value's keys. When the
    /// selection has just moved, the click was not meant for what stands
    /// there now, and nothing is copied. A press that began on or beside the
    /// open action list was not meant for the card either.
    pub(super) fn click_card(
        &mut self,
        drawn_for: &str,
        what: Value,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let began = self.began(event, cx);
        if began.over.is_some() {
            return;
        }
        if self.selected_entry(cx).as_deref() != Some(drawn_for) {
            self.refuse(BarNote::CopyAgain, cx);
            return;
        }
        self.run_at(began.at, what.command(), pressed_by(began), window, cx);
    }

    /// Copies a value of the entry with `entry_id`, for a press that may.
    fn copy(&mut self, entry_id: &str, what: Value, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let value = match what {
            Value::Code => {
                self.copy_code(entry_id, cx);
                return;
            }
            what => state.value_copied_by(what.command(), entry_id),
        };
        match value {
            Some(value) => {
                let clear_after = Self::clear_after(cx);
                self.write(entry_id, what, value, clear_after, cx);
            }
            None => self.fail_to_copy(entry_id, what, cx),
        }
    }

    /// Whether the one-time code of `entry_id` may be copied now. A copy that
    /// waited for it was allowed seconds ago: the row has to be the selected
    /// one still, in view, and nothing the panel would ask about. Otherwise
    /// the clipboard stays as it was, and the bar says so.
    fn may_copy_code(&mut self, entry_id: &str, cx: &mut Context<Self>) -> bool {
        let now = cx.background_executor().now();
        let under_way = touch_id::unlock_under_way(self.state.read(cx));
        let vm = self.vm.read(cx);
        let may = vm.selected().is_some_and(|hit| hit.entry_id == entry_id)
            && vm.may_run(CommandId::ENTRY_COPY_CODE, under_way, now);
        if !may {
            self.refuse(BarNote::CopyAgain, cx);
        }
        may
    }

    /// Nothing ran, and the bar says so in `note`: for a copy, that the
    /// clipboard is as it was. The tick of an earlier copy goes, or it would
    /// stand for this one, and the row comes back into view.
    fn refuse(&mut self, note: BarNote, cx: &mut Context<Self>) {
        self.copied = None;
        self._copy_flash = None;
        self.update_vm(cx, |vm| {
            vm.flash(None);
            vm.note(note);
        });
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
                if self.may_copy_code(entry_id, cx) {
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

    /// The bar says that the entry has no such value, or that the copy
    /// failed, and names which value it was.
    fn fail_to_copy(&mut self, entry_id: &str, what: Value, cx: &mut Context<Self>) {
        let error = match entry_of(self.state.read(cx), entry_id) {
            Some(entry) if !has_value(&entry, what) => PanelError::NothingToCopy(what),
            _ => PanelError::CopyFailed(what),
        };
        self.fail(error, cx);
    }

    /// Hands `value` to the clipboard service, which clears it after
    /// `clear_after`, and says so in the bar. The panel stays open. A copy
    /// counts as using the entry, except for that of an address or a code.
    /// Returns whether the clipboard has it.
    fn write(
        &mut self,
        entry_id: &str,
        what: Value,
        value: Zeroizing<String>,
        clear_after: Option<Duration>,
        cx: &mut Context<Self>,
    ) -> bool {
        let written = ClipboardService::handle(cx).update(cx, |service, cx| {
            service.write_secret(value, clear_after, cx)
        });
        if written.is_err() {
            self.fail(PanelError::CopyFailed(what), cx);
            return false;
        }
        let note = match what {
            Value::Password => BarNote::CopiedPassword,
            Value::User => BarNote::CopiedUser,
            Value::Code => BarNote::CopiedCode,
            Value::Address => BarNote::CopiedAddress,
            Value::Network => BarNote::CopiedNetwork,
            Value::CardNumber => BarNote::CopiedCardNumber,
            Value::Pin => BarNote::CopiedPin,
            Value::SecurityCode => BarNote::CopiedSecurityCode,
        };
        if !matches!(what, Value::Code | Value::Address) {
            self.state
                .update(cx, |state, _| state.mark_entry_used(entry_id));
        }
        self.update_vm(cx, |vm| vm.note(note));
        self.flash_copy(entry_id, what, cx);
        true
    }

    /// Says in the bar that what was typed while locked is gone.
    pub(super) fn note_typed_dropped(&mut self, cx: &mut Context<Self>) {
        self.update_vm(cx, |vm| vm.note(BarNote::TypedDropped));
    }

    /// The copy shows on the entry's row and on the card of the value: both
    /// change their color for [`motion::HOLD_COPY_FLASH`], then the card
    /// shows a tick for a moment. Nothing moves, so it is the same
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

    /// The thread under the search field for `copy`. A click on it does what
    /// "Clear now" in the bar does.
    fn thread(copy: CopyShown, cx: &mut Context<Self>) -> CopyThread {
        CopyThread::new("panel-copy-thread", copy.thread)
            .on_clear(cx.listener(Self::on_clear_click))
    }

    /// What the card of `what` shows for the entry `entry_id`.
    fn copied_state(&self, entry_id: &str, what: Value) -> CopyState {
        match &self.copied {
            Some((copied, value, state)) if copied == entry_id && *value == what => *state,
            _ => CopyState::Idle,
        }
    }

    /// Signs in to the selected SAP system through SAP GUI, with the entry
    /// the panel selected, then closes the panel. When SAP GUI cannot be
    /// started for it, the panel stays open and the bar says so, without the
    /// entry's title or any of its values, and nothing counts as used. A
    /// password SAP GUI cannot be handed is copied, because it asks for it
    /// then. When that fails the panel stays open too.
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
        let handed = password.as_deref().map(String::as_str);
        match super::sign_in(&self.state, target, &entry, handed, cx) {
            Ok(SignedIn::WithThePassword) => {
                self.state
                    .update(cx, |state, _| state.mark_entry_used(entry_id));
                self.close(window, cx);
            }
            Ok(SignedIn::AsksForThePassword) => {
                let lasts = SettingsStore::handle(cx)
                    .read(cx)
                    .get()
                    .sign_in_copy_lasts();
                let is_copied = password
                    .is_some_and(|value| self.write(entry_id, Value::Password, value, lasts, cx));
                if is_copied {
                    self.close(window, cx);
                    hud::password_to_paste(cx);
                }
            }
            Err(_) => self.fail(PanelError::SignInFailed, cx),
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
    /// bar says that the website did not open.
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

    /// Closes the panel and shows `what` in the main window: with ⌘O the
    /// selected entry, or just the main window when no vault is open. The one
    /// way of the panel that brings FerrisPass to the front, because the user
    /// asked, and that brings back a hidden app.
    pub(super) fn show_in_app(&mut self, what: InApp, window: &mut Window, cx: &mut Context<Self>) {
        let (entry_id, then) = match what {
            InApp::Entry => (self.selected_entry(cx), None),
            InApp::AsItIs => (None, None),
            InApp::Opening(action) => (None, Some(action)),
        };
        self.locked.wipe();
        super::remove_from_inside(window, cx);
        if let Some(entry_id) = entry_id {
            // Locked meanwhile, or gone: the main window comes as it is.
            self.state
                .update(cx, |state, cx| state.show_entry(&entry_id, cx));
        }
        let Some(action) = then else {
            return crate::app::show_main_window(cx);
        };
        start::with_the_main_window(cx, move |cx| {
            if let Some(main) = crate::app::actions::main_window(cx) {
                let _ = main.update(cx, |_, window, cx| window.dispatch_action(action, cx));
            }
        });
    }

    /// The entry the panel has selected, by id.
    fn selected_entry(&self, cx: &App) -> Option<String> {
        self.vm.read(cx).selected().map(|hit| hit.entry_id.clone())
    }

    /// A click on a row of the action list that was drawn for the entry
    /// `drawn_for`. When a sync has put another entry in its place since, or
    /// the list has closed, the click was not meant for what stands there
    /// now, and nothing runs.
    pub(super) fn click_row(
        &mut self,
        command: CommandId,
        drawn_for: Option<&str>,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same_entry = self.selected_entry(cx).as_deref() == drawn_for;
        if !same_entry || self.vm.read(cx).actions().is_none() {
            return;
        }
        let began = self.began(event, cx);
        let meant = self.meant_by_row(command, cx);
        self.run_at(began.at, meant, pressed_by(began), window, cx);
        // The question is about this row, which Return means from now on too.
        if self.vm.read(cx).asks() {
            self.update_vm(cx, |vm| vm.stand_on_action(command));
        }
    }

    /// A row of the action list, run with Return or a click: does what its
    /// keys do, after the same questions. The row of the main action is what
    /// Return does without the list. While the row may not run, because the
    /// result has not been in view for long enough or the bar asks first, the
    /// list stays open, so that the next press means the same row again.
    pub(super) fn run_row(
        &mut self,
        command: CommandId,
        by: PressedBy,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = self.meant_by_row(command, cx);
        self.run(command, by, window, cx);
    }

    /// What a press on the row of `command` in the action list stands for.
    fn meant_by_row(&self, command: CommandId, cx: &App) -> CommandId {
        if self.vm.read(cx).main_action() == Some(command) {
            CommandId::ENTRY_PRIMARY
        } else {
            command
        }
    }
}

/// What the empty search field says. With more than one vault unlocked it names
/// the one that is searched.
fn invites(vm: &PanelVm) -> SharedString {
    match vm.vault_name() {
        Some(vault) if !vm.other_vaults().rows().is_empty() => {
            tr!("quick.search.in_vault", vault = vault)
        }
        _ => tr!("quick.search.placeholder"),
    }
}

/// Whether the entry has this value at all.
fn has_value(entry: &crate::domain::VaultEntry, what: Value) -> bool {
    let has_field = |key: &str| {
        let mut fields = entry.custom_fields.iter();
        fields.any(|field| field.key == key && !field.value.trim().is_empty())
    };
    match what {
        Value::Password => entry.has_password,
        Value::User => !entry.username.trim().is_empty(),
        Value::Code => entry.has_otp,
        Value::Address => !entry.url.trim().is_empty(),
        Value::Network => has_field(KEY_SSID),
        Value::CardNumber => has_field(KEY_NUMBER),
        Value::Pin => has_field(KEY_PIN),
        Value::SecurityCode => has_field(KEY_CVV),
    }
}

/// The entry with this id in the open vault, as the snapshot holds it.
fn entry_of(state: &AppState, entry_id: &str) -> Option<crate::domain::VaultEntry> {
    state.open_vault()?.snapshot().find_entry(entry_id).cloned()
}

/// Every click and scroll in the panel counts as activity, and the end of
/// every click gives the keyboard back to the search: a press on a button
/// takes it along, also when the mouse is let go somewhere else. The
/// listeners go on the window, painted by an empty canvas, so nothing drawn
/// above them can keep a click from counting.
fn input_activity(view: WeakEntity<PanelView>) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let pressed = view.clone();
            window.on_mouse_event(move |_: &gpui::MouseUpEvent, phase, window, cx| {
                if phase == gpui::DispatchPhase::Capture {
                    let _ = view.update(cx, |view, cx| view.keep_focus(window, cx));
                }
            });
            window.on_mouse_event(move |event: &gpui::MouseDownEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Capture {
                    activity::touch(ActivitySource::Panel);
                    let _ = pressed.update(cx, |view, cx| view.on_mouse_down(event, cx));
                }
            });
            window.on_mouse_event(|_: &gpui::ScrollEvent, phase, _, _| {
                if phase == gpui::DispatchPhase::Capture {
                    activity::touch(ActivitySource::Panel);
                }
            });
        },
    )
    .absolute()
    .size_full()
}

impl PanelView {
    /// The open panel: the search over the results, the preview beside them,
    /// the page in the place of an empty list, and the open action list over
    /// all of it. What the clipboard holds of ours is read once here, for the
    /// thread and for the bar.
    fn render_open(
        &mut self,
        vault: &SharedString,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, BarModel) {
        let colors = cx.ds().colors;
        let copy = self.clock.read(cx).shown(cx);
        let bar = self.bar(copy, window, cx);
        let thread = Self::thread(copy, cx);
        let this = cx.entity().downgrade();
        let (group, shown, missing, rows, actions) = {
            let vm = self.vm.read(cx);
            let surface = colors.bg_surface.hsla;
            let missing = missing(vm, vault, self.entry_waits);
            let group = search_group(
                vm,
                &self.search,
                missing.as_ref(),
                &bar,
                thread,
                &this,
                surface,
            );
            let goes_on = missing.as_ref().filter(|missing| missing.goes_on);
            let rows = goes_on.map(|missing| {
                let view = this.clone();
                let on_press =
                    move |path: &Path, event: &ClickEvent, window: &mut Window, cx: &mut App| {
                        let _ =
                            view.update(cx, |view, cx| view.click_vault(path, event, window, cx));
                    };
                vault_rows(vm, missing.title.clone(), on_press)
            });
            (group, vm.preview(), missing, rows, vm.actions().cloned())
        };
        let mut list = actions.map(|actions| self.action_list(&actions, cx).into_any_element());
        let group = match shown {
            Some(model) => {
                // The list stands in the place of the card that shows it.
                let code = (model.has_code && list.is_none())
                    .then(|| self.code_time(&model.entry_id, cx))
                    .flatten();
                let (view, entry_id) = (this.clone(), model.entry_id.clone());
                let on_copy: CopyHandler = Rc::new(move |what, event, window, cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.click_card(&entry_id, what, event, window, cx);
                    });
                });
                let parts = preview(
                    &model,
                    code,
                    |what| self.copied_state(&model.entry_id, what),
                    &on_copy,
                );
                group.beside(assemble_preview(parts, list.take(), colors))
            }
            None => group,
        };
        let group = match missing {
            Some(missing) => {
                let open_app = missing.open_app.map(|button| {
                    button.on_click(cx.listener(|view, _, window, cx| {
                        view.show_in_app(InApp::AsItIs, window, cx);
                    }))
                });
                let new_entry = missing.new_entry.map(|button| {
                    button.on_click(cx.listener(|view, _, window, cx| {
                        view.show_in_app(InApp::Opening(Box::new(NewEntry)), window, cx);
                    }))
                });
                // The open action list has a row for each button and would
                // lie over them.
                let buttons = open_app.into_iter().chain(new_entry);
                let buttons = buttons.filter(|_| list.is_none()).collect();
                let title = ElementId::Name("panel-missing-title".into());
                let text = ElementId::Name("panel-missing-text".into());
                group.instead(page_with_rows(
                    None,
                    Text::new(title, missing.title),
                    Text::new(text, missing.text),
                    rows,
                    buttons,
                    colors,
                ))
            }
            None => group,
        };
        // Without an entry there is no preview, and the list lies on the page.
        let group = match list {
            Some(list) => group.over(list),
            None => group,
        };
        (group.into_any_element(), bar)
    }

    /// What the bar says. On a card or a button Return presses that one, so
    /// the bar promises nothing else then. Neither does it promise another
    /// vault while an entry in the main window waits.
    fn bar(&self, copy: CopyShown, window: &Window, cx: &App) -> BarModel {
        let vm = self.vm.read(cx);
        let mut bar = vm.bar(copy);
        let stays_here = vm.next_vault().is_some() && self.entry_waits;
        if stays_here || self.is_on_a_button(window, cx) {
            bar.action = None;
        }
        bar
    }

    /// The open action list, with what a click in it and one outside do.
    fn action_list(&self, actions: &Actions, cx: &mut Context<Self>) -> ActionList {
        let drawn_for = self.selected_entry(cx);
        let run = cx.entity().downgrade();
        ActionList::new(
            "panel-actions",
            actions,
            move |command, event, window, cx| {
                let _ = run.update(cx, |view, cx| {
                    view.click_row(command, drawn_for.as_deref(), event, window, cx);
                });
            },
        )
        .on_press_outside(cx.listener(Self::on_press_outside))
    }

    /// The bar for `model`, with what its buttons do.
    fn render_bar(&self, model: &BarModel, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut bar = action_bar(model);
        if model.clear {
            bar = bar.on_clear(cx.listener(Self::on_clear_click));
        }
        if model.actions.is_some() {
            bar = bar.actions(PANEL_ACTIONS_KEYS, cx.listener(Self::on_actions_click));
        }
        if model.open_app {
            let keys = registry::command(CommandId::ENTRY_SHOW_IN_APP)
                .and_then(|spec| spec.keys.first().copied())
                .unwrap_or_default();
            bar = bar.open_app(
                keys,
                cx.listener(|view, _, window, cx| {
                    view.show_in_app(InApp::AsItIs, window, cx);
                }),
            );
        }
        let hint = model.status.clone().filter(|_| model.shows_hint);
        let asks = matches!(model.notice, Some(BarNotice::Asks { .. }));
        div()
            .relative()
            .flex_none()
            .w_full()
            .child(bar)
            .children(hint.map(|hint| note_painted(hint, self.hint_painted.clone())))
            .children(asks.then(|| question_painted(self.vm.downgrade())))
    }
}

/// Tells the model that the question is on the screen, in the paint pass of
/// the frame that shows it. Its 300 ms begin there: a press before that was
/// not an answer to anything the user has seen.
fn question_painted(vm: WeakEntity<PanelVm>) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |bounds, _, _, cx| {
            if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
                return;
            }
            let now = cx.background_executor().now();
            let _ = vm.update(cx, |vm, _| vm.question_drawn(now));
        },
    )
    .absolute()
    .size_full()
}

/// Notes the first paint of the bar while it shows the guidance for this
/// opening. Opening a window can fail, and building its element tree alone
/// does not mean that anybody saw it, so this waits for the paint pass.
fn note_painted(_hint: BarStatus, painted: Rc<std::cell::Cell<bool>>) -> impl IntoElement {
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
                super::tests::record_hint(_hint);
            }
            if !painted.replace(true) {
                cx.defer(menubar::note_notch_hint_shown);
            }
        },
    )
    .absolute()
    .size_full()
}

impl Render for PanelView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.ds().colors;
        let open = self.vm.read(cx).vault_name().cloned();
        let (body, bar) = match open {
            Some(vault) => self.render_open(&vault, window, cx),
            None => self.render_locked(cx),
        };
        let bar = self.render_bar(&bar, cx);
        // Opaque and filled to its edges: macOS cuts the corners and draws
        // the hairline and the shadow (`window_options` in `mod.rs`).
        div()
            .id("panel")
            .role(Role::Dialog)
            .aria_label(tr!("a11y.quick_access"))
            .key_context(PANEL_CONTEXT)
            .capture_action(cx.listener(Self::on_field_copy))
            .capture_action(cx.listener(Self::on_field_cut))
            .capture_key_up(cx.listener(Self::on_key_up))
            .on_action(cx.listener(Self::on_close))
            .on_action(cx.listener(Self::on_move_up))
            .on_action(cx.listener(Self::on_move_down))
            .on_action(cx.listener(Self::on_select))
            .on_action(cx.listener(Self::on_primary))
            .on_action(cx.listener(Self::on_actions))
            .on_action(cx.listener(Self::on_copy_password))
            .on_action(cx.listener(Self::on_copy_username))
            .on_action(cx.listener(Self::on_copy_code))
            .on_action(cx.listener(Self::on_copy_address))
            .on_action(cx.listener(Self::on_open_address))
            .on_action(cx.listener(Self::on_show_in_app))
            .on_action(cx.listener(Self::on_lock_all))
            .on_action(cx.listener(Self::on_settings))
            .on_action(cx.listener(Self::on_new_entry))
            .on_action(cx.listener(Self::on_generate_password))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.bg_surface.hsla)
            .child(input_activity(cx.weak_entity()))
            .child(div().flex_1().min_h(px(0.)).w_full().child(body))
            .child(bar)
    }
}

/// What the card of the last copy and the bar show, for the tests.
#[cfg(test)]
impl PanelView {
    pub(super) fn search_for_test(&self) -> Entity<InputState> {
        self.search.clone()
    }

    pub(super) fn bar_for_test(&self, window: &Window, cx: &App) -> BarModel {
        self.bar(self.clock.read(cx).shown(cx), window, cx)
    }

    /// Whether the keyboard is in the search field.
    pub(super) fn is_in_the_search(&self, window: &Window, cx: &App) -> bool {
        self.search.read(cx).focus_handle(cx).is_focused(window)
    }

    pub(super) fn copied_for_test(&self) -> Option<CopyState> {
        self.copied.as_ref().map(|(_, _, state)| *state)
    }
}
