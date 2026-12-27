//! What the large button does, the quiet one next to it, and the commands
//! that change an entry or put a folder into the trash and back.

use std::time::{Duration, Instant};

use gpui::{Action, ClickEvent, Context, Window};

use super::edit::Begin;
use super::files::IN_A_SENTENCE;
use super::{MainView, Told};
use crate::app::kinds::KEY_NUMBER;
use crate::app::services::settings::SettingsStore;
use crate::i18n::fmt;
use crate::keepass::MutationError;
use crate::launch;
use crate::tr;
use crate::ui::ds::components::FirstStar;
use crate::ui::ds::components::main_window::in_a_sentence;
use crate::ui::errors;
use crate::ui::vm::main::{Does, EntryKey, FieldId, Lacks, Page, Press, PressedBy, Step};
use crate::ui::vm::panel::{PanelError, web_url};
use crate::ui::vm::question::Question;
use crate::ui::windows::hud;
use crate::ui::windows::panel::{self, SignedIn};

/// The two buttons at the top of a page, as they were drawn: with what they
/// do, or as the answers to the question whether to delete the entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Button {
    Main,
    Second,
    DeleteForever,
    KeepIt,
}

impl MainView {
    /// The main action, by a press that began at `at`: Return in the list, or
    /// the large button.
    pub(super) fn press(
        &mut self,
        by: PressedBy,
        at: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.means_the_buttons(at, window, cx) {
            return;
        }
        if self.deleting.is_some() {
            // One question at a time, and this one has its own buttons.
            return self.show_question(cx);
        }
        self.press_main(by, at, window, cx);
    }

    /// The same once it is clear that the press means what is there.
    fn press_main(
        &mut self,
        by: PressedBy,
        at: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.vm.press(by, at) {
            Press::Run(key, does) => {
                self.acted(window, cx);
                self.run(&key, does, window, cx);
            }
            Press::Asked => {
                self.told = None;
                self.opens_over_the_page();
                self.acted(window, cx);
                self.show_question(cx);
            }
            // The answer came before anybody could have read the question, or
            // the page is scrolled past it.
            Press::Nothing if self.vm.asks() => self.show_question(cx),
            Press::Nothing => {}
        }
        self.page_pane.update(cx, |_, cx| cx.notify());
        self.draw_rows(cx);
    }

    /// Brings the question on the page into view, with both answers.
    pub(super) fn show_question(&self, cx: &mut Context<Self>) {
        self.page_pane.update(cx, |page, cx| page.show_question(cx));
    }

    /// A frame has the question in it, and `seen` says whether it is on the
    /// screen. An answer counts from there on, and a moment later.
    pub(super) fn question_is_seen(&mut self, seen: bool, now: Instant) {
        if seen {
            self.vm.question_drawn(now);
        } else {
            self.vm.question_out_of_sight();
        }
        if let Some(question) = &mut self.deleting {
            if seen {
                question.question_drawn(now);
            } else {
                question.out_of_sight();
            }
        }
    }

    /// Whether the page of `key` asks if that is to be deleted for good.
    pub(super) fn asks_to_delete(&self, key: &EntryKey) -> bool {
        self.deleting
            .as_ref()
            .is_some_and(|question| question.about().key() == key)
    }

