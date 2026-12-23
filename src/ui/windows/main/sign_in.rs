//! What the large button does, the quiet one next to it, and the commands
//! that change an entry.

use std::time::Duration;

use gpui::{Action, ClickEvent, Context, Window};

use super::{MainView, Told};
use crate::app::actions::EditEntry;
use crate::app::services::settings::SettingsStore;
use crate::i18n::fmt;
use crate::keepass::MutationError;
use crate::launch::{self, LaunchError};
use crate::tr;
use crate::ui::errors;
use crate::ui::vm::main::{Does, EntryKey, FieldId, Page, Press, PressedBy};
use crate::ui::vm::panel::{PanelError, web_url};

impl MainView {
    /// The large button was pressed.
    pub(super) fn press(&mut self, by: PressedBy, window: &mut Window, cx: &mut Context<Self>) {
        if self.deleting.is_some() {
            // Return does not delete anything for good.
            if by == PressedBy::Click {
                self.delete_forever(window, cx);
            }
            return;
        }
        // A change of the vault counts, although it is not drawn yet.
        self.settle(window, cx);
        let now = cx.background_executor().now();
        match self.vm.press(by, now) {
            Press::Run(key, does) => {
                self.acted(window, cx);
                self.run(&key, does, window, cx);
            }
            Press::Asked => {
                self.told = None;
                self.acted(window, cx);
            }
            Press::Nothing => {}
        }
        self.page_pane.update(cx, |_, cx| cx.notify());
        self.draw_rows(cx);
    }

    /// The quiet button next to it, and Shift+Return.
    pub(super) fn press_second(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settle(window, cx);
        if self.deleting.take().is_some() {
            self.page_pane.update(cx, |_, cx| cx.notify());
            return;
        }
        let second = self.vm.page().and_then(Page::entry).and_then(|page| {
            let second = page.second.as_ref()?;
            Some((page.key.clone(), second.does))
        });
        if let Some((key, does)) = second {
            self.acted(window, cx);
            self.run(&key, does, window, cx);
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
            Does::Complete => self.hand_on(&EditEntry, window, cx),
            Does::Restore => self.restore(key, window, cx),
            Does::DeleteForever => {
                // Only what is on the screen can be asked about.
                self.deleting = Some(key.clone()).filter(|key| self.shown() == Some(key));
                self.page_pane.update(cx, |_, cx| cx.notify());
            }
            Does::Cancel => {
                self.vm.answer_no();
                self.acted(window, cx);
            }
            // The app cannot type into another one from here yet, and the
            // model offers neither while that is so (`Surroundings::typing`).
            Does::TypeIntoProgram | Does::TypeIn => {}
        }
    }

    /// Runs a command as its key would, from the root of the window: there
    /// the entry is handed over to the old window's code (`commands.rs`).
    pub(super) fn hand_on(
        &self,
        command: &dyn Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The button that was pressed may be gone before the command runs.
        self.take_focus(window, cx);
        window.dispatch_action(command.boxed_clone(), cx);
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
                let context = launch::LaunchContext {
                    entry,
                    password: password.as_deref().map(String::as_str),
                    custom_fields: &entry.custom_fields,
                };
                super::super::panel::sign_in(&self.state, target, context, cx)
            });
        match started {
            Some(Ok(())) => {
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
                self.told_for(Duration::from_secs(seconds.into()), cx);
            }
            Some(Err(LaunchError::UnsupportedCharacter { field: "password" })) => {
                self.tell(key, Told::Failed(PanelError::PasswordRefused.text()), cx);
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
    fn tell(&mut self, key: &EntryKey, told: Told, cx: &mut Context<Self>) {
        self._told_ends = None;
        self.told = Some((key.clone(), told));
        self.page_pane.update(cx, |_, cx| cx.notify());
    }

    /// The line goes once what it says is over.
    fn told_for(&mut self, time: Duration, cx: &mut Context<Self>) {
        self._told_ends = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(time).await;
            let _ = view.update(cx, |view, cx| {
                view.told = None;
                view.page_pane.update(cx, |_, cx| cx.notify());
            });
        }));
    }

    // --------------------------------------------------- changing entries --

    fn failed(&mut self, error: &MutationError, cx: &mut Context<Self>) {
        self.say(errors::mutation_message(error), cx);
    }

    pub(super) fn toggle_star(
        &mut self,
        key: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.acted(window, cx);
        let done = self
            .state
            .update(cx, |state, cx| state.toggle_starred(key.as_str(), cx));
        if let Err(error) = done {
            self.failed(&error, cx);
        }
        self.settle(window, cx);
    }

    /// Puts the entry that is shown into the trash. It can be taken back for
    /// a few seconds, and later from the trash. An entry that is in there
    /// already stays: deleting it for good is a button of its own.
    pub(super) fn delete_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, in_trash)) = self
            .vm
            .page()
            .and_then(Page::entry)
            .map(|page| (page.key.clone(), page.in_trash))
        else {
            return;
        };
        if in_trash {
            return;
        }
        if let Some(hold) = self.vm.hold() {
            self.say(hold.reason(), cx);
            return;
        }
        self.acted(window, cx);
        let done = self
            .state
            .update(cx, |state, cx| state.delete_entry(key.as_str(), cx));
        match done {
            Ok(()) => {
                let now = cx.background_executor().now();
                self.vm.was_deleted(&key, now);
                self.settle(window, cx);
                self.rows_pane.update(cx, |rows, _| rows.bring_into_view());
                self.list_pane.update(cx, |_, cx| cx.notify());
            }
            Err(error) => self.failed(&error, cx),
        }
    }

    /// ⌘Z, and the verb in the head of the list.
    pub(super) fn undo_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let Some(key) = self.vm.undo(now) else {
            return;
        };
        self.restore(&key, window, cx);
        self.show_entry(&key, window, cx);
    }

    fn restore(&mut self, key: &EntryKey, window: &mut Window, cx: &mut Context<Self>) {
        let done = self
            .state
            .update(cx, |state, cx| state.restore_entry(key.as_str(), cx));
        if let Err(error) = done {
            self.failed(&error, cx);
        }
        self.settle(window, cx);
    }

    /// The answer to the question whether to delete an entry for good. It
    /// counts for the entry the question was about, and only while that one
    /// is shown.
    fn delete_forever(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settle(window, cx);
        let asked = self.deleting.take();
        self.page_pane.update(cx, |_, cx| cx.notify());
        let Some(key) = asked.filter(|key| self.shown() == Some(key)) else {
            return;
        };
        let done = self.state.update(cx, |state, cx| {
            state.delete_entry_permanent(key.as_str(), cx)
        });
        if let Err(error) = done {
            self.failed(&error, cx);
        }
        self.settle(window, cx);
    }

    /// Makes a copy of the entry that is shown, and shows the copy.
    pub(super) fn duplicate_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self
            .vm
            .page()
            .and_then(Page::entry)
            .filter(|page| !page.in_trash)
            .map(|page| page.key.clone())
        else {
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

    /// A click on the large button of the page of `key`, or on the one beside
    /// it. When another entry is shown by now, the click meant neither.
    pub(super) fn pressed_with(
        &mut self,
        click: &ClickEvent,
        key: &EntryKey,
        second: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.back_to_the_list(click, window, cx);
        self.settle(window, cx);
        if self.shown() != Some(key) {
            return;
        }
        if second {
            self.press_second(window, cx);
        } else {
            self.press(PressedBy::Click, window, cx);
        }
    }
}
