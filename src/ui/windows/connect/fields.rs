//! The fields of the pages about a file that is there already: the password of that
//! file, a link, and the search in a list.
//!
//! The password is a master password. It is gone with its page, with a lock and with
//! the window, and other programs do not see the keys while somebody types it.

use gpui::{App, AppContext as _, Context, Entity, ScrollHandle, Subscription, Window};
use gpui_component::input::{InputEvent, InputState};
use zeroize::Zeroizing;

use super::{At, ConnectView, JoinPage, Steps, TherePage};
use crate::app::Held;
use crate::platform::secure_input::{self, HoldError, SecureInputGuard};
use crate::platform::{key_repeat, minimized};
use crate::tr;
use crate::ui::ds::components::start::show_vault;
use crate::ui::widgets::secret_input::SecretInput;

pub(super) struct Fields {
    pub password: Entity<InputState>,
    pub link: Entity<InputState>,
    pub search: Entity<InputState>,
    /// Where the list is.
    pub list: ScrollHandle,
    guard: Option<SecureInputGuard>,
    /// macOS does not keep the keys from other programs, and the page says so.
    pub is_unguarded: bool,
}

impl Fields {
    pub fn new(window: &mut Window, cx: &mut Context<ConnectView>) -> (Self, [Subscription; 3]) {
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        SecretInput::made_masked(&password, cx);
        let [link, search] = [(); 2].map(|()| cx.new(|cx| InputState::new(window, cx)));
        search.update(cx, |search, cx| {
            search.set_placeholder(tr!("join.which.search"), window, cx);
        });
        let follows = [&password, &link, &search]
            .map(|field| cx.subscribe_in(field, window, ConnectView::field_changed));
        let fields = Self {
            password,
            link,
            search,
            list: ScrollHandle::new(),
            guard: None,
            is_unguarded: false,
        };
        (fields, follows)
    }

    pub fn any_has_the_caret(&self, window: &Window, cx: &App) -> bool {
        [&self.password, &self.link, &self.search]
            .iter()
            .any(|field| ConnectView::has_the_caret(field, window, cx))
    }

    pub fn has_a_password(&self, cx: &App) -> bool {
        !self.password.read(cx).value().is_empty()
    }
}

