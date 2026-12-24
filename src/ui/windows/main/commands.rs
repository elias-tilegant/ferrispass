//! The keys and menu items of the window, while a vault shows in it.
//!
//! They hang on the root of the window, so they work wherever the focus is,
//! and they come before the commands of the old window, which are on the same
//! element. A command means the entry that is shown and no other. What the
//! view does itself ends here. What the old code still does, typing into
//! another app for one, works on a selection of its own: that one is set to
//! the entry that is shown first, and only then the command goes on
//! ([`MainView::hand_over`]).
//!
//! While an entry is edited, the commands that use or change it do nothing.
//! Those that lead away from it wait until nothing can be lost, and the ones
//! that take the vault from the screen are caught on their way down
//! ([`before_leaving`]).
//!
//! Return, Escape and the arrow keys have a second meaning on the element
//! that has the focus: Return presses the button, and the arrows move in a
//! zone of the sidebar. A key binding runs before the element hears of the
//! key, so a command that is not meant lets the key go on.
//!
//! macOS repeats a key that is held down, and each repeat runs the command
//! again. A Return that is held would answer a question it has only just
//! asked, so its repeats do nothing (`platform::key_repeat`).

use gpui::{
    Action, Context, Div, Entity, InteractiveElement as _, KeyContext, KeyDownEvent, SharedString,
    Window,
};

use gpui_component::input;

use super::{MainView, menu::OpenMenu};
use crate::app::actions::{
    APP_CONTEXT, AddSharePointVault, CopyCode, CopyPassword, CopyUrl, CopyUsername,
    CopyUsernameFormerKey, DeleteEntry, DuplicateEntry, EditEntry, FocusSearch, GeneratePassword,
    LockVault, MAIN_CONTEXT, MainCopyInField, MainEscape, MainFirst, MainLast, MainMoveDown,
    MainMoveUp, MainPrimary, MainShowPassword, MainToggleSidebar, MainToggleStar, MainUndo,
    MoveEntryToGroup, NewEntry, OpenAddVault, OpenConnect, OpenReconnect, OpenVault,
    OpenVaultSwitcher, PerformAutoTypeForSelected, SaveVault,
};
use crate::platform::key_repeat;
use crate::tr;
use crate::ui::vm::main::{EntryKey, EscState, EscStep, FieldId, Page, Place, PressedBy, esc};

/// Whether a command is done, or somebody else on the way of the key has to
/// have it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    Done,
    GoesOn,
}

