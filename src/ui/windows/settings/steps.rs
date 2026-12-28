//! What unfolds in a row: a password for Touch ID, a new master password, a
//! question, the order of typing. One at a time.
//!
//! The password fields belong to the window and not to a step, so that there
//! is one place where they are wiped: [`SettingsView::fold`], which every way
//! out of a step goes through.

use std::path::{Path, PathBuf};

use gpui::{
    App, AppContext as _, Context, Entity, Focusable as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Subscription, Window, div,
};
use gpui_component::input::{InputContentType, InputEvent, InputState};
use zeroize::Zeroizing;

use super::{Place, Refused, SettingsView, Stop};
use crate::app::services::shortcuts;
use crate::platform::key_repeat;
use crate::platform::secure_input::{self, HoldError, SecureInputGuard};
use crate::tr;
use crate::ui::ds::components::Button;
use crate::ui::ds::components::settings::{AskField, InView, NoteSign, RowNote, RowText, Unfolds};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::settings::new_password::Field;
use crate::ui::vm::settings::vault::Act;
use crate::ui::vm::settings::{Page, quick, touch_id};
use crate::ui::widgets::secret_input::{Secret, SecretInput};

/// How far the eye of a password field goes towards the edge, in points. The
/// Kit leaves room there for an edge of its own.
const EYE: f32 = 18.;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// The master password, to turn Touch ID on for the vault at a path.
    TouchId(PathBuf),
    /// Those on the page of a vault. An answer is about the vault at the
    /// path, whatever the window shows by then.
    NewPassword(PathBuf),
    Disconnect(PathBuf),
    Remove(PathBuf),
    Cost(PathBuf),
    /// The orders to choose from, with the field for an own one or without.
    Order {
        own: bool,
    },
}

impl Step {
    /// What unfolds it.
    pub fn stop(&self) -> Stop {
        match self {
            Self::TouchId(vault) => Stop::TouchId(vault.clone()),
            Self::NewPassword(_) => Stop::Act(Act::ChangePassword),
            Self::Disconnect(_) => Stop::Act(Act::Disconnect),
            Self::Remove(_) => Stop::Act(Act::Remove),
            Self::Cost(_) => Stop::Act(Act::LookAtCost),
            Self::Order { .. } => Stop::Order,
        }
    }

    /// It has fields for a master password.
    fn asks_for_a_password(&self) -> bool {
        matches!(self, Self::TouchId(_) | Self::NewPassword(_))
    }
}

/// What somebody pressed to have a step done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pressed {
    /// Return in a field.
    Return(Field),
    /// The button. A press by VoiceOver leaves the keyboard in the field, so
    /// where that is says nothing about it.
    Button,
}

/// Why nothing happened, and the field it is about, if it is about one.
pub(super) struct Wrong {
    pub field: Option<Field>,
    pub words: SharedString,
}

pub(super) struct Fields {
    /// In the order of [`Field`]. Touch ID uses the first.
    passwords: [Entity<InputState>; 3],
    pub order: Entity<InputState>,
    /// Held while one of the passwords has the keyboard (rule 4).
    guard: Option<SecureInputGuard>,
    /// macOS refused that.
    unguarded: bool,
}

