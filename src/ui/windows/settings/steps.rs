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

use super::{SettingsView, Stop};
use crate::platform::secure_input::{self, HoldError, SecureInputGuard};
use crate::tr;
use crate::ui::ds::components::Button;
use crate::ui::ds::components::settings::{AskField, NoteSign, RowNote, RowText, Unfolds};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::settings::new_password::Field;
use crate::ui::vm::settings::touch_id;
use crate::ui::vm::settings::vault::Act;
use crate::ui::widgets::SecretInput;

/// How far the eye of a password field goes towards the edge, in points. The
/// Kit leaves room there for an edge of its own.
const EYE: f32 = 18.;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// The master password, to turn Touch ID on for the vault at a path.
    TouchId(PathBuf),
    NewPassword,
    Disconnect,
    Remove,
    Cost,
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
            Self::NewPassword => Stop::Act(Act::ChangePassword),
            Self::Disconnect => Stop::Act(Act::Disconnect),
            Self::Remove => Stop::Act(Act::Remove),
            Self::Cost => Stop::Act(Act::LookAtCost),
            Self::Order { .. } => Stop::Order,
        }
    }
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

    /// What was typed. The copy wipes itself.
    pub fn typed(&self, field: Field, cx: &App) -> Zeroizing<String> {
        Zeroizing::new(self.password(field).read(cx).value().to_string())
    }

    pub fn order_has_focus(&self, window: &Window, cx: &App) -> bool {
        self.order.read(cx).focus_handle(cx).is_focused(window)
    }

    fn has_focus(&self, field: Field, window: &Window, cx: &App) -> bool {
        let input = self.password(field).read(cx);
        input.focus_handle(cx).is_focused(window)
    }

    fn wipe(&mut self, window: &mut Window, cx: &mut App) {
        for input in &self.passwords {
            input.update(cx, |input, cx| {
                input.set_masked(true, window, cx);
                input.set_value("", window, cx);
            });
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
        match &step {
            Step::TouchId(_) | Step::NewPassword => self
                .fields
                .password(Field::Current)
                .update(cx, |input, cx| input.focus(window, cx)),
            Step::Disconnect | Step::Remove | Step::Cost | Step::Order { .. } => {
                window.focus(&self.asks, cx);
            }
        }
        self.step = Some(step);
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

    /// Whether what `step` is about is still so.
    pub(super) fn can_unfold(&mut self, step: &Step, cx: &mut Context<Self>) -> bool {
        match step {
            Step::TouchId(vault) => {
                let facts = self.touch_id(cx);
                let mut vaults = facts.vaults.iter();
                vaults.any(|known| known.path == *vault && known.open && !known.on)
            }
            step => self.is_there(&step.stop(), cx),
        }
    }

    /// Whether the page that is shown has `stop` on it.
    pub(super) fn is_there(&mut self, stop: &Stop, cx: &mut Context<Self>) -> bool {
        match stop {
            Stop::TouchId(vault) => {
                let facts = self.touch_id(cx);
                facts.vaults.iter().any(|known| known.path == *vault)
            }
            Stop::Act(act) => self
                .vault(cx)
                .is_some_and(|facts| facts.page().rows().any(|row| row.acts.contains(act))),
            Stop::Order => {
                let page = crate::ui::vm::settings::quick::Facts::read(cx).page();
                page.order.is_some()
            }
        }
    }

    // ------------------------------------------------- the password fields --

    fn on_password_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => self.typed(cx),
            InputEvent::PressEnter { .. } => self.send(window, cx),
            InputEvent::Focus | InputEvent::Blur => self.guard_the_keys(window, cx),
        }
    }

    /// Whoever types has read what was wrong.
    fn typed(&mut self, cx: &mut Context<Self>) {
        if self.wrong.take().is_some() {
            cx.notify();
        }
    }

    /// Keeps the keys from other programs for as long as one of the password
    /// fields has them.
    pub(super) fn guard_the_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asks = matches!(self.step, Some(Step::TouchId(_) | Step::NewPassword));
        let types = asks
            && window.is_window_active()
            && [Field::Current, Field::New, Field::Again]
                .into_iter()
                .any(|field| self.fields.has_focus(field, window, cx));
        if !types {
            self.fields.guard = None;
            self.fields.unguarded = false;
        } else if self.fields.guard.is_none() {
            match secure_input::hold(cx) {
                Ok(guard) => self.fields.guard = Some(guard),
                // There is nothing of the kind here, and the log said so.
                Err(HoldError::Unsupported) => {}
                Err(_) => self.fields.unguarded = true,
            }
        }
        cx.notify();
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
        let input = self.fields.password(field.unwrap_or(Field::Current));
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }

    /// What is wrong with `field`, or with none of them alone.
    pub(super) fn wrong_at(&self, field: Option<Field>) -> Option<SharedString> {
        let wrong = self.wrong.as_ref().filter(|wrong| wrong.field == field);
        wrong.map(|wrong| wrong.words.clone())
    }

    pub(super) fn password_field(
        &self,
        id: &'static str,
        field: Field,
        name: SharedString,
        window: &Window,
        cx: &App,
    ) -> AskField {
        let input = SecretInput::new(
            self.fields.password(field),
            true,
            Some(InputContentType::Password),
        )
        .name(name)
        .framed_elsewhere();
        let input = div().mr(u(-EYE)).child(input);
        AskField::new(id, input).focused(self.fields.has_focus(field, window, cx))
    }

    /// That other programs could read along, under the fields.
    pub(super) fn unguarded(&self) -> Option<RowNote> {
        self.fields.unguarded.then(|| {
            let words = tr!("lock.secure_input_refused");
            RowNote::new("unguarded", NoteSign::Attention, words)
        })
    }

    /// Return in one of the fields, or the button beside or under them.
    pub(super) fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.step.clone() {
            Some(Step::TouchId(vault)) => self.turn_on_touch_id(&vault, window, cx),
            Some(Step::NewPassword) => self.change_password(window, cx),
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
        let gone = self
            .state
            .update(cx, |state, cx| state.forget_biometric(vault, cx));
        self.refused = (!gone).then(|| {
            let stop = Stop::TouchId(vault.to_path_buf());
            (stop, touch_id::not_turned_off())
        });
        cx.notify();
    }

    fn turn_on_touch_id(&mut self, vault: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let password = self.fields.typed(Field::Current, cx);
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
        let send = Button::primary("touch-id-turn-on", touch_id::turn_on())
            .on_click(cx.listener(|view, _, window, cx| view.send(window, cx)));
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
