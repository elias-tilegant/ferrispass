//! The keys and menu items of the window, while a vault shows in it.
//!
//! They hang on the root of the window, so they work wherever the focus is,
//! and they come before the commands of the old window, which are on the same
//! element. A command means the entry that is shown and no other. What the
//! view does itself ends here. What the old code still does, the editor for
//! one, works on a selection of its own: that one is set to the entry that is
//! shown first, and only then the command goes on ([`MainView::hand_over`]).
//!
//! Return, Escape and the arrow keys have a second meaning on the element
//! that has the focus: Return presses the button, and the arrows move in a
//! zone of the sidebar. A key binding runs before the element hears of the
//! key, so a command that is not meant lets the key go on.
//!
//! macOS repeats a key that is held down, and each repeat runs the command
//! again. A Return that is held would answer a question it has only just
//! asked, so its repeats do nothing (`platform::key_repeat`).

use std::any::TypeId;
use std::cell::RefCell;

use gpui::{
    Action, App, Context, Div, Entity, InteractiveElement as _, KeyContext, KeyDownEvent,
    SharedString, Window,
};

use gpui_component::input;

use super::on_screen::TheKeys;
use super::{MainView, menu::OpenMenu};
use crate::app::actions::{
    APP_CONTEXT, CopyCode, CopyPassword, CopyUrl, CopyUsername, CopyUsernameFormerKey, DeleteEntry,
    DuplicateEntry, EditEntry, FocusSearch, MAIN_CONTEXT, MainCopyInField, MainEscape, MainFirst,
    MainLast, MainMoveDown, MainMoveUp, MainNewFolder, MainPrimary, MainRowMenu, MainShowPassword,
    MainToggleSidebar, MainToggleStar, MainUndo, MoveEntryToGroup, NewEntry,
    PerformAutoTypeForSelected,
};
use crate::keepass::merge::question::What;
use crate::platform::key_repeat;
use crate::tr;
use crate::ui::vm::main::{EntryKey, EscState, EscStep, FieldId, Page, Place, PressedBy, esc};

/// Whether a command is done, or somebody else on the way of the key has to
/// have it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Then {
    Done,
    GoesOn,
}

/// The commands nobody listens for now. The old window has the same ones on the
/// same element, for a selection of its own.
#[derive(Default)]
pub struct LeftOut(Vec<TypeId>);

impl LeftOut {
    pub fn has<A: Action>(&self) -> bool {
        self.0.contains(&TypeId::of::<A>())
    }
}

/// The view, and what a command about an entry or a folder can mean in the
/// frame that is drawn now. macOS offers a command of the menu bar as long as
/// somebody listens for it. So nobody listens for one that would do nothing,
/// and no item there offers what its key refuses.
struct Frame {
    main: Entity<MainView>,
    /// An entry is on the screen, for what works wherever the keyboard is.
    entry: bool,
    /// An entry or a folder is.
    page: bool,
    /// What a key can mean on the page about a difference.
    asks: Option<Asks>,
    keys: TheKeys,
    left_out: RefCell<LeftOut>,
}

impl Frame {
    fn now(view: &Entity<MainView>, window: &Window, cx: &App) -> Self {
        let main = view.read(cx);
        let page = main.the_entry().is_some();
        let asks = main.the_question().and_then(|_| main.vm.difference());
        let asks = asks.map(|page| Asks {
            shows_a_password: page.has_a_password(),
            has_one_user: page.has_one(&What::User),
            has_one_password: page.has_one(&What::Password),
        });
        Self {
            main: view.clone(),
            entry: page && main.vm.page().and_then(Page::entry).is_some(),
            page,
            asks,
            keys: match main.naming {
                // The name somebody writes is about neither.
                Some(_) => TheKeys::Place,
                None => main.keys_are_at(window, cx),
            },
            left_out: RefCell::default(),
        }
    }

    /// Whether `A` means something where the keyboard is. A folder has a name
    /// to edit and can be deleted, and that is all.
    fn at_the_keys<A: Action>(&self) -> bool {
        let of_a_folder = [TypeId::of::<EditEntry>(), TypeId::of::<DeleteEntry>()];
        match self.keys {
            TheKeys::Entry => self.page,
            TheKeys::Folder(_) => of_a_folder.contains(&TypeId::of::<A>()),
            TheKeys::Place | TheKeys::Nothing => false,
        }
    }

    fn leaves_out<A: Action>(&self) {
        self.left_out.borrow_mut().0.push(TypeId::of::<A>());
    }
}

