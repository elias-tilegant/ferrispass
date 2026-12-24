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

use super::{Page, StartView, below, empty, file_name};
use crate::app::VaultStatus;
use crate::app::start::flow::{FirstStart, Step};
use crate::app::unlock::failure::UnlockFailure;
use crate::app::unlock::password::{self, KeyFile as KeyFileOf};
use crate::keepass::limits::KdfCost;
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
use crate::ui::vm::panel::display_untrusted;
use crate::ui::vm::start as vm;
use crate::ui::widgets::secret_input::SecretInput;

/// What the lock screen of the chosen file keeps.
pub(super) struct Lock {
    pub password: Entity<InputState>,
    /// Other programs don't see what is typed while this is held.
    pub secure: Option<SecureInputGuard>,
    /// macOS does not let us hold it, and the page says so.
    refused: bool,
    pub wrong_passwords: u32,
    cost: Option<CostOnScreen>,
    /// The cost the page has asked about. No other one is allowed.
    asked: Option<KdfCost>,
    /// The vault whose header was read.
    checked: Option<PathBuf>,
    /// The field for the password is on the page.
    asks: bool,
    /// What somebody said about a key file, or that there is none. Until then
    /// it is the one beside the vault, if there is one.
    key_file: Option<Option<PathBuf>>,
}

impl Lock {
    pub fn new(password: Entity<InputState>) -> Self {
        Self {
            password,
            secure: None,
            refused: false,
            wrong_passwords: 0,
            cost: None,
            asked: None,
            checked: None,
            asks: false,
            key_file: None,
        }
    }

    /// The window was in the background, where nobody reads.
    pub fn back_in_front(&mut self, cx: &App) {
        if let Some(cost) = &mut self.cost {
            cost.back_in_front(cx.background_executor().now());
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
            |view, file, _, cx| view.take_file(file, cx),
            window,
            cx,
        );
    }

    /// Instead of the one on the lock screen, which cannot be opened.
    fn choose_instead(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick(
            tr!("start.existing.open"),
            |view, file, _, cx| {
                view.service
                    .update(cx, |service, cx| service.take_instead(file, cx));
            },
            window,
            cx,
        );
    }

