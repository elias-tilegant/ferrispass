//! The pages for a file that is there already: choosing it, how to get at one
//! that is somewhere else, and its lock screen.
//!
//! The lock screen follows the rules of the one in the main window,
//! `ui::vm::lock`, and unlocks through the same module, `app::unlock`. It has
//! no Touch ID: nothing is stored for a file that was never opened here. Which
//! vault it is about, and what is wrong with it, the service says.

use std::path::{Path, PathBuf};

use gpui::{
    AnyElement, App, Context, Div, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, PathPromptOptions, SharedString, Styled as _, Window, div,
};
use gpui_component::input::{InputContentType, InputState};
use zeroize::Zeroizing;

use super::{Page, StartView, file_name};
use crate::app::services::first_start::FirstStartService;
use crate::app::start::flow::{FirstStart, Step};
use crate::app::start::purpose::Purpose;
use crate::app::unlock::failure::UnlockFailure;
use crate::keepass::limits::KdfCost;
use crate::tr;
use crate::ui::ds::components::main_window::{Announcement, VerbTone};
use crate::ui::ds::components::start::{
    DropArea, Hint, Stage as FrameStage, StartFacts, StartFrame, StartPage, WaitingLine,
};
use crate::ui::ds::components::{
    Button, CapsuleField, Ferris, FerrisMoment, No, NoteTone, field_note,
};
use crate::ui::ds::motion::{self, Input};
use crate::ui::ds::typography::u;
use crate::ui::vm::lock::{Ask, CostOnScreen, Facts, Figure, Progress, Sensor, Stage, Way};
use crate::ui::vm::panel::{display_untrusted, vault_name};
use crate::ui::vm::start as vm;
use crate::ui::widgets::key_file::{KeyFileOnItsWay, key_file_notes, ways_on};
use crate::ui::widgets::secret_input::{Secret, SecretInput};

/// What the lock screen of the chosen file keeps.
pub(super) struct Lock {
    pub password: Entity<InputState>,
    pub wrong_passwords: u32,
    /// What Ferris says to the last one, until somebody types again.
    no: Option<No>,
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
    /// One that somebody chooses in the dialog of macOS or has just dropped. It is
    /// for this page and ends with it.
    next_key_file: Option<KeyFileOnItsWay>,
}

impl Lock {
    pub fn new(password: Entity<InputState>) -> Self {
        Self {
            password,
            wrong_passwords: 0,
            no: None,
            cost: None,
            asked: None,
            checked: None,
            asks: false,
            key_file: None,
            next_key_file: None,
        }
    }

    /// The window was in the background, where nobody reads.
    pub fn back_in_front(&mut self, cx: &App) {
        if let Some(cost) = &mut self.cost {
            cost.back_in_front(cx.background_executor().now());
        }
    }

    /// Somebody types again: he sleeps on. Whether he had said anything.
    pub fn stops_saying_no(&mut self) -> bool {
        self.no.take().is_some()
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
        let flow = self.flow(cx);
        let trouble = vm::file_trouble(flow);
        let is_first = flow.purpose() == Purpose::First;
        let page = StartPage::new(tr!("start.existing.title"))
            .lead(tr!("start.existing.text"))
            .child_that_fills(DropArea::new(
                tr!("start.existing.drag"),
                Some(tr!("start.existing.ending")),
            ))
            .maybe_below(
                12.,
                trouble.clone().map(|trouble| {
                    let hint = Hint::attention("start-trouble", trouble);
                    div().pb(u(12.)).child(hint)
                }),
            )
            .child(div().flex_none().h(u(24.)))
            .went_wrong(trouble)
            .action(self.main_action(tr!("start.existing.choose"), window, cx));
        let page = if is_first {
            page.other(self.verb(
                "start-not-here",
                tr!("start.existing.not_here"),
                |view, _, cx| view.act(cx, FirstStart::not_here),
                cx,
            ))
        } else {
            page
        };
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
            .facts(facts)
            .action(self.main_action(tr!("start.existing.choose"), window, cx));
        StartFrame::new(FrameStage::Low, page)
    }