/// `root`, the root of the window, with the commands of `view`. The shell adds
/// them only to a frame in which `view` shows and nothing lies over it, so
/// under a dialog there are none. A dialog that opened after the last frame
/// is what the way in asks for (`on_screen.rs`). The commands of the old window
/// are added after these, all but the ones that are left out here.
pub fn commands(root: Div, view: &Entity<MainView>, window: &Window, cx: &App) -> (Div, LeftOut) {
    let view = &Frame::now(view, window, cx);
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
    let root = in_menus(root, view, |main, _: &MainRowMenu, window, cx| {
        main.menu_by_key(window, cx)
    });

    let root = on(root, view, |main, _: &FocusSearch, window, cx| {
        main.focus_search(window, cx);
        Then::Done
    });
    let root = on(root, view, |main, _: &MainToggleSidebar, window, cx| {
        main.toggle_sidebar(window, cx);
        Then::Done
    });

    let root = on_the_entry(root, view, |main, _: &CopyUsername, window, cx| {
        main.copy_by_key(FieldId::User, window, cx);
        Then::Done
    });
    let root = on_the_entry(root, view, |main, _: &CopyUsernameFormerKey, window, cx| {
        main.copy_by_key(FieldId::User, window, cx);
        Then::Done
    });
    let root = on_the_entry(root, view, |main, _: &CopyPassword, window, cx| {
        main.copy_by_key(FieldId::Password, window, cx);
        Then::Done
    });
    let root = on_the_entry(root, view, |main, _: &CopyCode, window, cx| {
        main.copy_by_key(FieldId::Code, window, cx);
        Then::Done
    });
    let root = on_the_entry(root, view, |main, _: &CopyUrl, window, cx| {
        main.copy_by_key(FieldId::Address, window, cx);
        Then::Done
    });
    let root = in_menus(root, view, |main, _: &MainCopyInField, window, cx| {
        // In the name of a folder the key is the field's alone.
        if key_repeat::is_a_repeat() || main.name_has_focus(window, cx) {
            return Then::GoesOn;
        }
        main.close_menu(window, cx);
        // Text selected in the search field is what Cmd+C copies there.
        let selected = main
            .search
            .update(cx, |search, _| !search.selected_value().is_empty());
        if selected && main.search_has_focus(window, cx) {
            return Then::GoesOn;
        }
        if main.the_question().is_some() {
            main.copy_the_only(What::User, window, cx);
        } else {
            main.copy_by_key(FieldId::User, window, cx);
        }
        Then::Done
    });
    let root = on_the_entry(root, view, |main, _: &MainShowPassword, window, cx| {
        main.show_password(window, cx);
        Then::Done
    });
    let root = on_the_question(root, view);

    let root = on_the_keys::<MainToggleStar>(root, view, |main, keys, window, cx| {
        if keys == TheKeys::Entry
            && let Some(key) = main.live_or_say(window, cx)
        {
            main.toggle_star(&key, window, cx);
        }
        Then::Done
    });
    let root = on_the_keys::<DeleteEntry>(root, view, |main, keys, window, cx| {
        match keys {
            TheKeys::Entry => main.delete_by_key(window, cx),
            TheKeys::Folder(folder) => main.delete_folder(&folder, window, cx),
            TheKeys::Place | TheKeys::Nothing => {}
        }
        Then::Done
    });
    let root = in_menus(root, view, |main, _: &MainNewFolder, window, cx| {
        if !key_repeat::is_a_repeat() {
            main.begin_folder_here(window, cx);
        }
        Then::Done
    });
    let root = on(root, view, |main, _: &MainUndo, window, cx| {
        main.take_back(cx.background_executor().now(), window, cx);
        Then::Done
    });
    // "Undo" of the menu bar, and ⌘Z in the search field, are about what was
    // typed there. What went to the trash after that comes first. Then the
    // keyboard is in the list, where a key that is held down does nothing
    // more.
    let undoes = view.main.clone();
    let root = root.capture_action(move |_: &input::Undo, window, cx| {
        let taken = undoes.update(cx, |main, cx| {
            let not_the_typing = main.undo_means_a_change(window, cx);
            if not_the_typing {
                main.put_away(window, cx);
                main.take_back(cx.background_executor().now(), window, cx);
            }
            not_the_typing
        });
        if taken {
            cx.stop_propagation();
        }
    });
    let root = on_the_keys::<DuplicateEntry>(root, view, |main, keys, window, cx| {
        if keys == TheKeys::Entry {
            main.duplicate_shown(window, cx);
        }
        Then::Done
    });

    // The editor and the typing into another window are the old code's. It is
    // on the same element, so nothing goes on to it that is not the entry's.
    let root = on_the_keys::<EditEntry>(root, view, |main, keys, window, cx| {
        match keys {
            TheKeys::Entry => return main.edit_by_key(window, cx),
            TheKeys::Folder(folder) => main.begin_rename(&folder, window, cx),
            TheKeys::Place | TheKeys::Nothing => {}
        }
        Then::Done
    });
    let root = on_the_keys::<MoveEntryToGroup>(root, view, |main, keys, window, cx| {
        if keys == TheKeys::Entry {
            main.hand_over(window, cx)
        } else {
            Then::Done
        }
    });
    let root = on_the_entry(
        root,
        view,
        |main, _: &PerformAutoTypeForSelected, window, cx| main.hand_over(window, cx),
    );
    let starts = view.main.clone();
    let root = root.on_action(move |_: &NewEntry, window, cx| {
        if key_repeat::is_a_repeat() {
            return;
        }
        let begins = starts.update(cx, |main, cx| main.of_a_new_entry(window, cx));
        // The shell reads this view on the way, so it is not lent out.
        let new_entry = starts.read(cx).host.new_entry.clone();
        if let Some((title, folder)) = begins {
            new_entry(title, folder, window, cx);
        }
    });

    let types = view.main.clone();
    let root = root.on_key_down(move |press: &KeyDownEvent, window, cx| {
        let taken = types.update(cx, |main, cx| {
            main.keys_are_free(window) && main.type_into_search(press, window, cx)
        });
        if taken {
            cx.stop_propagation();
        }
    });
    (root, view.left_out.take())
}

