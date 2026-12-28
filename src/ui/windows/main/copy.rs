//! Copying the values of an entry, and showing its secrets.
//!
//! The window says in one place that something was copied: at the field it
//! came from, or in the head of the list once another entry is shown
//! (`MainWindowVm::copy_shown`). How long the copy has left is the clipboard
//! service's to say, through the [`CopyClock`] both places and the thread
//! read.
//!
//! [`CopyClock`]: crate::app::services::copy_clock::CopyClock

use std::time::Duration;

use gpui::{App, ClickEvent, Context, SharedString, Task, Window};
use zeroize::Zeroizing;

use super::MainView;
use super::edit::InForm;
use super::versions::FromVersion;
use crate::app::PreviousCopy;
use crate::app::kinds::{KEY_CVV, KEY_NUMBER, KEY_PIN, KEY_SSID};
use crate::app::registry::{self, CommandId, SelectedKind};
use crate::app::services::clipboard::ClipboardService;
use crate::app::services::one_time_code::{self, Copying, Waiting};
use crate::app::services::settings::SettingsStore;
use crate::domain::VaultEntry;
use crate::keepass::merge::Side;
use crate::keepass::merge::question::What;
use crate::launch::sap::KEY_USER;
use crate::tr;
use crate::ui::ds::components::ThreadState;
use crate::ui::ds::motion;
use crate::ui::vm::main::{CopyShown, EntryKey, FieldId, ListKind, Page, RevealBy};
use crate::ui::vm::panel::{PanelError, Value};

/// A copy this window made, until it is gone from the clipboard.
pub(super) struct Copied {
    /// The entry. `None` for one that is in the form and not in the vault yet.
    pub key: Option<EntryKey>,
    /// Where on the page the value stands. `None` for one that is not on it,
    /// the password an entry had before: the head of the list speaks of that
    /// one, or the line of the new password would claim to be copied. `None`
    /// also for the side of a question.
    pub field: Option<FieldId>,
    /// The earlier version it is from, if it is from one.
    pub from: Option<FromVersion>,
    /// The side of a question it is from, if it is from one. `key` is that of
    /// the row then.
    pub side: Option<FromSide>,
    /// The field of the form it is from, if it is from there. The page of the
    /// entry says nothing of it: the vault may never get this value.
    pub form: Option<InForm>,
    /// The name of the field, for the sentence about it.
    pub label: SharedString,
    /// When the service clears it. `None` for a copy the settings keep: a
    /// tick shows for a moment, and nothing counts down.
    pub clears_after: Option<Duration>,
    /// The moment right after the copy.
    pub flash: bool,
}

/// The side of a question a value was copied from.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct FromSide {
    pub what: What,
    pub side: Side,
    /// A number for the value. With another one there, its line says nothing of
    /// the copy.
    pub value: u64,
}

/// What a copy looks like now, without the share of the thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Face {
    #[default]
    Nothing,
    /// This many seconds left.
    Running(u64),
    /// It stays on the clipboard.
    Kept,
    Cleared,
}

/// A copy that waits for the next one-time code, since the one that shows is
/// about to end.
pub(super) struct WaitingCode {
    pub waiting: Waiting,
    /// A menu or a question was open already when it began, and none has
    /// opened since. Escape closes what came later first.
    pub over_another: bool,
    _task: Task<()>,
}

impl MainView {
    /// What the copy of `field` of the entry `key` looks like at the field,
    /// and whether it was made this moment. `from`: of this earlier version.
    pub(super) fn copy_at(
        &self,
        key: &EntryKey,
        field: &FieldId,
        from: Option<FromVersion>,
    ) -> (Face, bool) {
        match &self.copied {
            Some(copied)
                if copied.key.as_ref() == Some(key)
                    && copied.field.as_ref() == Some(field)
                    && copied.from == from =>
            {
                (self.face, copied.flash)
            }
            _ => (Face::Nothing, false),
        }
    }