    /// Asks macOS for a file. `open` is the word on its button.
    fn pick(
        &mut self,
        open: SharedString,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let visit = self.visit;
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
            let _ = view.update_in(cx, |view, window, cx| {
                // Another page, a lock or another file may have come.
                if let Some(file) = files.into_iter().next()
                    && view.visit == visit
                {
                    then(view, file, window, cx);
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
                .children(trouble.clone().map(|trouble| {
                    below(12., Hint::attention("start-trouble", trouble)).pb(u(12.))
                }))
                .child(div().flex_none().h(u(24.)))
                .went_wrong(trouble)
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

    /// Whether the page is about the password now. It is not while the file
    /// is on its way or opens, nor for one that is no vault.
    fn wants_a_password(&self, window: &Window, cx: &App) -> bool {
        self.page == Page::Step(Step::Unlock)
            && self.is_here(cx)
            && matches!(self.lock_stage(window, cx), Stage::Ask(_))
    }

    /// Whether the field for it can be seen as well. It cannot under another
    /// file that is held over the window. The caret, the protection of what
    /// is typed and Return all depend on this.
    fn asks_for_password(&self, window: &Window, cx: &App) -> bool {
        self.held.is_none() && self.wants_a_password(window, cx)
    }

    /// Whether the file is on this Mac.
    fn is_here(&self, cx: &App) -> bool {
        self.state.read(cx).current_vault_path().is_some()
    }

    /// Keeps the lock screen in step with the vault it is about: the header
    /// is read once, and the caret is in the field whenever that comes.
    pub(super) fn lock_follows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asks = self.asks_for_password(window, cx);
        let asked = std::mem::replace(&mut self.lock.asks, asks);
        if asks && !asked {
            self.focus_field(&self.lock.password.clone(), window, cx);
        }
        self.secure_input_follows(window, cx);
        if self.page != Page::Step(Step::Unlock) {
            return;
        }
        let Some(vault) = self.state.read(cx).pending_unlock_path() else {
            return;
        };
        if self.lock.checked.as_ref() != Some(&vault) {
            self.lock.checked = Some(vault.clone());
            password::check_cost(&self.state, vault, cx);
        }
        let cost = self.state.read(cx).kdf_confirmation_for_pending();
        let typing = !self.lock.password.read(cx).value().is_empty();
        let now = cx.background_executor().now();
        self.lock.cost = CostOnScreen::next(self.lock.cost.take(), cost, typing, now);
    }

    /// Other programs don't see the keys while the caret is in the field.
    pub(super) fn secure_input_follows(&mut self, window: &Window, cx: &mut Context<Self>) {
        let needed = self.asks_for_password(window, cx)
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
        if !self.asks_for_password(window, cx) {
            return;
        }
        let Some(path) = self.state.read(cx).pending_unlock_path() else {
            return;
        };
        let key_file = self.key_file(cx);
        let password = Zeroizing::new(self.lock.password.read(cx).value().to_string());
        if password.is_empty() && key_file.is_none() {
            self.state.update(cx, |state, cx| {
                state.set_unlock_error(UnlockFailure::NothingEntered, cx);
            });
            self.focus_field(&self.lock.password.clone(), window, cx);
            return;
        }
        // The password stays in the field, and the question on the page. One
        // that came up since the page was drawn has not been read by anybody.
        let cost = self.state.read(cx).kdf_confirmation_for_pending();
        if cost.is_some() && cost != self.lock.asked {
            return;
        }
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
        empty(&self.lock.password.clone(), window, cx);
        let attempt = self.state.update(cx, |state, cx| {
            state.begin_open(path.clone(), cx);
            state.open_attempt()
        });
        // The one the page names, and no other.
        let opening = password::open(&self.state, path, password, KeyFileOf::Chosen(key_file), cx);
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

    pub(super) fn choose_a_key_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick(
            tr!("start.place.other.choose"),
            |view, file, window, cx| view.use_key_file(Some(file), window, cx),
            window,
            cx,
        );
    }

    /// Kept here and not in the state, which goes back to the one beside the
    /// vault after a password that does not fit.
    ///
    /// The vault may have opened while somebody was choosing, or turned out to
    /// be none. Then there is nothing the key file could be for.
    pub(super) fn use_key_file(
        &mut self,
        file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.wants_a_password(window, cx) {
            return;
        }
        self.lock.key_file = Some(file);
        self.state
            .update(cx, |state, cx| state.clear_unlock_error(cx));
        // The password comes next, and the button that was pressed is gone.
        self.focus_field(&self.lock.password.clone(), window, cx);
        cx.notify();
    }

    /// The key file that goes with the password. The page names it.
    pub(super) fn key_file(&self, cx: &App) -> Option<PathBuf> {
        let beside_the_vault = || self.state.read(cx).pending_unlock_keyfile();
        self.lock.key_file.clone().unwrap_or_else(beside_the_vault)
    }

    fn lock_stage(&self, window: &Window, cx: &App) -> Stage {
        let state = self.state.read(cx);
        let prompt = state.unlock_prompt();
        let focused = Self::is_focused(&self.lock.password, window, cx);
        Facts {
            progress: if matches!(state.vault_status(), VaultStatus::Opening { .. }) {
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
                .map(|prompt| vm::name_of_the_vault(&prompt.path))
                .unwrap_or_default(),
            wrong_passwords: self.lock.wrong_passwords,
            password_wanted: true,
            key_file_wanted: false,
            key_file_known: self.key_file(cx).is_some(),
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
            (vm::name_of_the_vault(&file), tr!("join.its_password"))
        } else {
            (
                display_untrusted(file_name(&file)),
                vm::stays_there(&file, flow.folders(), through_a_copy),
            )
        };
        let page = StartPage::new(title).under_ferris().lead(lead);
        self.lock.asked = self.state.read(cx).kdf_confirmation_for_pending();
        let page = if self.is_here(cx) {
            match self.lock_stage(window, cx) {
                Stage::Opening | Stage::Confirm(_) => page.child(waits(tr!("lock.opening"))),
                Stage::Unusable { why, .. } => page
                    .child(note("start-error", NoteTone::Error, why, cx))
                    .child(centered(self.verb(
                        "start-other-file",
                        tr!("start.existing.choose"),
                        |view, window, cx| view.choose_instead(window, cx),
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
        let key_file = self.key_file(cx);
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
        let key_file_verb = if key_file.is_some() {
            self.verb(
                "start-no-key-file",
                tr!("start.existing.no_key_file"),
                |view, window, cx| view.use_key_file(None, window, cx),
                cx,
            )
        } else {
            self.verb(
                "start-key-file",
                tr!("start.existing.key_file"),
                |view, window, cx| view.choose_a_key_file(window, cx),
                cx,
            )
        };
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