/// A command of the window. It is about the window and not about a menu that
/// is open when it comes, or the name of a folder that is being written, by
/// its key or from the menu bar, so it puts that away first. It runs once for
/// each time its key goes down: a star that is held would go on and off, and
/// save the vault each time.
fn on<A: Action>(
    root: Div,
    view: &Frame,
    run: impl Fn(&mut MainView, &A, &mut Window, &mut Context<MainView>) -> Then + 'static,
) -> Div {
    in_menus(root, view, move |main, action, window, cx| {
        if key_repeat::is_a_repeat() {
            return Then::Done;
        }
        main.put_away(window, cx);
        run(main, action, window, cx)
    })
}

/// A command that means the entry on the screen, wherever the keyboard is.
fn on_the_entry<A: Action>(
    root: Div,
    view: &Frame,
    run: impl Fn(&mut MainView, &A, &mut Window, &mut Context<MainView>) -> Then + 'static,
) -> Div {
    if !view.entry {
        view.leaves_out::<A>();
        return root;
    }
    on(root, view, run)
}

/// What a key can mean on the page about a difference.
struct Asks {
    shows_a_password: bool,
    has_one_user: bool,
    has_one_password: bool,
}

/// The commands that mean something on the page about a difference as well. Of
/// two passwords the one to copy is said by the line that has the keyboard, and
/// the command is there.
fn on_the_question(root: Div, view: &Frame) -> Div {
    let Some(asks) = &view.asks else {
        return root;
    };
    let root = if asks.shows_a_password {
        on(root, view, |main, _: &MainShowPassword, window, cx| {
            main.show_both_passwords(window, cx);
            Then::Done
        })
    } else {
        root
    };
    let root = if asks.has_one_password {
        on(root, view, |main, _: &CopyPassword, window, cx| {
            main.copy_the_only(What::Password, window, cx);
            Then::Done
        })
    } else {
        root
    };
    if !asks.has_one_user {
        return root;
    }
    let root = on(root, view, |main, _: &CopyUsername, window, cx| {
        main.copy_the_only(What::User, window, cx);
        Then::Done
    });
    on(root, view, |main, _: &CopyUsernameFormerKey, window, cx| {
        main.copy_the_only(What::User, window, cx);
        Then::Done
    })
}

/// A command that means a folder or the entry, by where the keyboard is. That
/// is asked first: the menu of a folder shows its keys as well, and closes
/// then. While somebody writes the name of a folder it is about neither, and
/// the name stays open.
fn on_the_keys<A: Action>(
    root: Div,
    view: &Frame,
    run: impl Fn(&mut MainView, TheKeys, &mut Window, &mut Context<MainView>) -> Then + 'static,
) -> Div {
    if !view.at_the_keys::<A>() {
        view.leaves_out::<A>();
        return root;
    }
    in_menus(root, view, move |main, _: &A, window, cx| {
        if key_repeat::is_a_repeat() || main.naming.is_some() {
            return Then::Done;
        }
        let keys = main.the_keys_mean(window, cx);
        main.put_away(window, cx);
        run(main, keys, window, cx)
    })
}