/// `root`, the root of the window, with the commands of `view`. It is for a
/// window in which `view` shows; the commands of the old window are added
/// after these.
pub fn commands(root: Div, view: &Entity<MainView>) -> Div {
    let mut context = KeyContext::default();
    context.add(APP_CONTEXT);
    context.add(MAIN_CONTEXT);
    let root = root.key_context(context);

    let root = in_menus(root, view, |main, _: &MainMoveUp, window, cx| {
        main.step(-1, window, cx)
    });
    let root = in_menus(root, view, |main, _: &MainMoveDown, window, cx| {
        main.step(1, window, cx)
    });
    let root = in_menus(root, view, |main, _: &MainFirst, window, cx| {
        main.step_to_end(false, window, cx)
    });
    let root = in_menus(root, view, |main, _: &MainLast, window, cx| {
        main.step_to_end(true, window, cx)
    });
    let root = in_menus(root, view, |main, _: &MainPrimary, window, cx| {
        main.primary(window, cx)
    });
    let root = in_menus(root, view, |main, _: &MainEscape, window, cx| {
        main.escape(window, cx)
    });

    let root = on(root, view, |main, _: &FocusSearch, window, cx| {
        main.focus_search(window, cx);
        Then::Done
    });
    let root = on(root, view, |main, _: &MainToggleSidebar, window, cx| {
        main.toggle_sidebar(window, cx);
        Then::Done
    });

    let root = on(root, view, |main, _: &CopyUsername, window, cx| {
        main.copy_by_key(FieldId::User, window, cx);
        Then::Done
    });
    let root = on(root, view, |main, _: &CopyUsernameFormerKey, window, cx| {
        main.copy_by_key(FieldId::User, window, cx);
        Then::Done
    });
    let root = on(root, view, |main, _: &CopyPassword, window, cx| {
        main.copy_by_key(FieldId::Password, window, cx);
        Then::Done
    });
    let root = on(root, view, |main, _: &CopyCode, window, cx| {
        main.copy_by_key(FieldId::Code, window, cx);
        Then::Done
    });
    let root = on(root, view, |main, _: &CopyUrl, window, cx| {
        main.copy_by_key(FieldId::Address, window, cx);
        Then::Done
    });
    let root = on(root, view, |main, _: &MainCopyInField, window, cx| {
        // Text selected in the search field is what Cmd+C copies there.
        let selected = main
            .search
            .update(cx, |search, _| !search.selected_value().is_empty());
        // So it does in a field of the form.
        if main.is_editing() || selected && main.search_has_focus(window, cx) {
            return Then::GoesOn;
        }
        main.copy_by_key(FieldId::User, window, cx);
        Then::Done
    });
    let root = on(root, view, |main, _: &MainShowPassword, window, cx| {
        main.show_password(window, cx);
        Then::Done
    });

    let root = on(root, view, |main, _: &MainToggleStar, window, cx| {
        if let Some(key) = main.live_or_say(cx) {
            main.toggle_star(&key, window, cx);
        }
        Then::Done
    });
    let root = on(root, view, |main, _: &DeleteEntry, window, cx| {
        if main.asks_to_save() {
            main.discard_changes(window, cx);
        } else {
            main.delete_by_key(window, cx);
        }
        Then::Done
    });
    let root = on(root, view, |main, _: &MainUndo, window, cx| {
        if main.is_editing() {
            return if main.undo_in_the_editor(window, cx) {
                Then::Done
            } else {
                Then::GoesOn
            };
        }
        main.undo_delete(window, cx);
        Then::Done
    });
    // "Undo" of the menu bar, and ⌘Z in the search field, are about what was
    // typed there. An entry that went to the trash after that comes first.
    let undoes = view.clone();
    let root = root.capture_action(move |_: &input::Undo, window, cx| {
        let taken = undoes.update(cx, |main, cx| {
            if main.is_editing() {
                return main.undo_in_the_editor(window, cx);
            }
            let entry_first = main.undo_means_the_entry(window, cx);
            if entry_first {
                main.close_menu(window, cx);
                main.undo_delete(window, cx);
            }
            entry_first
        });
        if taken {
            cx.stop_propagation();
        }
    });
    let root = on(root, view, |main, _: &DuplicateEntry, window, cx| {
        main.duplicate_shown(window, cx);
        Then::Done
    });

    let root = on(root, view, |main, _: &EditEntry, window, cx| {
        main.edit_shown(window, cx);
        Then::Done
    });
    let root = on(root, view, |main, _: &MoveEntryToGroup, window, cx| {
        main.move_shown(window, cx);
        Then::Done
    });
    let root = on(root, view, |main, _: &NewEntry, window, cx| {
        main.begin_new_entry(false, window, cx);
        Then::Done
    });
    let root = on(root, view, |main, _: &GeneratePassword, window, cx| {
        main.begin_new_entry(true, window, cx);
        Then::Done
    });
    let root = on(root, view, |main, _: &SaveVault, window, cx| {
        if !main.is_editing() {
            return Then::GoesOn;
        }
        main.save_entry(window, cx);
        Then::Done
    });
    let root = before_leaving::<LockVault>(root, view);
    let root = before_leaving::<OpenVault>(root, view);
    let root = before_leaving::<OpenVaultSwitcher>(root, view);
    let root = before_leaving::<OpenAddVault>(root, view);
    let root = before_leaving::<OpenConnect>(root, view);
    let root = before_leaving::<OpenReconnect>(root, view);
    let root = before_leaving::<AddSharePointVault>(root, view);

    // The typing into another window is the old code's.
    let root = on(root, view, |main, _: &PerformAutoTypeForSelected, _, cx| {
        main.hand_over(cx)
    });

    let types = view.clone();
    root.on_key_down(move |press: &KeyDownEvent, window, cx| {
        let taken = types.update(cx, |main, cx| {
            main.keys_are_free(window) && main.type_into_search(press, window, cx)
        });
        if taken {
            cx.stop_propagation();
        }
    })
}

