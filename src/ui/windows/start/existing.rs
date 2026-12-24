//! The pages for a file that is there already: choosing it, how to get at one
//! that is somewhere else, and its lock screen.
//!
//! The lock screen follows the rules of the one in the main window,
//! `ui::vm::lock`, and unlocks through the same module, `app::unlock`. It has
//! no Touch ID: nothing is stored for a file that was never opened here.

use std::path::{Path, PathBuf};

use gpui::{
    AnyElement, App, Context, Div, Entity, IntoElement as _, ParentElement as _, PathPromptOptions,
    SharedString, Styled as _, Window, div,
};
use gpui_component::input::{InputContentType, InputState};
use zeroize::Zeroizing;

use super::{Page, StartView, below, file_name};
use crate::app::VaultStatus;
use crate::app::start::flow::{FirstStart, Step};
use crate::app::unlock::failure::UnlockFailure;
use crate::app::unlock::password::{self, KeyFile as KeyFileOf};
use crate::platform::secure_input::{self, SecureInputGuard};
use crate::tr;
use crate::ui::ds::components::main_window::{Announcement, VerbTone};
use crate::ui::ds::components::start::{
    DropArea, Hint, Stage as FrameStage, StartFacts, StartFrame, StartPage, WaitingLine,
};
use crate::ui::ds::components::{Button, CapsuleField, Ferris, NoteTone, field_note};
use crate::ui::ds::motion::{self, Input};
use crate::ui::ds::typography::u;
use crate::ui::vm::lock::{Ask, CostOnScreen, Facts, Progress, Sensor, Stage, Way};
use crate::ui::vm::panel::{display_untrusted, vault_name};
use crate::ui::vm::start as vm;
use crate::ui::widgets::secret_input::SecretInput;

/// What the lock screen of the chosen file keeps.
pub(super) struct Lock {
    pub password: Entity<InputState>,
    /// Other programs don't see what is typed while this is held.
    pub secure: Option<SecureInputGuard>,
    /// macOS does not let us hold it, and the page says so.
    refused: bool,
    wrong_passwords: u32,
    cost: Option<CostOnScreen>,
    /// The vault whose header was read.
    checked: Option<PathBuf>,
    opening: bool,
}

impl Lock {
    pub fn new(password: Entity<InputState>) -> Self {
        Self {
            password,
            secure: None,
            refused: false,
            wrong_passwords: 0,
            cost: None,
            checked: None,
            opening: false,
        }
    }

    /// Another page came. The next file begins anew.
    pub fn leave(&mut self) {
        *self = Self::new(self.password.clone());
    }
}