impl ConnectView {
    /// A page has come. The password of the one before is gone, and the caret is where
    /// somebody types next.
    pub(super) fn fields_follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forgets_the_password(window, cx);
        self.fields.is_unguarded = false;
        let fill = |field: &Entity<InputState>, text: &str, window: &mut Window, cx: &mut App| {
            if &*field.read(cx).value() != text {
                field.update(cx, |field, cx| field.set_value(text.to_owned(), window, cx));
            }
        };
        let typed = self.join(cx).map(|join| join.typed().to_owned());
        let search = self.join(cx).map(|join| join.search().to_owned());
        match self.at {
            At::Which(JoinPage::Link) => {
                fill(&self.fields.link, &typed.unwrap_or_default(), window, cx);
            }
            At::Which(JoinPage::Which) => {
                fill(&self.fields.search, &search.unwrap_or_default(), window, cx);
            }
            _ => {}
        }
        self.types_next(window, cx);
        self.guard_the_keys(window, cx);
    }

    /// The caret goes where somebody types on this page.
    pub(super) fn types_next(&self, window: &mut Window, cx: &mut Context<Self>) {
        let field = match self.at {
            At::There(TherePage::DoesNotOpen) => &self.fields.password,
            At::Which(JoinPage::Link) => &self.fields.link,
            At::Which(JoinPage::Which) => &self.fields.search,
            _ => return window.focus(&self.focus, cx),
        };
        field.update(cx, |field, cx| field.focus(window, cx));
    }

    fn field_changed(
        &mut self,
        field: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pressed_too_soon &= !matches!(event, InputEvent::Change);
        match event {
            InputEvent::Change if *field == self.fields.password => self.password_changed(cx),
            InputEvent::Change => {
                let text = field.read(cx).value().to_string();
                let is_link = *field == self.fields.link;
                self.which_act(cx, |join| {
                    match is_link {
                        true => join.type_link(&text),
                        false => join.type_search(&text),
                    }
                    None
                });
                if !is_link && let Some(chosen) = self.join(cx).map(|join| join.chosen()) {
                    self.fields.list.scroll_to_item(chosen);
                }
            }
            // One press is one step, however long it is held.
            InputEvent::PressEnter { .. } if key_repeat::is_a_repeat() => {}
            InputEvent::PressEnter { .. } => self.goes_on(window, cx),
            InputEvent::Focus | InputEvent::Blur => self.guard_the_keys(window, cx),
        }
        cx.notify();
    }

    /// Whoever types has read what was wrong, and does not wait for an answer about
    /// what stood there before.
    fn password_changed(&mut self, cx: &mut Context<Self>) {
        let is_typed = self.fields.has_a_password(cx);
        self.state.update(cx, |state, cx| {
            state.set_held(Held::ForTheFileThere, is_typed, cx);
            state.held_changed(Held::ForTheFileThere);
        });
        self.no_check(cx);
    }

    pub(super) fn no_check(&mut self, cx: &mut Context<Self>) {
        self.there_act(cx, |there| {
            there.no_check();
            None
        });
    }

    /// "Check".
    pub(super) fn check(&self, cx: &mut Context<Self>) {
        let password = Zeroizing::new(self.fields.password.read(cx).value().to_string());
        if !password.is_empty()
            && let Steps::There { there, .. } = &self.steps
        {
            there.update(cx, |there, cx| there.check(&password, cx));
        }
    }

    /// Keeps the keys from other programs while the field for the password has them.
    pub(super) fn guard_the_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let types = self.at == At::There(TherePage::DoesNotOpen)
            && window.is_window_active()
            && Self::has_the_caret(&self.fields.password, window, cx);
        if !types {
            self.fields.guard = None;
            self.fields.is_unguarded = false;
        } else if self.fields.guard.is_none() {
            let held = secure_input::hold(cx);
            self.fields.is_unguarded = !matches!(held, Ok(_) | Err(HoldError::Unsupported));
            self.fields.guard = held.ok();
        }
        cx.notify();
    }

    pub(super) fn has_the_caret(field: &Entity<InputState>, window: &Window, cx: &App) -> bool {
        use gpui::Focusable as _;
        field.read(cx).focus_handle(cx).is_focused(window)
    }

    /// Whether the window is in the Dock. If it is, the password goes.
    pub(super) fn is_in_the_dock(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_there = minimized::is_minimized(&self.name);
        if is_there {
            self.goes_to_the_dock(window, cx);
        }
        is_there
    }

    /// Nobody looks a password up there. A try that runs goes on.
    pub(super) fn goes_to_the_dock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forgets_the_password(window, cx);
        if !self.is_checking(cx) {
            self.no_check(cx);
        }
        cx.notify();
    }

    /// Another window is in front, maybe the one where somebody looks it up.
    pub(super) fn covers_the_password(&self, window: &mut Window, cx: &mut Context<Self>) {
        let field = &self.fields.password;
        field.update(cx, |field, cx| field.set_masked(true, window, cx));
    }

    /// Nothing that was typed for the file is left.
    pub(super) fn forgets_the_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        SecretInput::empty(&self.fields.password, window, cx);
        self.fields.guard = None;
        self.state.update(cx, |state, cx| {
            state.set_held(Held::ForTheFileThere, false, cx);
        });
    }

    // The list.

    /// The arrows go through the list while the caret stays in the search.
    pub(super) fn moves_in_the_list(&mut self, down: bool, cx: &mut Context<Self>) -> bool {
        let Some(join) = self.join(cx).filter(|join| join.page() == JoinPage::Which) else {
            return false;
        };
        let by = if down { 1 } else { -1 };
        if let Some(next) = join.chosen().checked_add_signed(by)
            && next < join.choices().len()
        {
            self.chooses_in_the_list(next, cx);
        }
        true
    }

    pub(super) fn chooses_in_the_list(&mut self, n: usize, cx: &mut Context<Self>) {
        self.which_act(cx, |join| {
            join.choose(n);
            None
        });
        show_vault(&self.fields.list, n);
    }
}