impl Fields {
    pub fn new(window: &mut Window, cx: &mut Context<SettingsView>) -> (Self, Vec<Subscription>) {
        let passwords: [_; 3] = std::array::from_fn(|_| {
            let input = cx.new(|cx| InputState::new(window, cx).masked(true));
            SecretInput::made_masked(&input, cx);
            input
        });
        let order = cx.new(|cx| InputState::new(window, cx));
        let mut subscriptions: Vec<_> = passwords
            .iter()
            .map(|input| cx.subscribe_in(input, window, SettingsView::on_password_event))
            .collect();
        subscriptions.push(cx.subscribe_in(
            &order,
            window,
            |view, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => view.typed(cx),
                InputEvent::PressEnter { .. } | InputEvent::Blur => view.write_order(cx),
                InputEvent::Focus => cx.notify(),
            },
        ));
        let fields = Self {
            passwords,
            order,
            guard: None,
            unguarded: false,
        };
        (fields, subscriptions)
    }

    pub fn password(&self, field: Field) -> &Entity<InputState> {
        &self.passwords[field as usize]
    }

    /// The one `input` is.
    fn field_of(&self, input: &Entity<InputState>) -> Option<Field> {
        let mut all = [Field::Current, Field::New, Field::Again].into_iter();
        all.find(|field| self.password(*field) == input)
    }

    /// What was typed. The copy wipes itself.
    pub fn typed(&self, field: Field, cx: &App) -> Zeroizing<String> {
        Zeroizing::new(self.password(field).read(cx).value().to_string())
    }

    pub fn has_something(&self, field: Field, cx: &App) -> bool {
        !self.password(field).read(cx).value().is_empty()
    }

    pub fn order_has_focus(&self, window: &Window, cx: &App) -> bool {
        self.order.read(cx).focus_handle(cx).is_focused(window)
    }

    pub fn has_focus(&self, field: Field, window: &Window, cx: &App) -> bool {
        let input = self.password(field).read(cx);
        input.focus_handle(cx).is_focused(window)
    }

    /// Nobody can read what somebody had made visible.
    pub fn cover(&self, window: &mut Window, cx: &mut App) {
        for input in &self.passwords {
            input.update(cx, |input, cx| input.set_masked(true, window, cx));
        }
    }

    fn wipe(&mut self, window: &mut Window, cx: &mut App) {
        for input in &self.passwords {
            SecretInput::empty(input, window, cx);
        }
        self.guard = None;
        self.unguarded = false;
    }
}

impl SettingsView {
    // ------------------------------------------------- unfold and fold --

    pub(super) fn unfold(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        self.fold(window, cx);
        self.refused = None;
        // A field that listens for a shortcut is unfolded too, in a way, and
        // takes every key.
        shortcuts::cancel(cx);
        let types = step.asks_for_a_password();
        self.step = Some(step);
        if types {
            let field = self.fields.password(Field::Current);
            field.update(cx, |input, cx| input.focus(window, cx));
            // The field of another vault may have had the focus, and then
            // nothing says that it has it.
            self.guard_the_keys(window, cx);
        } else {
            window.focus(&self.asks, cx);
        }
        cx.notify();
    }

    /// Folds what is unfolded and forgets what was typed.
    pub(super) fn fold(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step = None;
        self.wrong = None;
        self.fields.wipe(window, cx);
    }

    /// The same, and the keyboard is where it was before.
    pub(super) fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.step.clone() else {
            return;
        };
        self.fold(window, cx);
        let focus = self.stop(step.stop(), cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Takes an answer to `step`, and returns whether that is what is asked.
    /// A press can come after the question has gone and before the window is
    /// drawn again: the second one of a double click, or one on a page that
    /// has just changed. It answers nothing then.
    pub(super) fn is_answered(
        &mut self,
        step: &Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let asks = self.step.as_ref() == Some(step);
        if asks {
            self.back(window, cx);
        }
        asks
    }

    /// Somebody does something else on the page or minimizes the window, so
    /// they are done with a password field that is still there (rule 4).
    pub(super) fn put_passwords_away(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.step.as_ref().is_some_and(Step::asks_for_a_password) {
            let typed = self.types_a_password(window, cx);
            self.fold(window, cx);
            if typed {
                window.focus(&self.focus, cx);
            }
            cx.notify();
        }
    }

    /// `run`, for a control in another row than the password fields.
    pub(super) fn elsewhere<T>(
        &self,
        cx: &Context<Self>,
        run: impl Fn(T, &mut Window, &mut App) + 'static,
    ) -> impl Fn(T, &mut Window, &mut App) + 'static {
        let this = cx.weak_entity();
        move |what, window, cx| {
            let _ = this.update(cx, |view, cx| view.put_passwords_away(window, cx));
            run(what, window, cx);
        }
    }