/// A command of the window. It is about the window and not about a menu that
/// is open when it comes, by its key or from the menu bar, so it closes that
/// first. It runs once for each time its key goes down: a star that is held
/// would go on and off, and save the vault each time.
fn on<A: Action>(
    root: Div,
    view: &Entity<MainView>,
    run: impl Fn(&mut MainView, &A, &mut Window, &mut Context<MainView>) -> Then + 'static,
) -> Div {
    in_menus(root, view, move |main, action, window, cx| {
        if key_repeat::is_a_repeat() {
            return Then::Done;
        }
        main.close_menu(window, cx);
        run(main, action, window, cx)
    })
}

/// A command that takes the vault from the screen. It waits while an entry is
/// edited and something could be lost.
fn before_leaving<A: Action>(root: Div, view: &Entity<MainView>) -> Div {
    let view = view.clone();
    root.capture_action(move |command: &A, window, cx| {
        if view.update(cx, |main, cx| main.holds_command(command, window, cx)) {
            cx.stop_propagation();
        }
    })
}

/// A key that means the open menu while there is one.
fn in_menus<A: Action>(
    root: Div,
    view: &Entity<MainView>,
    run: impl Fn(&mut MainView, &A, &mut Window, &mut Context<MainView>) -> Then + 'static,
) -> Div {
    let view = view.clone();
    root.on_action(move |action: &A, window, cx| {
        let then = view.update(cx, |main, cx| run(main, action, window, cx));
        if then == Then::GoesOn {
            cx.propagate();
        }
    })
}

impl MainView {
    /// Whether the keyboard is where a letter starts a search: in the list,
    /// or nowhere but in the window itself. Beside the form it has to be in
    /// the list.
    fn keys_are_free(&self, window: &Window) -> bool {
        self.list_focus.is_focused(window)
            || !self.is_editing() && self.host.focus.is_focused(window)
    }

    /// Whether the arrow keys and Return mean the list, and not a button or a
    /// zone of the sidebar the focus is on.
    fn keys_mean_the_list(&self, window: &Window, cx: &gpui::App) -> bool {
        self.keys_are_free(window)
            || self.search_has_focus(window, cx)
            || !self.is_editing() && window.focused(cx).is_none()
    }