    /// Whether the line it was copied from is on the page and says it. The
    /// form has the page to itself.
    fn is_at_its_field(&self, copied: &Copied, cx: &App) -> bool {
        if self.is_editing() {
            return false;
        }
        if let Some(from) = &copied.side {
            return self.vm.selected() == copied.key.as_ref()
                && self.line_of_side(&from.what, from.side, cx).as_ref() == Some(from);
        }
        match (&copied.field, copied.from) {
            (None, _) => false,
            (_, None) => {
                let shown = copied.key.as_ref().map(|key| self.vm.copy_shown(key));
                shown == Some(CopyShown::AtTheField)
            }
            (_, from) => {
                let key = self.vm.versions().map(|page| &page.key);
                from == self.version_shown() && key == copied.key.as_ref()
            }
        }
    }

    /// The copy the head of the list speaks about: one that no line of the
    /// page can tell about.
    pub(super) fn copy_elsewhere(&self, cx: &App) -> Option<(&Copied, Face)> {
        let copied = self.copied.as_ref()?;
        (!self.is_at_its_field(copied, cx)).then_some((copied, self.face))
    }

    pub(super) fn waits_for_code(&self) -> bool {
        self.waiting.is_some()
    }

    /// The clock of the copy ticked. The thread draws itself; the seconds and
    /// the end are drawn here, when they change.
    pub(super) fn clock_ticked(&mut self, cx: &mut Context<Self>) {
        let shown = self.clock.read(cx).shown(cx);
        let face = match shown.thread {
            ThreadState::Running { seconds, .. } => Face::Running(seconds),
            ThreadState::Cleared => Face::Cleared,
            ThreadState::Idle if shown.held => Face::Kept,
            ThreadState::Idle => Face::Nothing,
        };
        if face == Face::Nothing {
            self.copied = None;
        }
        if matches!(face, Face::Nothing | Face::Cleared) {
            self.nothing_to_paste(cx);
        }
        self.show_face(face, cx);
    }

    fn show_face(&mut self, face: Face, cx: &mut Context<Self>) {
        if self.face == face {
            return;
        }
        self.face = face;
        self.page_pane.update(cx, |_, cx| cx.notify());
        self.draw_head(cx);
    }

    /// The clipboard service has a new copy. When it is not this view's, what
    /// the page says about an earlier one is over, and so is the wait for a
    /// code.
    pub(super) fn something_was_copied(&mut self, cx: &mut Context<Self>) {
        if self.own_copies > 0 {
            self.own_copies -= 1;
            return;
        }
        self.copied = None;
        self._flash = None;
        self.nothing_to_paste(cx);
        self.stop_waiting(cx);
        self.page_pane.update(cx, |_, cx| cx.notify());
        self.draw_head(cx);
    }