    /// Whether what `step` is about is still so.
    pub(super) fn can_unfold(&mut self, step: &Step, cx: &mut Context<Self>) -> bool {
        match step {
            Step::TouchId(vault) => self
                .touch_id_switch(vault, cx)
                .is_some_and(|switch| switch.enabled && !switch.on),
            step => self.is_there(&step.stop(), cx),
        }
    }

    /// Whether the page that is shown has `stop` on it.
    pub(super) fn is_there(&mut self, stop: &Stop, cx: &mut Context<Self>) -> bool {
        match stop {
            Stop::TouchId(vault) => self.touch_id_switch(vault, cx).is_some(),
            Stop::Act(act) => self
                .vault(cx)
                .is_some_and(|facts| facts.page().rows().any(|row| row.acts.contains(act))),
            Stop::Order => {
                self.place == Place::App(Page::Quick)
                    && quick::Facts::read(cx).page().order.is_some()
            }
        }
    }

    /// The switch of `vault`, if its page is shown and has one.
    fn touch_id_switch(
        &mut self,
        vault: &Path,
        cx: &mut Context<Self>,
    ) -> Option<touch_id::Switch> {
        if self.place != Place::App(Page::Locking) {
            return None;
        }
        let switches = self.touch_id(cx).group()?.switches;
        switches.into_iter().find(|switch| switch.path == vault)
    }

    // ------------------------------------------------- the password fields --