/// A key that means the open menu while there is one.
fn in_menus<A: Action>(
    root: Div,
    view: &Frame,
    run: impl Fn(&mut MainView, &A, &mut Window, &mut Context<MainView>) -> Then + 'static,
) -> Div {
    let view = view.main.clone();
    root.on_action(move |action: &A, window, cx| {
        let then = view.update(cx, |main, cx| run(main, action, window, cx));
        if then == Then::GoesOn {
            cx.propagate();
        }
    })
}

impl MainView {
    /// Ends what is open for a moment: a menu, the calendar, and the naming of
    /// a folder, which keeps what was written. Under a dialog the name waits.
    pub(super) fn put_away(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menu(window, cx);
        self.security.close(window, cx);
        if !self.is_covered(cx) {
            self.end_name(true, window, cx);
        }
    }

    /// Whether the keyboard is where a letter starts a search: in the list,
    /// or nowhere but in the window itself.
    fn keys_are_free(&self, window: &Window) -> bool {
        self.list_is_on_screen()
            && (self.list_focus.is_focused(window) || self.host.focus.is_focused(window))
    }

    /// Whether the arrow keys and Return mean the list, and not a button or a
    /// zone of the sidebar the focus is on.
    pub(super) fn keys_mean_the_list(&self, window: &Window, cx: &gpui::App) -> bool {
        self.list_is_on_screen()
            && (self.keys_are_free(window)
                || self.search_has_focus(window, cx)
                || window.focused(cx).is_none())
    }