    /// What was pressed on the page is gone: a question has its answer, or the
    /// entry went to the trash. The keyboard goes back to the list and does
    /// not stay on what stands in that place now. A search keeps it.
    pub(super) fn leave_the_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page_pane.update(cx, |_, cx| cx.notify());
        if !self.search_has_focus(window, cx) {
            self.take_focus(window, cx);
        }
    }

    pub(super) fn run(
        &mut self,
        key: &EntryKey,
        does: Does,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.told = None;
        match does {
            Does::SignIn => self.sign_in(key, cx),
            Does::OpenWebsite => self.open_website(key, cx),
            Does::CopyPassword => self.copy(key, FieldId::Password, window, cx),
            Does::CopyCardNumber => {
                self.copy(key, FieldId::Custom(KEY_NUMBER.into()), window, cx);
            }
            Does::Complete => {
                let action = self.vm.page().and_then(Page::entry);
                let action = action.and_then(|page| page.action.as_ref());
                let lacks = action.and_then(|action| action.lacks.as_ref());
                let field = lacks.and_then(Lacks::field);
                let begin = field.map_or(Begin::Name, Begin::In);
                self.edit_shown(begin, window, cx);
            }
            Does::Restore => {
                if self.restore(key, window, cx) {
                    self.leave_the_page(window, cx);
                    let whole = self.vm.restored_words(key, |name| name);
                    let cut = |name| in_a_sentence(&name, IN_A_SENTENCE);
                    let in_short = self.vm.restored_words(key, cut);
                    self.set_news(whole, in_short, cx);
                }
            }
            Does::DeleteForever => self.ask_to_delete(key, window, cx),
            Does::Cancel => {
                self.vm.answer_no();
                self.acted(window, cx);
                self.leave_the_page(window, cx);
            }
            // The app cannot type into another one from here yet, and the
            // model offers neither while that is so (`Surroundings::typing`).
            Does::TypeIntoProgram | Does::TypeIn => {}
        }
    }

    /// Runs a command as its key would, from the root of the window: there
    /// it goes on to the shell (`commands.rs`).
    pub(super) fn hand_on(
        &mut self,
        command: &dyn Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The button that was pressed may be gone before the command runs.
        self.take_focus(window, cx);
        let command = command.boxed_clone();
        // The frame that is there may have left this command out: the keyboard
        // was on a folder at the press, or in the name of one. GPUI draws
        // before a key for the same reason.
        window.defer(cx, move |window, cx| {
            window.draw(cx).clear(cx);
            window.dispatch_action(command, cx);
        });
    }

    /// Signs in to an SAP system through SAP GUI. What is said afterwards has
    /// neither the entry's title nor one of its values in it.
    fn sign_in(&mut self, key: &EntryKey, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let entry = state
            .open_vault()
            .and_then(|vault| vault.snapshot().find_entry(key.as_str()).cloned());
        let password = state.password_for_entry(key.as_str());
        let started = entry
            .as_ref()
            .and_then(|entry| Some((entry, launch::primary_launcher_for(entry)?)))
            .map(|(entry, target)| {
                let handed = password.as_deref().map(String::as_str);
                panel::sign_in(&self.state, target, entry, handed, cx)
            });
        match started {
            Some(Ok(SignedIn::WithThePassword)) => {
                self.state
                    .update(cx, |state, _| state.mark_entry_used(key.as_str()));
                let seconds = SettingsStore::handle(cx)
                    .read(cx)
                    .get()
                    .launch_cleanup_secs_clamped();
                let words = tr!(
                    "main.action.handed_over",
                    time = fmt::time(&chrono::Local::now()),
                    seconds = seconds
                );
                self.tell(key, Told::HandedOver(words), cx);
                self.told_for(seconds, cx);
            }
            Some(Ok(SignedIn::AsksForThePassword)) => {
                self.stop_waiting(cx);
                let settings = SettingsStore::handle(cx).read(cx).get();
                let (lasts, seconds) = (
                    settings.sign_in_copy_lasts(),
                    settings.launch_cleanup_secs_clamped(),
                );
                let is_copied = password
                    .is_some_and(|value| self.write(key, FieldId::Password, value, lasts, cx));
                if is_copied {
                    // As long as the display over SAP GUI.
                    self.tell(key, Told::AsksThere, cx);
                    self.told_for(seconds, cx);
                    hud::password_to_paste(cx);
                }
            }
            Some(Err(_)) | None => {
                self.tell(key, Told::Failed(PanelError::SignInFailed.text()), cx);
            }
        }
    }

    /// Opens the address of an entry, if it is http or https.
    pub(super) fn open_website(&mut self, key: &EntryKey, cx: &mut Context<Self>) {
        let url = self
            .state
            .read(cx)
            .open_vault()
            .and_then(|vault| vault.snapshot().find_entry(key.as_str()))
            .and_then(|entry| web_url(&entry.url));
        match url {
            Some(url) => {
                cx.open_url(&url);
                self.state
                    .update(cx, |state, _| state.mark_entry_used(key.as_str()));
            }
            None => self.tell(key, Told::Failed(PanelError::WebsiteFailed.text()), cx),
        }
    }

    /// The line under the large button.
    pub(super) fn tell(&mut self, key: &EntryKey, told: Told, cx: &mut Context<Self>) {
        self._told_ends = None;
        self.told = Some((key.clone(), told));
        self.page_pane.update(cx, |_, cx| cx.notify());
    }

    /// The copy SAP GUI asks for is gone, or another one has its place.
    pub(super) fn nothing_to_paste(&mut self, cx: &mut Context<Self>) {
        if self.told.take_if(|it| it.1 == Told::AsksThere).is_some() {
            self._told_ends = None;
            self.page_pane.update(cx, |_, cx| cx.notify());
        }
    }

    /// The line goes once what it says is over.
    fn told_for(&mut self, seconds: u32, cx: &mut Context<Self>) {
        self._told_ends = Some(cx.spawn(async move |view, cx| {
            let time = Duration::from_secs(seconds.into());
            cx.background_executor().timer(time).await;
            let _ = view.update(cx, |view, cx| {
                view.told = None;
                view.page_pane.update(cx, |_, cx| cx.notify());
            });
        }));
    }

    // --------------------------------------------------- changing entries --

    pub(super) fn failed(&mut self, error: &MutationError, cx: &mut Context<Self>) {
        self.say(errors::mutation_message(error), cx);
    }

    pub(super) fn toggle_star(
        &mut self,
        key: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.acted(window, cx);
        let had_a_star = self.vm.has_favorites();
        let done = self
            .state
            .update(cx, |state, cx| state.toggle_starred(key.as_str(), cx));
        if let Err(error) = done {
            self.failed(&error, cx);
        }
        self.settle(window, cx);
        // A vault that comes with favorites is not somebody's first one.
        if self.vm.has_favorites()
            && SettingsStore::handle(cx).update(cx, SettingsStore::note_first_star)
            && !had_a_star
        {
            self.first_star = FirstStar::begin(cx).map(|star| (key.clone(), star));
        }
    }

    /// ⌘⌫. Pressed again it takes the next entry, as in a list of mail, and ⌘Z
    /// brings them back one after another.
    pub(super) fn delete_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        if self.means_the_entry(now, window, cx) {
            self.delete_shown(window, cx);
        }
    }

    /// Asks on the page of `key` whether to delete that entry for good. Only
    /// what is on the screen can be asked about.
    fn ask_to_delete(&mut self, key: &EntryKey, window: &mut Window, cx: &mut Context<Self>) {
        if self.shown() == Some(key) && !self.asks_to_delete(key) {
            self.told = None;
            self.vm.answer_no();
            let asks = self.vm.to_delete(self.state.read(cx), key);
            self.deleting = asks.map(Question::new);
            self.opens_over_the_page();
            self.settle(window, cx);
        }
        self.show_question(cx);
    }

    /// Puts the entry that is shown into the trash. It can be taken back for
    /// a few seconds, and later from the trash. An entry that is in there
    /// already stays: deleting it for good is a button of its own.
    ///
    /// A vault can have its trash switched off. That is a setting of whoever
    /// keeps the vault, so it stays as it is, and the page asks whether to
    /// delete the entry for good.
    pub(super) fn delete_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let live = self
            .vm
            .page()
            .and_then(Page::entry)
            .filter(|page| !page.in_trash);
        let Some(key) = live.map(|page| page.key.clone()) else {
            return;
        };
        self.acted(window, cx);
        if self.vm.trash_is_off() {
            self.ask_to_delete(&key, window, cx);
        } else {
            self.put_into_the_trash(&key, window, cx);
        }
    }

    /// Puts an entry into the trash, whether it is the one that is shown or
    /// not.
    pub(super) fn put_into_the_trash(
        &mut self,
        key: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let done = self
            .state
            .update(cx, |state, cx| state.delete_entry(key.as_str(), cx));
        match done {
            Ok(()) => {
                self.went_to_the_trash(key, window, cx);
                self.leave_the_page(window, cx);
            }
            Err(error) => self.failed(&error, cx),
        }
    }

    /// An entry or a folder has just gone to the trash. The head of the list
    /// offers the way back.
    pub(super) fn went_to_the_trash(
        &mut self,
        key: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.vm.was_deleted(key, cx.background_executor().now());
        self.can_be_taken_back(window, cx);
    }

    pub(super) fn can_be_taken_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.typed_since_deleting = false;
        self.settle(window, cx);
        self.rows_pane.update(cx, |rows, _| rows.bring_into_view());
        self.draw_head(cx);
    }

    /// ⌘Z, and the verb in the head of the list: what was done last, and then
    /// what was done before it. When it does not work, the head says so, and
    /// it can be tried again.
    pub(super) fn take_back(&mut self, at: Instant, window: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.means_the_undo(at, window, cx) else {
            return;
        };
        match step.clone() {
            Step::Trashed { key, place } => {
                let is_folder = self.vm.is_folder(&key);
                if !self.restore(&key, window, cx) {
                    return;
                }
                if !is_folder {
                    self.show_entry(&key, window, cx);
                } else if let Some(place) = place {
                    self.go_to(place, window, cx);
                }
            }
            Step::Moved { key, from, .. } => {
                let done = self
                    .state
                    .update(cx, |state, cx| state.move_entry(key.as_str(), &from, cx));
                match done {
                    Ok(()) => {
                        let now = cx.background_executor().now();
                        self.vm.was_taken_back(&step, now);
                        self.settle(window, cx);
                        // Where the list has it, it is shown. Where it has
                        // left the list, its neighbor is by now.
                        let listed = self.vm.list().is_some_and(|list| list.row(&key).is_some());
                        if listed {
                            self.show_entry(&key, window, cx);
                        }
                    }
                    Err(error) => {
                        self.failed(&error, cx);
                        self.settle(window, cx);
                    }
                }
            }
        }
    }

    /// Takes an entry or a folder out of the trash. Returns whether it is
    /// out.
    fn restore(&mut self, key: &EntryKey, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_folder = self.vm.is_folder(key);
        let done = self.state.update(cx, |state, cx| {
            if is_folder {
                state.restore_group(key.as_str(), cx)
            } else {
                state.restore_entry(key.as_str(), cx)
            }
        });
        match &done {
            Ok(()) => {
                let now = cx.background_executor().now();
                self.vm.was_restored(key, now);
            }
            Err(error) => self.failed(error, cx),
        }
        self.settle(window, cx);
        done.is_ok()
    }

    /// The answer to the question whether to delete `key` for good, which is
    /// shown. Like the answer about a production system it counts
    /// once the question has been on the screen for a moment.
    fn delete_forever(
        &mut self,
        key: &EntryKey,
        at: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answered = self.asks_to_delete(key)
            && self
                .deleting
                .as_ref()
                .is_some_and(|question| question.is_answered_by(question.about(), at));
        if !answered {
            self.show_question(cx);
            return;
        }
        self.deleting = None;
        let is_folder = self.vm.is_folder(key);
        let done = self.state.update(cx, |state, cx| {
            if is_folder {
                state.delete_group_permanent(key.as_str(), cx)
            } else {
                state.delete_entry_permanent(key.as_str(), cx)
            }
        });
        match done {
            Ok(()) => self.vm.takes_away(key),
            Err(error) => self.failed(&error, cx),
        }
        self.settle(window, cx);
        self.leave_the_page(window, cx);
    }

    /// Makes a copy of the entry that is shown, and shows the copy.
    pub(super) fn duplicate_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.live_or_say(window, cx) else {
            return;
        };
        self.acted(window, cx);
        // The state asks for the copy to be shown, as for any new entry.
        let done = self
            .state
            .update(cx, |state, cx| state.duplicate_entry(key.as_str(), cx));
        if let Err(error) = done {
            self.failed(&error, cx);
        }
    }

    /// `button` of the page of `key` was pressed. When the page is another one
    /// by now, or its buttons do or say something else, the press meant
    /// neither of the two that are there.
    ///
    /// Return on a button is a Return like any other, and it counts from when
    /// it went down.
    pub(super) fn pressed_with(
        &mut self,
        click: &ClickEvent,
        key: &EntryKey,
        button: Button,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let began = self.began(click, cx);
        self.back_to_the_list(click, window, cx);
        let asked = matches!(button, Button::DeleteForever | Button::KeepIt);
        if !self.means_the_buttons(began.at, window, cx)
            || self.shown() != Some(key)
            || self.deleting.is_some() != asked
        {
            return;
        }
        match button {
            // The keyboard is on the button itself, which is not Return in the
            // list: on "Security" only the latter signs in to nothing.
            Button::Main if began.by_key && self.vm.apart().is_none() => {
                self.press_main(PressedBy::Return, began.at, window, cx);
            }
            Button::Main => self.press_main(PressedBy::Click, began.at, window, cx),
            Button::DeleteForever => self.delete_forever(key, began.at, window, cx),
            Button::KeepIt => {
                self.deleting = None;
                self.settle(window, cx);
                self.leave_the_page(window, cx);
            }
            Button::Second => {
                let does = match self.vm.page() {
                    Some(Page::Entry(page)) => page.second.as_ref().map(|second| second.does),
                    Some(Page::Folder(_)) => Some(Does::DeleteForever),
                    _ => None,
                };
                if let Some(does) = does {
                    self.acted(window, cx);
                    self.run(key, does, window, cx);
                }
            }
        }
        // Other buttons can be under the mouse now, and the second half of a
        // double click does not mean them: one on "Restore" would put the next
        // entry back as well.
        if !began.by_key {
            self.noticed.rests.for_the_mouse();
        }
    }

    /// Whether `click` on the page of `key` means the entry that is shown.
    pub(super) fn means_what_shows(
        &mut self,
        click: &ClickEvent,
        key: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let began = self.began(click, cx);
        self.means_the_entry(began.at, window, cx) && self.shown() == Some(key)
    }
}