impl StartView {
    pub(super) fn choose_a_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick(
            tr!("start.existing.open"),
            |view, file, cx| view.take_file(file, cx),
            window,
            cx,
        );
    }

    /// Asks macOS for a file. `open` is the word on its button.
    fn pick(
        &mut self,
        open: SharedString,
        then: impl FnOnce(&mut Self, PathBuf, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = self.page;
        let files = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(open),
        });
        cx.spawn_in(window, async move |view, cx| {
            let Ok(Ok(Some(files))) = files.await else {
                return;
            };
            let _ = view.update(cx, |view, cx| {
                // A lock may have come while the dialog was open.
                if let Some(file) = files.into_iter().next()
                    && view.page == page
                {
                    then(view, file, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn open(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let trouble = vm::file_trouble(self.flow(cx));
        let page =
            StartPage::new(tr!("start.existing.title"))
                .lead(tr!("start.existing.text"))
                .child(DropArea::new(
                    tr!("start.existing.drag"),
                    Some(tr!("start.existing.ending")),
                ))
                .children(trouble.map(|trouble| {
                    below(12., Hint::attention("start-trouble", trouble)).pb(u(12.))
                }))
                .child(div().flex_none().h(u(24.)))
                .action(self.main_action(tr!("start.existing.choose"), window, cx))
                .other(self.verb(
                    "start-not-here",
                    tr!("start.existing.not_here"),
                    |view, _, cx| view.act(cx, FirstStart::not_here),
                    cx,
                ));
        StartFrame::new(FrameStage::Low, page)
    }

    pub(super) fn elsewhere(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let paste = self
            .verb(
                "start-link",
                tr!("start.elsewhere.paste_link"),
                |view, _, cx| view.join_one(cx),
                cx,
            )
            .tone(VerbTone::Primary)
            .leads_on();
        let facts = StartFacts::new()
            .fact(
                tr!("start.elsewhere.other_mac.title"),
                tr!("start.elsewhere.other_mac.text"),
            )
            .fact("iCloud Drive\nDropbox", tr!("start.elsewhere.drive.text"))
            .fact(
                "OneDrive\nSharePoint",
                tr!("start.elsewhere.sharepoint.text"),
            )
            .verb(paste);
        let page = StartPage::new(tr!("start.elsewhere.title"))
            .lead(tr!("start.elsewhere.text"))
            .child(facts)
            .action(self.main_action(tr!("start.existing.choose"), window, cx));
        StartFrame::new(FrameStage::Low, page)
    }

    // ------------------------------------------------ the lock screen --

    /// Keeps the lock screen in step with the vault it is about: the header
    /// is read once, and after a refused password the caret is back.
    pub(super) fn lock_follows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Step(Step::Unlock) {
            return;
        }
        let (pending, opening) = {
            let state = self.state.read(cx);
            let opening = matches!(state.vault_status(), VaultStatus::Opening { .. });
            (state.pending_unlock_path(), opening)
        };
        let was_opening = std::mem::replace(&mut self.lock.opening, opening);
        if opening && !was_opening {
            // The field is gone until there is an answer, and Escape still
            // goes back.
            window.focus(&self.focus, cx);
        }
        let Some(vault) = pending else {
            return;
        };
        if was_opening && !opening {
            self.focus_field(&self.lock.password.clone(), window, cx);
        }
        if self.lock.checked.as_ref() != Some(&vault) {
            self.lock.checked = Some(vault.clone());
            password::check_cost(&self.state, vault, cx);
            self.focus_field(&self.lock.password.clone(), window, cx);
        }
        let cost = self.state.read(cx).kdf_confirmation_for_pending();
        let typing = !self.lock.password.read(cx).value().is_empty();
        let now = cx.background_executor().now();
        self.lock.cost = CostOnScreen::next(self.lock.cost.take(), cost, typing, now);
    }

    /// Other programs don't see the keys while the caret is in the field.
    pub(super) fn secure_input_follows(&mut self, window: &Window, cx: &mut Context<Self>) {
        let needed = self.page == Page::Step(Step::Unlock)
            && window.is_window_active()
            && Self::is_focused(&self.lock.password, window, cx);
        if !needed {
            self.lock.secure = None;
        } else if self.lock.secure.is_none() {
            let held = secure_input::hold(cx);
            let unsupported = matches!(held, Err(secure_input::HoldError::Unsupported));
            self.lock.refused = held.is_err() && !unsupported;
            self.lock.secure = held.ok();
        }
    }

    pub(super) fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (path, key_file) = {
            let state = self.state.read(cx);
            (state.pending_unlock_path(), state.pending_unlock_keyfile())
        };
        let Some(path) = path else {
            return;
        };
        let password = Zeroizing::new(self.lock.password.read(cx).value().to_string());
        if password.is_empty() && key_file.is_none() {
            self.state.update(cx, |state, cx| {
                state.set_unlock_error(UnlockFailure::NothingEntered, cx);
            });
            self.focus_field(&self.lock.password.clone(), window, cx);
            return;
        }
        // The password stays in the field, and the question on the page.
        let by_key = motion::last_input(cx) == Input::Keyboard;
        let now = cx.background_executor().now();
        let read = self
            .lock
            .cost
            .as_mut()
            .is_none_or(|cost| !by_key || cost.takes_key(true, now));
        if !read {
            return;
        }
        password::allow_pending_cost(&self.state, cx);
        self.lock.password.update(cx, |field, cx| {
            field.set_masked(true, window, cx);
            field.set_value("", window, cx);
        });
        let attempt = self.state.update(cx, |state, cx| {
            state.begin_open(path.clone(), cx);
            state.open_attempt()
        });
        let key_file = match key_file {
            None => KeyFileOf::LookForIt,
            chosen => KeyFileOf::Chosen(chosen),
        };
        let opening = password::open(path, password, key_file, cx);
        let state = self.state.downgrade();
        cx.spawn(async move |view, cx| {
            let opened = opening.await;
            let answer = state
                .update(cx, |state, cx| opened.show_in(state, attempt, cx))
                .unwrap_or_default();
            if answer.wrong_password {
                let _ = view.update(cx, |view, cx| {
                    view.lock.wrong_passwords += 1;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn choose_a_key_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick(
            tr!("start.place.other.choose"),
            |view, file, cx| {
                view.state
                    .update(cx, |state, cx| state.set_unlock_keyfile(Some(file), cx));
            },
            window,
            cx,
        );
    }

    fn lock_stage(&self, window: &Window, cx: &App) -> Stage {
        let state = self.state.read(cx);
        let prompt = state.unlock_prompt();
        let focused = Self::is_focused(&self.lock.password, window, cx);
        Facts {
            progress: if self.lock.opening {
                Progress::Opening
            } else {
                Progress::Idle
            },
            file_missing: false,
            enrolled: false,
            password_is_new: false,
            sensor: Sensor::Missing,
            mac_password_allowed: false,
            cost: prompt.as_ref().and_then(|prompt| prompt.kdf_confirmation),
            failure: prompt.as_ref().and_then(|prompt| prompt.error),
            touch_id_failure: None,
            touch_id_kept: false,
            saved_password_outdated: false,
            vault: prompt
                .as_ref()
                .map(|prompt| vault_name(&prompt.path))
                .unwrap_or_default(),
            wrong_passwords: self.lock.wrong_passwords,
            password_wanted: true,
            key_file_wanted: false,
            key_file_known: prompt.is_some_and(|prompt| prompt.keyfile.is_some()),
            password_focused: focused,
            caps_lock: window.capslock().on,
        }
        .stage()
    }

    pub(super) fn locked(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let flow = self.flow(cx);
        let file = flow.chosen().unwrap_or(Path::new("")).to_path_buf();
        let joined = flow.is_joining();
        let opened = self.service.read(cx).opened();
        let through_a_copy = opened.is_some_and(|opened| opened != file);
        let (title, lead) = if joined {
            (vault_name(&file), tr!("join.its_password"))
        } else {
            (
                display_untrusted(file_name(&file)),
                vm::stays_there(&file, flow.folders(), through_a_copy),
            )
        };
        let page = StartPage::new(title).under_ferris().lead(lead);
        let is_here = self.state.read(cx).current_vault_path().is_some();
        let page = if is_here {
            match self.lock_stage(window, cx) {
                Stage::Opening | Stage::Confirm(_) => page.child(waits(tr!("lock.opening"))),
                Stage::Unusable { why, .. } => page
                    .child(note("start-error", NoteTone::Error, why, cx))
                    .child(centered(self.verb(
                        "start-other-file",
                        tr!("start.existing.choose"),
                        |view, window, cx| view.choose_a_file(window, cx),
                        cx,
                    ))),
                Stage::Ask(ask) => self.password_way(page, &ask, window, cx),
            }
        } else {
            page.child(waits(tr!("start.existing.on_its_way")))
        };
        StartFrame::new(FrameStage::Asleep, page)
            .scene(Ferris::asleep().on_the_ground().width(200.))
    }

    fn password_way(
        &self,
        page: StartPage,
        ask: &Ask,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> StartPage {
        let allows_cost = ask.cost.is_some();
        let field = ask.password;
        let send = Button::large("start-unlock", Way::MasterPassword.button(allows_cost))
            .default_button()
            .on_click(cx.listener(|view, _, window, cx| view.unlock(window, cx)));
        let input = SecretInput::new(&self.lock.password, true, Some(InputContentType::Password))
            .name(tr!("glossary.password.master"))
            .framed_elsewhere();
        let capsule = CapsuleField::new(input)
            .focused(Self::is_focused(&self.lock.password, window, cx))
            .error(field.is_some_and(|field| field.wrong))
            .action(send);
        let state = self.state.read(cx);
        let prompt = state.unlock_prompt();
        let yubikey = prompt
            .as_ref()
            .and_then(|prompt| vm::may_be_a_yubikey(prompt.error.as_ref()?));
        let key_file = prompt.and_then(|prompt| prompt.keyfile);
        let mut notes: Vec<AnyElement> = Vec::new();
        let mut say = |id, tone, text: SharedString| {
            notes.push(field_note(id, tone, text, cx).into_any_element());
        };
        if field.is_some_and(|field| field.caps_lock) {
            say("start-caps", NoteTone::Attention, tr!("lock.caps_lock"));
        }
        if self.lock.refused {
            say(
                "start-secure",
                NoteTone::Attention,
                tr!("lock.secure_input_refused"),
            );
        }
        if let Some(error) = ask.error.clone() {
            say("start-error", NoteTone::Error, error);
        }
        if let Some(yubikey) = yubikey {
            say("start-yubikey", NoteTone::Hint, yubikey);
        }
        if let Some(key_file) = &key_file {
            let name = display_untrusted(file_name(key_file));
            let label = tr!("lock.key_file.label");
            say(
                "start-key-file-name",
                NoteTone::Hint,
                format!("{label}: {name}").into(),
            );
        }
        let cost = ask.cost.as_ref().map(|cost| {
            div().pb(u(12.)).child(Hint::attention_to(
                "start-cost",
                cost.sentence.clone(),
                Some(cost.exact.clone()),
            ))
        });
        let key_file_verb = self.verb(
            "start-key-file",
            tr!("start.existing.key_file"),
            |view, window, cx| view.choose_a_key_file(window, cx),
            cx,
        );
        // VoiceOver says at once what went wrong. It is still on the field.
        let wrong =
            (ask.error.clone()).map(|error| Announcement::new("start-error-said", error).at_once());
        page.children(cost)
            .children(wrong)
            .child(capsule)
            .children((!notes.is_empty()).then(|| {
                div()
                    .flex_none()
                    .pt(u(8.))
                    .px(u(18.))
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .children(notes)
            }))
            .child(centered(key_file_verb))
    }
}

/// One line where the field was.
fn waits(says: SharedString) -> Div {
    centered(WaitingLine::new(says, ""))
}

fn note(id: &'static str, tone: NoteTone, text: SharedString, cx: &App) -> Div {
    div()
        .flex_none()
        .px(u(18.))
        .child(field_note(id, tone, text, cx))
}

fn centered(what: impl gpui::IntoElement) -> Div {
    div()
        .flex_none()
        .pt(u(12.))
        .flex()
        .justify_center()
        .child(what)
}