    fn step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) -> Then {
        if self.menu.is_some() {
            self.move_in_menu(delta, window, cx);
            return Then::Done;
        }
        if !self.keys_mean_the_list(window, cx) {
            return Then::GoesOn;
        }
        self.vm.step(delta);
        self.stepped(window, cx);
        Then::Done
    }

    fn step_to_end(&mut self, last: bool, window: &mut Window, cx: &mut Context<Self>) -> Then {
        if self.menu.is_some() {
            self.move_to_end_of_menu(last, window, cx);
            return Then::Done;
        }
        if !self.keys_mean_the_list(window, cx) {
            return Then::GoesOn;
        }
        if last {
            self.vm.pick_last();
        } else {
            self.vm.pick_first();
        }
        self.stepped(window, cx);
        Then::Done
    }

    fn stepped(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.acted(window, cx);
        self.show_its_vault(window, cx);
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
            let now = cx.background_executor().now();
            match at {
                Some(at) => self.run_menu_row(kind, at, now, window, cx),
                None => self.close_menu(window, cx),
            }
            return Then::Done;
        }
        if self.name_has_focus(window, cx) {
            self.end_name(true, window, cx);
            return Then::Done;
        }
        if !self.keys_mean_the_list(window, cx) {
            return Then::GoesOn;
        }
        // Nothing is deleted for good by Return in the list. That answer has a
        // button of its own.
        if self.deleting.is_some() {
            return Then::Done;
        }
        if self.vm.apart().is_some() {
            self.press_return_apart(window, cx);
        } else {
            let now = cx.background_executor().now();
            self.press(PressedBy::Return, now, window, cx);
        }
        Then::Done
    }

    /// Escape takes back one thing at a time. One that is held is one press.
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Then {
        if key_repeat::is_a_repeat() {
            return Then::Done;
        }
        if self.carrying.is_some() && cx.stop_active_drag(window) {
            return Then::Done;
        }
        let lies_over = self.menu.is_some() || self.naming.is_some() || self.security.is_open(cx);
        if self.shows_news() && !lies_over {
            self.close_news(window, cx);
            return Then::Done;
        }
        let step = esc(EscState {
            waiting_for_code: self.waits_for_code(),
            opened_since: self
                .waiting
                .as_ref()
                .is_some_and(|waiting| !waiting.over_another && self.lies_over_the_page()),
            popover: self.menu.is_some() || self.security.is_open(cx),
            naming: self.naming.is_some(),
            question: self.vm.asks() || self.deleting.is_some(),
            editing: false,
            changed: false,
            versions: self.vm.is_among_versions()
                && !self.search_has_focus(window, cx)
                && !self.in_the_sidebar(window),
            searching: self.vm.is_searching(),
            in_list: self.keys_are_free(window) || self.start_focus.is_focused(window),
        });
        match step {
            EscStep::StopWaiting => self.stop_waiting(cx),
            EscStep::ClosePopover if self.menu.is_some() => self.close_menu(window, cx),
            EscStep::ClosePopover => self.security.close(window, cx),
            EscStep::DropName => self.end_name(false, window, cx),
            EscStep::AnswerNo => {
                self.deleting = None;
                self.vm.answer_no();
                self.acted(window, cx);
                self.leave_the_page(window, cx);
            }
            EscStep::LeaveVersions => self.leave_versions(None, window, cx),
            EscStep::ClearSearch => {
                self.clear_search(window, cx);
                self.focus_list(window, cx);
            }
            // On "Security" there is a way back from an entry and from the
            // page behind it. The search field is left first.
            EscStep::GoToList | EscStep::Nothing
                if !self.search_has_focus(window, cx) && self.go_back(window, cx) => {}
            EscStep::GoToList => self.focus_list(window, cx),
            EscStep::LeaveEditor | EscStep::AskToSave | EscStep::Nothing => {}
        }
        Then::Done
    }

    /// The entry that is shown, for a key that uses or changes it. With one
    /// that is in the trash no such key does anything, and the head of the
    /// list says why. The buttons on its page do what they say.
    pub(super) fn live_or_say(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<EntryKey> {
        let now = cx.background_executor().now();
        if !self.means_the_entry(now, window, cx) {
            return None;
        }
        let page = self.vm.page().and_then(Page::entry)?;
        if !page.in_trash {
            return Some(page.key.clone());
        }
        self.say(tr!("main.action.restore_first"), cx);
        None
    }

    /// ⌘E on the page. A folder in the trash has a name to edit too, once it
    /// is back.
    fn edit_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Then {
        let now = cx.background_executor().now();
        if !self.means_the_entry(now, window, cx) {
            return Then::Done;
        }
        let folder = self.vm.page().and_then(Page::folder);
        if folder.is_some_and(|folder| folder.in_trash) {
            self.say(tr!("main.folder.restore_first"), cx);
            return Then::Done;
        }
        self.hand_over(window, cx)
    }

    /// Whether ⌘Z takes back what went to the trash or to another folder, and
    /// not what was typed into the search since, or into a name.
    fn undo_means_a_change(&self, window: &Window, cx: &gpui::App) -> bool {
        let now = cx.background_executor().now();
        let typing = self.name_has_focus(window, cx)
            || self.typed_since_deleting && self.search_has_focus(window, cx);
        self.vm.undoable(now).is_some() && !typing
    }

    /// Hands the entry that is shown to a command of the old window, which
    /// acts on that window's selection. Without one, or with one that is in
    /// the trash, the command ends here: it would take another entry.
    fn hand_over(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Then {
        let picked = self.vm.is_picked();
        let handed = self.live_or_say(window, cx).is_some_and(|key| {
            self.state.update(cx, |state, cx| {
                state.hand_over_entry(key.as_str(), picked, cx)
            })
        });
        if handed { Then::GoesOn } else { Then::Done }
    }

    /// What a new entry begins with: what was searched for without a match,
    /// and the folder the keyboard is on in the sidebar, or else the one that
    /// is shown. One that has just got its name is that folder too. `None`
    /// under a dialog, and while nobody can have read which one it is. Behind
    /// the page about a version nobody sees what is shown.
    pub(super) fn of_a_new_entry(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(SharedString, Option<String>)> {
        if !self.is_shown() || self.is_covered(cx) {
            return None;
        }
        let writes = self.naming.is_some();
        let keys = self.the_keys_mean(window, cx);
        self.put_away(window, cx);
        let folder = match keys {
            _ if writes => self.folder_at_the_keys(window, cx),
            TheKeys::Folder(folder) => Some(folder),
            TheKeys::Entry | TheKeys::Place => None,
            TheKeys::Nothing => return None,
        };
        let title = match self.vm.page() {
            Some(Page::NoMatch(page)) if self.page_is_on_screen() => page.query.clone(),
            _ => SharedString::default(),
        };
        let shown = match self.vm.place() {
            // "Security" shows no folder, whichever was open before.
            Place::Group(folder) if self.vm.apart().is_none() && self.list_is_on_screen() => {
                Some(folder.clone())
            }
            _ => None,
        };
        Some((title, folder.map(|id| id.to_string()).or(shown)))
    }
}