    // ------------------------------------------------ the lock screen --

    /// Whether the page is about the password now. It is not while the file
    /// is on its way or opens, nor for one that is no vault.
    pub(super) fn wants_a_password(&self, window: &Window, cx: &App) -> bool {
        self.page == Page::Step(Step::Unlock)
            && self.service.read(cx).is_here(cx)
            && matches!(self.lock_facts(window, cx).stage(), Stage::Ask(_))
    }

    /// Whether the field for it can be seen as well. It cannot under another
    /// file that is held over the window. The caret, the protection of what
    /// is typed and Return all depend on this.
    pub(super) fn asks_for_password(&self, window: &Window, cx: &App) -> bool {
        self.held.is_none() && self.wants_a_password(window, cx)
    }

    /// Keeps the lock screen in step with the vault it is about: the header
    /// is read once, and the caret is in the field whenever that comes. A key
    /// file that is on its way ends, with its dialog, once the page takes none.
    pub(super) fn lock_follows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lock.next_key_file.is_some() && !self.wants_a_password(window, cx) {
            self.lock.next_key_file = None;
        }
        let asks = self.asks_for_password(window, cx);
        let asked = std::mem::replace(&mut self.lock.asks, asks);
        if asks && !asked {
            self.focus_field(&self.lock.password.clone(), window, cx);
        }
        self.secure_input_follows(window, cx);
        if self.page != Page::Step(Step::Unlock) {
            return;
        }
        let Some(prompt) = self.service.read(cx).prompt(cx) else {
            return;
        };
        if self.lock.checked.as_ref() != Some(&prompt.path) {
            self.lock.checked = Some(prompt.path);
            self.service.update(cx, FirstStartService::check_cost);
        }
        let prompt = self.service.read(cx).prompt(cx);
        let cost = prompt.and_then(|prompt| prompt.kdf_confirmation);
        let typing = !self.lock.password.read(cx).value().is_empty();
        let now = cx.background_executor().now();
        self.lock.cost = CostOnScreen::next(self.lock.cost.take(), cost, typing, now);
    }

    pub(super) fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.asks_for_password(window, cx) {
            return;
        }
        let Some(prompt) = self.service.read(cx).prompt(cx) else {
            return;
        };
        let key_file = self.key_file(cx);
        let password = Zeroizing::new(self.lock.password.read(cx).value().to_string());
        if password.is_empty() && key_file.is_none() {
            self.service.update(cx, |service, cx| {
                service.say(Some(UnlockFailure::NothingEntered), cx);
            });
            self.focus_field(&self.lock.password.clone(), window, cx);
            return;
        }
        // The password stays in the field, and the question on the page. One
        // that came up since the page was drawn has not been read by anybody.
        let cost = prompt.kdf_confirmation;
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
        SecretInput::empty(&self.lock.password, window, cx);
        self.lock.no = None;
        let opening = self.service.update(cx, |service, cx| {
            service.allow_cost(cx);
            service.unlock(password, key_file, cx)
        });
        let visit = self.visit;
        cx.spawn(async move |view, cx| {
            if opening.await {
                let _ = view.update(cx, |view, cx| {
                    // Another file may have come since the answer was there.
                    if view.visit != visit {
                        return;
                    }
                    view.lock.wrong_passwords += 1;
                    view.lock.no = Some(No::begin(cx));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// As on the lock screen of the main window: a second press brings the dialog
    /// back in front, the answer counts for the page it was asked on, and whoever
    /// closes the dialog without a file goes on with the password.
    pub(super) fn choose_a_key_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.wants_a_password(window, cx) {
            return;
        }
        let asks = self.lock.next_key_file.as_ref();
        if asks.is_some_and(KeyFileOnItsWay::comes_to_the_front) {
            return;
        }
        self.lock.next_key_file = Some(KeyFileOnItsWay::asked_for(
            window,
            cx,
            |view, file, window, cx| {
                view.lock.next_key_file = None;
                match file {
                    Some(file) => view.use_key_file(Some(file), window, cx),
                    // It comes only while the page asks for a password.
                    None => view.focus_field(&view.lock.password.clone(), window, cx),
                }
            },
        ));
    }

    /// A file that is called a key file was dropped on the page. If it is none, it
    /// is what any other file would have been.
    pub(super) fn drop_a_key_file(
        &mut self,
        file: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.lock.next_key_file = Some(KeyFileOnItsWay::dropped(
            file.clone(),
            window,
            cx,
            |view, found, window, cx| {
                view.lock.next_key_file = None;
                match found {
                    Some(file) => view.use_key_file(Some(file), window, cx),
                    None => view.take_file(file, cx),
                }
            },
        ));
    }

    /// Kept here and not in the state, which goes back to the one beside the
    /// vault after a password that does not fit.
    ///
    /// The vault may have opened while somebody was choosing, or turned out to
    /// be none. Then there is nothing the key file could be for. One that is still
    /// on its way comes too late.
    pub(super) fn use_key_file(
        &mut self,
        file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.wants_a_password(window, cx) {
            return;
        }
        self.lock.next_key_file = None;
        self.lock.key_file = Some(file);
        self.service.update(cx, |service, cx| service.say(None, cx));
        // The password comes next, and the button that was pressed is gone.
        self.focus_field(&self.lock.password.clone(), window, cx);
        cx.notify();
    }

    /// The key file that goes with the password. The page names it.
    pub(super) fn key_file(&self, cx: &App) -> Option<PathBuf> {
        let beside_the_vault = || self.service.read(cx).prompt(cx)?.keyfile;
        self.lock.key_file.clone().unwrap_or_else(beside_the_vault)
    }

    fn lock_facts(&self, window: &Window, cx: &App) -> Facts {
        let service = self.service.read(cx);
        let prompt = service.prompt(cx);
        let focused = Self::is_focused(&self.lock.password, window, cx);
        Facts {
            progress: if service.is_opening(cx) {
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
            answer: None,
            saved_password_outdated: false,
            vault: prompt
                .as_ref()
                .map(|prompt| vault_name(&prompt.path))
                .unwrap_or_default(),
            wrong_passwords: self.lock.wrong_passwords,
            password_wanted: true,
            key_file_known: self.key_file(cx).is_some(),
            key_file_said: self.lock.key_file.is_some(),
            password_focused: focused,
            caps_lock: window.capslock().on,
            shield_refused: false,
            holds_changes: false,
            draft_waits: false,
            loses_a_draft: false,
        }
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
        let is_another = flow.purpose().is_another();
        let service = self.service.read(cx);
        let prompt = service.prompt(cx);
        let is_here = service.is_here(cx);
        self.lock.asked = prompt.and_then(|prompt| prompt.kdf_confirmation);
        let facts = self.lock_facts(window, cx);
        let figure = if is_here {
            facts.figure()
        } else {
            Figure::Asleep
        };
        let page = if is_here {
            match facts.stage() {
                Stage::Opening | Stage::Confirm(_) => page.child(waits(tr!("lock.opening"))),
                Stage::Unusable { why, .. } => {
                    // Beside the main window a file is for that one.
                    let another_file = (!is_another).then(|| {
                        centered(self.verb(
                            "start-other-file",
                            tr!("start.existing.choose"),
                            |view, window, cx| view.choose_instead(window, cx),
                            cx,
                        ))
                    });
                    page.child(note("start-error", NoteTone::Error, why, cx))
                        .children(another_file)
                }
                Stage::Ask(ask) => self.password_way(page, &ask, window, cx),
            }
        } else {
            page.child(waits(tr!("start.existing.on_its_way")))
        };
        StartFrame::new(FrameStage::Asleep, page).scene(self.on_the_chest(figure))
    }

    /// Ferris above the page, always in the same place.
    fn on_the_chest(&self, figure: Figure) -> Div {
        const WIDTH: f32 = 200.0;
        let place = div().flex_none().w(u(WIDTH)).h(u(WIDTH * 0.8));
        let sleeping = Ferris::asleep().on_the_ground().width(WIDTH);
        match figure {
            Figure::Asleep => place.child(sleeping),
            Figure::SaysNo => place.child(sleeping.saying(self.lock.no.clone())),
            // What somebody set off here does not go on for another file.
            Figure::Beside(snag) => place.child(
                FerrisMoment::beside(("start-lock-ferris", self.visit), snag)
                    .on_the_ground()
                    .width(WIDTH),
            ),
            Figure::Away => place,
        }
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
        let prompt = self.service.read(cx).prompt(cx);
        let yubikey = prompt
            .as_ref()
            .and_then(|prompt| vm::may_be_a_yubikey(prompt.error.as_ref()?));
        let key_file = self.key_file(cx);
        let about_key_file = field.is_some_and(|field| field.key_file_wrong);
        let mut notes: Vec<AnyElement> = Vec::new();
        let mut say = |id: &'static str, tone, text: SharedString| {
            let note = field_note(id, tone, text, cx);
            let note = div().debug_selector(move || id.into()).child(note);
            notes.push(note.into_any_element());
        };
        if field.is_some_and(|field| field.caps_lock) {
            say("start-caps", NoteTone::Attention, tr!("lock.caps_lock"));
        }
        if self.keys.refused {
            say(
                "start-secure",
                NoteTone::Attention,
                tr!("lock.secure_input_refused"),
            );
        }
        if let Some(error) = ask.error.clone().filter(|_| !about_key_file) {
            say("start-error", NoteTone::Error, error);
        }
        if let Some(says) = field.and_then(|field| field.maybe_damaged()) {
            say("start-damaged", NoteTone::Hint, says);
        }
        let pasted = SecretInput::turned_away(&self.lock.password, Secret::Password, cx);
        if let Some(pasted) = pasted.clone() {
            say("start-pasted", NoteTone::Hint, pasted);
        }
        if let Some(yubikey) = yubikey {
            say("start-yubikey", NoteTone::Hint, yubikey);
        }
        let wrong_file = ask.error.clone().filter(|_| about_key_file);
        notes.extend(key_file_notes(key_file.as_deref(), wrong_file, cx));
        let cost = ask.cost.as_ref().map(|cost| {
            div().pb(u(12.)).child(Hint::attention_to(
                "start-cost",
                cost.sentence.clone(),
                Some(cost.exact.clone()),
            ))
        });
        let chooses = |says, cx: &mut Context<Self>| {
            self.verb(
                "start-key-file",
                says,
                |view, window, cx| view.choose_a_key_file(window, cx),
                cx,
            )
        };
        let key_file_verbs = if key_file.is_some() {
            let without = self.verb(
                "start-no-key-file",
                tr!("lock.key_file.without"),
                |view, window, cx| view.use_key_file(None, window, cx),
                cx,
            );
            let another = chooses(tr!("lock.key_file.another_key_file"), cx);
            ways_on(another.shows(tr!("lock.key_file.another")), without).into_any_element()
        } else {
            chooses(tr!("lock.key_file.use"), cx).into_any_element()
        };
        // VoiceOver says at once what went wrong. It is still on the field.
        let wrong =
            (ask.error.clone()).map(|error| Announcement::new("start-error-said", error).at_once());
        let pasted = pasted.map(|words| Announcement::new("start-pasted-said", words));
        page.children(cost)
            .children(wrong)
            .children(pasted)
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
            .child(centered(key_file_verbs))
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