    fn step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) -> Then {
        if self.menu.is_some() {
            self.move_in_menu(delta, cx);
            return Then::Done;
        }
        if !self.keys_mean_the_list(window, cx) {
            return Then::GoesOn;
        }
        let steps = move |main: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            main.vm.step(delta);
            main.stepped(window, cx);
        };
        self.leave_then(steps, window, cx);
        Then::Done
    }

    fn step_to_end(&mut self, last: bool, window: &mut Window, cx: &mut Context<Self>) -> Then {
        if self.menu.is_some() {
            let far = if last { isize::MAX } else { isize::MIN };
            self.move_in_menu(far, cx);
            return Then::Done;
        }
        if !self.keys_mean_the_list(window, cx) {
            return Then::GoesOn;
        }
        let steps = move |main: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if last {
                main.vm.pick_last();
            } else {
                main.vm.pick_first();
            }
            main.stepped(window, cx);
        };
        self.leave_then(steps, window, cx);
        Then::Done
    }

    fn stepped(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.acted(window, cx);
        self.rows_pane.update(cx, |rows, cx| {
            rows.bring_into_view();
            cx.notify();
        });
    }

    /// Return. A button that has the focus takes it as a press: "Cancel" next
    /// to the question about a production system must not sign in. A Return
    /// that is held down acts once, wherever the keyboard went meanwhile: its
    /// repeats are no second press, and no press of the button that has the
    /// keyboard now.
    fn primary(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Then {
        if key_repeat::is_a_repeat() {
            return Then::Done;
        }
        if let Some(OpenMenu { kind, at }) = self.menu {
            self.run_menu_row(kind, at, window, cx);
            return Then::Done;
        }
        // The field has heard of it and goes on to the next one.
        if self.is_typing() {
            return Then::Done;
        }
        if self.is_editing() || !self.keys_mean_the_list(window, cx) {
            return Then::GoesOn;
        }
        // Nothing is deleted for good by Return in the list. That answer has a
        // button of its own. A question that shows is about what somebody has
        // just pressed.
        let answers = self.vm.asks() || !self.signs_in_too_early(cx);
        if self.deleting.is_none() && answers {
            let now = cx.background_executor().now();
            self.press(PressedBy::Return, now, window, cx);
        }
        Then::Done
    }

    /// Escape takes back one thing at a time.
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Then {
        // One that is held would answer the question it has just asked.
        if self.is_editing() && key_repeat::is_a_repeat() {
            return Then::Done;
        }
        let step = esc(EscState {
            waiting_for_code: self.waits_for_code(),
            popover: self.menu.is_some() || self.list_is_open(),
            question: self.asks_to_save() || self.vm.asks() || self.deleting.is_some(),
            editing: self.is_editing() && !self.search_has_focus(window, cx),
            changed: self.has_unsaved_entry(),
            searching: self.vm.is_searching(),
            in_list: self.keys_are_free(window) || self.start_focus.is_focused(window),
        });
        match step {
            EscStep::StopWaiting => self.stop_waiting(cx),
            EscStep::ClosePopover if self.list_is_open() => self.close_list(true, window, cx),
            EscStep::ClosePopover => self.close_menu(window, cx),
            EscStep::AnswerNo if self.is_editing() => self.keep_editing(window, cx),
            EscStep::AnswerNo => {
                self.deleting = None;
                self.vm.answer_no();
                self.acted(window, cx);
                self.leave_the_page(window, cx);
            }
            EscStep::ClearSearch => {
                self.clear_search(window, cx);
                self.take_focus(window, cx);
            }
            EscStep::GoToList => self.take_focus(window, cx),
            EscStep::LeaveEditor | EscStep::AskToSave => self.leave_editor(window, cx),
            EscStep::Nothing => {}
        }
        Then::Done
    }

    /// The entry that is shown, for a key that uses or changes it. While it is
    /// edited there is none: what is in the form is not what is saved. With one
    /// that is in the trash no such key does anything, and the head of the
    /// list says why. The buttons on its page do what they say.
    pub(super) fn live_or_say(&mut self, cx: &mut Context<Self>) -> Option<EntryKey> {
        if self.is_editing() || !self.means_this_page(cx.background_executor().now()) {
            return None;
        }
        let page = self.vm.page().and_then(Page::entry)?;
        if page.in_trash {
            self.say(tr!("main.action.restore_first"), cx);
            return None;
        }
        Some(page.key.clone())
    }

    /// Whether ⌘Z takes back an entry that went to the trash, and not what
    /// was typed into the search since.
    fn undo_means_the_entry(&self, window: &Window, cx: &gpui::App) -> bool {
        let now = cx.background_executor().now();
        let typing = self.typed_since_deleting && self.search_has_focus(window, cx);
        self.vm.undoable(now).is_some() && !typing
    }

    /// Hands the entry that is shown to a command of the old window, which
    /// acts on that window's selection. Without one, or with one that is in
    /// the trash, the command ends here: it would take another entry.
    fn hand_over(&mut self, cx: &mut Context<Self>) -> Then {
        let picked = self.vm.is_picked();
        let handed = self.live_or_say(cx).is_some_and(|key| {
            self.state.update(cx, |state, cx| {
                state.hand_over_entry(key.as_str(), picked, cx)
            })
        });
        if handed { Then::GoesOn } else { Then::Done }
    }

    /// What a new entry begins with: what was searched for without a match,
    /// and the folder that is shown.
    pub(super) fn of_a_new_entry(&self) -> (SharedString, Option<String>) {
        let title = match self.vm.page() {
            Some(Page::NoMatch(page)) => page.query.clone(),
            _ => SharedString::default(),
        };
        let folder = match self.vm.place() {
            Place::Group(folder) => Some(folder.clone()),
            _ => None,
        };
        (title, folder)
    }
}