    fn on_password_event(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => self.typed(cx),
            // One that is held sends once.
            InputEvent::PressEnter { .. } if key_repeat::is_a_repeat() => {}
            InputEvent::PressEnter { .. } => {
                if let Some(field) = self.fields.field_of(input) {
                    self.send(Pressed::Return(field), window, cx);
                }
            }
            InputEvent::Focus | InputEvent::Blur => self.guard_the_keys(window, cx),
        }
    }

    /// Whoever types has read what was wrong. And a field with something in it
    /// can be what a button has waited for.
    fn typed(&mut self, cx: &mut Context<Self>) {
        self.wrong = None;
        cx.notify();
    }

    /// Keeps the keys from other programs for as long as one of the password
    /// fields has them.
    pub(super) fn guard_the_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asks = self.step.as_ref().is_some_and(Step::asks_for_a_password);
        let types = asks && window.is_window_active() && self.types_a_password(window, cx);
        if !types {
            self.fields.guard = None;
            self.fields.unguarded = false;
        } else if self.fields.guard.is_none() {
            match secure_input::hold(cx) {
                Ok(guard) => {
                    self.fields.guard = Some(guard);
                    self.fields.unguarded = false;
                }
                // There is nothing of the kind here, and the log said so.
                Err(HoldError::Unsupported) => {}
                Err(_) => self.fields.unguarded = true,
            }
        }
        cx.notify();
    }

    /// Whether one of the password fields has the keyboard.
    pub(super) fn types_a_password(&self, window: &Window, cx: &App) -> bool {
        [Field::Current, Field::New, Field::Again]
            .into_iter()
            .any(|field| self.fields.has_focus(field, window, cx))
    }

    /// Nothing happened, and why. What was typed stays, selected, so that the
    /// next key begins anew.
    pub(super) fn is_wrong(
        &mut self,
        field: Option<Field>,
        words: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.wrong = Some(Wrong { field, words });
        self.errors += 1;
        // What is about none of them stands under the last one, and the
        // keyboard stays beside it.
        if let Some(field) = field {
            self.fields.password(field).update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        }
        cx.notify();
    }

    /// What is wrong with `field`, or with none of them alone.
    pub(super) fn wrong_at(&self, field: Option<Field>) -> Option<SharedString> {
        let wrong = self.wrong.as_ref().filter(|wrong| wrong.field == field);
        wrong.map(|wrong| wrong.words.clone())
    }

    /// The number of that error, for [`InView::error`].
    pub(super) fn error_at(&self, field: Option<Field>) -> Option<usize> {
        self.wrong_at(field).map(|_| self.errors)
    }

    pub(super) fn password_field(
        &self,
        id: &'static str,
        field: Field,
        name: SharedString,
        window: &Window,
        cx: &App,
    ) -> AskField {
        let state = self.fields.password(field);
        let input = SecretInput::new(state, true, Some(InputContentType::Password))
            .name(name)
            .framed_elsewhere();
        let input = div().mr(u(-EYE)).child(input);
        AskField::new(id, input)
            .focused(self.fields.has_focus(field, window, cx))
            .hint(SecretInput::turned_away(state, Secret::Password, cx))
    }

    /// That other programs could read along, under the fields.
    pub(super) fn unguarded(&self) -> Option<RowNote> {
        self.fields.unguarded.then(|| {
            let words = tr!("lock.secure_input_refused");
            RowNote::new("unguarded", NoteSign::Attention, words)
        })
    }

    /// Return in one of the fields, or the button beside or under them.
    pub(super) fn send(&mut self, pressed: Pressed, window: &mut Window, cx: &mut Context<Self>) {
        match self.step.clone() {
            Some(Step::TouchId(vault)) => self.turn_on_touch_id(&vault, window, cx),
            Some(Step::NewPassword(vault)) => self.change_password(&vault, pressed, window, cx),
            _ => {}
        }
    }

    // ------------------------------------------------------------ Touch ID --

    pub(super) fn switch_touch_id(
        &mut self,
        vault: &Path,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if on {
            self.unfold(Step::TouchId(vault.to_path_buf()), window, cx);
            return;
        }
        self.put_passwords_away(window, cx);
        let gone = self
            .state
            .update(cx, |state, cx| state.forget_biometric(vault, cx));
        self.refused = (!gone).then(|| Refused::TouchIdOff(vault.to_path_buf()));
        cx.notify();
    }

    fn turn_on_touch_id(&mut self, vault: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let password = self.fields.typed(Field::Current, cx);
        if password.is_empty() {
            let field = Some(Field::Current);
            self.is_wrong(field, touch_id::nothing_typed(), window, cx);
            return;
        }
        let done = self
            .state
            .update(cx, |state, cx| state.turn_on_touch_id(vault, &password, cx));
        match done {
            Ok(()) => self.back(window, cx),
            Err(why) => {
                let field = Some(Field::Current);
                self.is_wrong(field, touch_id::refused(why), window, cx);
            }
        }
    }

    /// The field that turns Touch ID on for `vault`, and what that does.
    pub(super) fn touch_id_step(
        &self,
        vault: &SharedString,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let has_something = self.fields.has_something(Field::Current, cx);
        let send = Button::primary("touch-id-turn-on", touch_id::turn_on())
            .why_not((!has_something).then(touch_id::nothing_typed))
            .on_click(cx.listener(|view, _, window, cx| {
                view.send(Pressed::Button, window, cx);
            }));
        let field = self
            .password_field(
                "touch-id-password",
                Field::Current,
                tr!("glossary.password.master"),
                window,
                cx,
            )
            .error(self.wrong_at(Some(Field::Current)))
            .action(send);
        let field = InView::new(("touch-id-password", 0usize), &self.scroll, field)
            .error(self.error_at(Some(Field::Current)));
        let ask = RowText::new("touch-id-ask", touch_id::ask(vault));
        Unfolds::new(
            "touch-id-step",
            div()
                .pt(u(dimension::SPACE_12))
                .child(field)
                .children(self.unguarded())
                .child(div().pt(u(dimension::SPACE_8)).child(ask)),
        )
    }
}