    /// Clears the copy now. Its button goes with it, so somebody who came
    /// there with Tab goes on at the line the copy was made from. After a
    /// click the list has the keyboard.
    pub(super) fn clear_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let line = self
            .copied
            .as_ref()
            .filter(|copied| self.is_at_its_field(copied, cx))
            .and_then(|copied| self.page_pane.read(cx).copied_from(copied).cloned());
        self.clock.update(cx, |clock, cx| clock.clear_now(cx));
        match line {
            Some(line) if window.last_input_was_keyboard() => window.focus(&line, cx),
            _ if self.search_has_focus(window, cx) => {}
            _ => self.take_focus(window, cx),
        }
    }

    // ------------------------------------------------------------ copying --

    /// A key copies `field` of the entry that is shown. It does nothing in the
    /// trash.
    pub(super) fn copy_by_key(
        &mut self,
        field: FieldId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.live_or_say(window, cx) else {
            return;
        };
        let field = self.meant_by_keys(field);
        // An SAP system can have its user in a field of its own only.
        let sap_user = FieldId::Custom(KEY_USER.into());
        let field = if field == FieldId::User && !self.shows(&field) && self.shows(&sap_user) {
            sap_user
        } else {
            field
        };
        self.copy(&key, field, window, cx);
    }

    /// Whether the page that is shown has a line for `field`.
    fn shows(&self, field: &FieldId) -> bool {
        let page = self.vm.page().and_then(Page::entry);
        page.is_some_and(|page| page.fields.iter().any(|line| line.id == *field))
    }

    /// What the keys for `field` stand for on this page: a card has its
    /// numbers under them, and a network its name, see
    /// [`registry::by_the_same_keys`].
    fn meant_by_keys(&self, field: FieldId) -> FieldId {
        let shows = |key: &str| self.shows(&FieldId::Custom(key.into()));
        let kind = match self.vm.page().and_then(Page::entry).map(|page| page.kind) {
            Some(ListKind::Wifi) => SelectedKind::Wifi,
            Some(ListKind::Card) => SelectedKind::Card {
                pin: shows(KEY_PIN),
                security_code: shows(KEY_CVV),
            },
            _ => return field,
        };
        let command = match field {
            FieldId::User => CommandId::ENTRY_COPY_USERNAME,
            FieldId::Password => CommandId::ENTRY_COPY_PASSWORD,
            FieldId::Code => CommandId::ENTRY_COPY_CODE,
            FieldId::Address | FieldId::Custom(_) => return field,
        };
        let key = match registry::by_the_same_keys(command, kind) {
            CommandId::ENTRY_COPY_NETWORK => KEY_SSID,
            CommandId::ENTRY_COPY_NUMBER => KEY_NUMBER,
            CommandId::ENTRY_COPY_PIN => KEY_PIN,
            CommandId::ENTRY_COPY_SECURITY_CODE => KEY_CVV,
            _ => return field,
        };
        FieldId::Custom(key.into())
    }

    /// Copies `field` of the entry `key`: from its button, which names what
    /// it copies.
    pub(super) fn copy(
        &mut self,
        key: &EntryKey,
        field: FieldId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.acted(window, cx);
        self.stop_waiting(cx);
        if field == FieldId::Code {
            self.copy_code(key, cx);
            return;
        }
        let state = self.state.read(cx);
        let entry = state
            .open_vault()
            .and_then(|vault| vault.snapshot().find_entry(key.as_str()).cloned());
        let filled = |value: String| (!value.trim().is_empty()).then(|| Zeroizing::new(value));
        let value = match &field {
            FieldId::User => entry
                .as_ref()
                .and_then(|entry| filled(entry.username.clone())),
            FieldId::Address => entry.as_ref().and_then(|entry| filled(entry.url.clone())),
            FieldId::Password => state.password_for_entry(key.as_str()),
            FieldId::Custom(name) => state
                .custom_field_value(key.as_str(), name.as_str())
                .filter(|value| !value.trim().is_empty()),
            FieldId::Code => None,
        };
        match value {
            Some(value) => {
                let clear_after = Self::clear_after(cx);
                self.write(key, field, value, clear_after, cx);
            }
            None => self.fail_to_copy(key, entry.as_ref(), &field, cx),
        }
    }

    /// Copies the code that shows, or the next one when this one ends within
    /// five seconds: it would arrive too late. Escape, another entry, the
    /// editor, a dialog, a lock and any other copy, also in another app, end
    /// the wait.
    fn copy_code(&mut self, key: &EntryKey, cx: &mut Context<Self>) {
        let of = key.clone();
        self.copy_or_wait(
            key.as_str(),
            move |view, cx| view.copy_code_now(&of, cx),
            cx,
        );
    }

    /// Runs `copies`, which copies a code or says when the next one starts, and
    /// once more then. `id` says whose code it is.
    pub(super) fn copy_or_wait(
        &mut self,
        id: &str,
        copies: impl Fn(&mut Self, &mut Context<Self>) -> Option<Duration> + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(starts_in) = copies(self, cx) else {
            return;
        };
        // What was copied before stays on the clipboard until then, and its
        // countdown on the screen.
        let waiting = Waiting::new(id, cx);
        let task = cx.spawn(async move |view, cx| {
            let mut wait = starts_in;
            loop {
                cx.background_executor()
                    .timer(Waiting::next_look(wait))
                    .await;
                let again = view.update(cx, |view, cx| {
                    if view.waiting.as_ref()?.waiting.clone().overtaken(cx) {
                        view.stop_waiting(cx);
                        return None;
                    }
                    let rest = copies(view, cx);
                    if rest.is_none() {
                        view.stop_waiting(cx);
                    }
                    rest
                });
                match again {
                    Ok(Some(rest)) => wait = rest,
                    _ => break,
                }
            }
        });
        self.waiting = Some(WaitingCode {
            waiting,
            over_another: self.lies_over_the_page(),
            _task: task,
        });
        self.page_pane.update(cx, |_, cx| cx.notify());
        self.draw_head(cx);
    }

    /// Copies the code now, or says how long it is until the next one starts.
    fn copy_code_now(&mut self, key: &EntryKey, cx: &mut Context<Self>) -> Option<Duration> {
        let now = one_time_code::now(cx);
        let Some(otp) = self.state.read(cx).totp_for_entry(key.as_str(), now) else {
            self.fail_to_copy(key, None, &FieldId::Code, cx);
            return None;
        };
        match one_time_code::copying(&otp) {
            Copying::WhenNextStarts { starts_in } => Some(starts_in),
            Copying::Now { code, ends_in } => {
                let clear_after = one_time_code::clear_after(Self::clear_after(cx), ends_in);
                self.write(key, FieldId::Code, code, Some(clear_after), cx);
                None
            }
        }
    }

    pub(super) fn stop_waiting(&mut self, cx: &mut Context<Self>) {
        if self.waiting.take().is_some() {
            self.page_pane.update(cx, |_, cx| cx.notify());
            self.draw_head(cx);
        }
    }

    /// After how long the settings clear a copy; `None` is never.
    pub(super) fn clear_after(cx: &mut Context<Self>) -> Option<Duration> {
        SettingsStore::handle(cx)
            .read(cx)
            .get()
            .clipboard_clear_secs
            .map(Duration::from_secs)
    }

    /// Copies `value`. A password, a user, the name of a network or a number of
    /// a card copied counts as using the entry. Returns whether the clipboard
    /// has it.
    pub(super) fn write(
        &mut self,
        key: &EntryKey,
        field: FieldId,
        value: Zeroizing<String>,
        clears_after: Option<Duration>,
        cx: &mut Context<Self>,
    ) -> bool {
        let copied = Copied {
            key: Some(key.clone()),
            field: Some(field.clone()),
            from: None,
            side: None,
            form: None,
            label: self.label_of(key, &field),
            clears_after,
            flash: true,
        };
        let is_used = match &field {
            FieldId::Password | FieldId::User => true,
            FieldId::Custom(name) => {
                [KEY_SSID, KEY_NUMBER, KEY_PIN, KEY_CVV].contains(&name.as_str())
            }
            FieldId::Address | FieldId::Code => false,
        };
        if !self.start_copy(value, copied, cx) {
            self.fail_to_copy(key, None, &field, cx);
            return false;
        }
        if is_used {
            self.state
                .update(cx, |state, _| state.mark_entry_used(key.as_str()));
        }
        true
    }

    /// Copies `value` of an earlier version of the entry `key`, which is no
    /// use of the entry: what that holds now is something else.
    pub(super) fn write_from_version(
        &mut self,
        key: &EntryKey,
        from: FromVersion,
        field: FieldId,
        label: &SharedString,
        value: Zeroizing<String>,
        cx: &mut Context<Self>,
    ) {
        let copied = Copied {
            key: Some(key.clone()),
            field: Some(field),
            from: Some(from),
            side: None,
            form: None,
            // For the head of the list, beside the entry of today.
            label: tr!("versions.from_before", field = label),
            clears_after: Self::clear_after(cx),
            flash: true,
        };
        if !self.start_copy(value, copied, cx) {
            self.say(tr!("main.field.copy_failed", field = label), cx);
        }
    }

    /// Copies `value` of one side of the question on the page.
    pub(super) fn write_side(
        &mut self,
        what: What,
        side: Side,
        value: Zeroizing<String>,
        clears_after: Option<Duration>,
        cx: &mut Context<Self>,
    ) {
        let from = self.line_of_side(&what, side, cx);
        let Some((key, from)) = self.vm.selected().cloned().zip(from) else {
            return;
        };
        let label = self.name_of_side(&what, side);
        let copied = Copied {
            key: Some(key),
            field: None,
            from: None,
            side: Some(from),
            form: None,
            label: label.clone(),
            clears_after,
            flash: true,
        };
        if !self.start_copy(value, copied, cx) {
            self.say(tr!("main.field.copy_failed", field = label), cx);
        }
    }

    /// Copies `value` of a field of the form. That is no use of the entry: it is
    /// on its way to where it has to be before it is saved here. Returns whether the
    /// clipboard has it.
    pub(super) fn write_from_form(
        &mut self,
        key: Option<EntryKey>,
        from: InForm,
        label: SharedString,
        value: Zeroizing<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let copied = Copied {
            key,
            field: None,
            from: None,
            side: None,
            form: Some(from),
            label: label.clone(),
            clears_after: Self::clear_after(cx),
            flash: true,
        };
        let written = self.start_copy(value, copied, cx);
        if !written {
            self.say(tr!("main.field.copy_failed", field = label), cx);
        }
        written
    }

    /// Hands `value` to the clipboard service, which clears it. Returns
    /// whether it has it.
    fn start_copy(
        &mut self,
        value: Zeroizing<String>,
        copied: Copied,
        cx: &mut Context<Self>,
    ) -> bool {
        let clears_after = copied.clears_after;
        let written = ClipboardService::handle(cx).update(cx, |service, cx| {
            service.write_secret(value, clears_after, cx)
        });
        if written.is_err() {
            return false;
        }
        self.was_copied(copied, cx);
        true
    }

    /// Copies the password `key` had before the one it has now.
    pub(super) fn copy_previous(
        &mut self,
        key: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.acted(window, cx);
        self.stop_waiting(cx);
        let done = self.state.update(cx, |state, cx| {
            state.copy_previous_password(key.as_str(), cx)
        });
        match done {
            PreviousCopy::Copied { clear_after } => {
                let copied = Copied {
                    key: Some(key.clone()),
                    field: None,
                    from: None,
                    side: None,
                    form: None,
                    label: tr!("main.password.previous"),
                    clears_after: clear_after,
                    flash: true,
                };
                self.was_copied(copied, cx);
            }
            PreviousCopy::NothingToCopy => {
                self.say(PanelError::NothingToCopy(Value::Password).text(), cx);
            }
            PreviousCopy::Failed => {
                self.say(PanelError::CopyFailed(Value::Password).text(), cx);
            }
        }
    }

    /// The clipboard has it, and the window says so until it is cleared.
    fn was_copied(&mut self, copied: Copied, cx: &mut Context<Self>) {
        self.own_copies += 1;
        self.nothing_to_paste(cx);
        self.face = match copied.clears_after {
            Some(time) => Face::Running(time.as_secs() + u64::from(time.subsec_nanos() > 0)),
            None => Face::Kept,
        };
        self.copied = Some(copied);
        self.page_pane.update(cx, |_, cx| cx.notify());
        self.draw_head(cx);
        self._flash = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(motion::HOLD_COPY_FLASH)
                .await;
            let _ = view.update(cx, |view, cx| {
                if let Some(copied) = &mut view.copied {
                    copied.flash = false;
                }
                view.page_pane.update(cx, |_, cx| cx.notify());
            });
            cx.background_executor()
                .timer(motion::HOLD_COPY_CHECK)
                .await;
            let _ = view.update(cx, |view, cx| {
                // A copy that stays has said so for long enough.
                if view.face == Face::Kept {
                    view.copied = None;
                    view.show_face(Face::Nothing, cx);
                }
            });
        }));
    }

    /// The name of a field as the page shows it.
    fn label_of(&self, key: &EntryKey, field: &FieldId) -> SharedString {
        let shown = self
            .vm
            .page()
            .and_then(Page::entry)
            .filter(|page| page.key == *key)
            .and_then(|page| page.fields.iter().find(|line| line.id == *field));
        match (shown, field) {
            (Some(line), _) => line.label.clone(),
            (None, FieldId::User) => tr!("editor.label.user"),
            (None, FieldId::Password) => tr!("editor.label.password"),
            (None, FieldId::Address) => tr!("editor.label.address"),
            (None, FieldId::Code) => tr!("glossary.one_time_code"),
            (None, FieldId::Custom(name)) => name.label(),
        }
    }

    /// Says that nothing was copied: that the entry has no such value, or
    /// that the clipboard did not take it. It names the field, never a value.
    fn fail_to_copy(
        &mut self,
        key: &EntryKey,
        entry: Option<&VaultEntry>,
        field: &FieldId,
        cx: &mut Context<Self>,
    ) {
        let filled = |value: &str| !value.trim().is_empty();
        let there = match field {
            FieldId::User => entry.is_none_or(|entry| filled(&entry.username)),
            FieldId::Address => entry.is_none_or(|entry| filled(&entry.url)),
            FieldId::Password => entry.is_none_or(|entry| entry.has_password),
            FieldId::Code => self.shows_code(),
            // Nothing is what was read from it.
            FieldId::Custom(_) => entry.is_none(),
        };
        let what = match field {
            FieldId::User => Value::User,
            FieldId::Address => Value::Address,
            FieldId::Password => Value::Password,
            FieldId::Code => Value::Code,
            // The user of an SAP system can stand in a field of its own.
            FieldId::Custom(name) if name.as_str() == KEY_USER => Value::User,
            FieldId::Custom(_) => {
                let field = self.label_of(key, field);
                let words = if there {
                    tr!("main.field.copy_failed", field = field)
                } else {
                    tr!("main.field.nothing_to_copy", field = field)
                };
                self.say(words, cx);
                return;
            }
        };
        let error = if there {
            PanelError::CopyFailed(what)
        } else {
            PanelError::NothingToCopy(what)
        };
        self.say(error.text(), cx);
    }

    /// Whether the entry that is shown has a one-time code.
    pub(super) fn shows_code(&self) -> bool {
        self.vm
            .page()
            .and_then(Page::entry)
            .is_some_and(|page| page.fields.iter().any(|line| line.id == FieldId::Code))
    }

    // ------------------------------------------------------------ showing --

    /// The button with the eye on the page of `key`: shows the secret, or
    /// hides it again. Another entry's stays hidden when that one is shown by
    /// now.
    pub(super) fn toggle_secret(
        &mut self,
        key: &EntryKey,
        field: FieldId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shown() != Some(key) {
            return;
        }
        let now = cx.background_executor().now();
        let shown = self
            .vm
            .revealed(now)
            .is_some_and(|reveal| reveal.field == field);
        if shown {
            self.vm.hide_secret();
        } else {
            self.vm.reveal(field, RevealBy::Button, now);
        }
        self.acted(window, cx);
        self.page_pane.update(cx, |_, cx| cx.notify());
    }

    /// ⌘Y: a look at the password, or at the PIN of a card.
    pub(super) fn show_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.live_or_say(window, cx).is_none() {
            return;
        }
        let now = cx.background_executor().now();
        let field = self.meant_by_keys(FieldId::Password);
        self.vm.reveal(field, RevealBy::Key, now);
        self.acted(window, cx);
        self.page_pane.update(cx, |_, cx| cx.notify());
    }

    /// The value of a secret that shows, for the frame that is drawn.
    pub(super) fn revealed_value(
        &self,
        key: &EntryKey,
        field: &FieldId,
        cx: &App,
    ) -> Option<Zeroizing<String>> {
        let reveal = self.vm.revealed(cx.background_executor().now())?;
        let is_it = reveal.key == *key && reveal.field == *field && reveal.version.is_none();
        if !is_it || !self.is_shown() {
            return None;
        }
        let state = self.state.read(cx);
        match field {
            FieldId::Password => state.password_for_entry(key.as_str()),
            FieldId::Custom(name) => state.custom_field_value(key.as_str(), name.as_str()),
            // An address with a login in it is a secret as well.
            FieldId::Address => state
                .open_vault()
                .and_then(|vault| vault.snapshot().find_entry(key.as_str()))
                .map(|entry| Zeroizing::new(entry.url.clone())),
            FieldId::User | FieldId::Code => None,
        }
    }

    /// A press on something in the page. After a click the keyboard goes back
    /// to the list, so that the arrow keys and Return go on with the entry
    /// and not with the button that was clicked. Somebody who came with Tab
    /// stays where they are.
    pub(super) fn back_to_the_list(
        &mut self,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(click, ClickEvent::Mouse(_)) && !self.search_has_focus(window, cx) {
            self.take_focus(window, cx);
        }
    }
}
