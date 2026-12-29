//! The keys and menu items of the window, while a vault shows in it.
//!
//! They hang on the root of the window, so they work wherever the focus is,
//! and they come before the commands of the shell, which are on the same
//! element. A command means the entry that is shown and no other. What the
//! view does itself ends here. Typing into another app is the shell's: it
//! asks the view which entry that is ([`MainView::entry_to_type`]).
//!
//! While an entry is edited, the commands that use or change it do nothing.
//! Those that lead away from it wait until nothing can be lost. The ones that
//! take the vault from the screen belong to the shell, which asks the editor
//! first ([`MainView::holds_back`]).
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
use std::rc::Rc;
use std::slice;

use gpui::{
    Action, App, Context, Div, Entity, InteractiveElement as _, KeyContext, KeyDownEvent,
    Keystroke, SharedString, Window,
};

use gpui_component::input;

use super::edit::{Answer, Begin};
use super::on_screen::TheKeys;
use super::{MainView, menu::OpenMenu};
use crate::app::actions::{
    APP_CONTEXT, CopyCode, CopyPassword, CopyUrl, CopyUsername, CopyUsernameFormerKey, DeleteEntry,
    DuplicateEntry, EditEntry, FocusSearch, GeneratePassword, MAIN_CONTEXT, MainCopyInField,
    MainEscape, MainFirst, MainLast, MainMoveDown, MainMoveUp, MainNewFolder, MainPrimary,
    MainRowMenu, MainShowPassword, MainToggleSidebar, MainToggleStar, MainUndo, MoveEntryToGroup,
    NewEntry, PerformAutoTypeForSelected, SaveVault,
};
use crate::keepass::merge::question::What;
use crate::platform::key_repeat;
use crate::tr;
use crate::ui::vm::main::{EntryKey, EscState, EscStep, FieldId, Page, Place, PressedBy, esc};
use crate::ui::windows::hud;

/// Whether a command is done, or somebody else on the way of the key has to
/// have it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Then {
    Done,
    GoesOn,
}

/// The commands nobody listens for now. The shell has the same ones on the same
/// element, to say why nothing happens while something covers the entry.
#[derive(Default)]
pub struct LeftOut {
    commands: Vec<TypeId>,
    /// Those of them that would do something if an entry was shown.
    pub(super) for_want_of_an_entry: Rc<Vec<TypeId>>,
}

impl LeftOut {
    pub fn has<A: Action>(&self) -> bool {
        self.commands.contains(&TypeId::of::<A>())
    }
}

/// The view, and what a command about an entry or a folder can mean in the
/// frame that is drawn now. macOS offers a command of the menu bar as long as
/// somebody listens for it. So nobody listens for one that would do nothing,
/// and no item there offers what its key refuses. The key itself still comes,
/// and says so if all it wants is an entry ([`MainView::wants_an_entry_by_key`]).
struct Frame {
    main: Entity<MainView>,
    /// An entry is on the screen, for what works wherever the keyboard is.
    entry: bool,
    /// Something will be typed in a moment.
    counts_down: bool,
    /// An entry or a folder is.
    page: bool,
    /// The form for an entry is open, which has a list of the folders.
    form: bool,
    /// The same, also where the list has no room: a password in it can be copied.
    edits: bool,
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
            counts_down: hud::counts_down(cx),
            page,
            form: main.is_editing() && main.list_is_on_screen(),
            edits: main.is_editing(),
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
    /// to edit and can be deleted, and that is all, also for one of the trash
    /// on the page. In the form an entry can go to another folder.
    fn at_the_keys<A: Action>(&self) -> bool {
        let command = TypeId::of::<A>();
        let of_a_folder =
            [TypeId::of::<EditEntry>(), TypeId::of::<DeleteEntry>()].contains(&command);
        let of_the_form = command == TypeId::of::<MoveEntryToGroup>();
        match self.keys {
            TheKeys::Entry => self.entry || self.page && of_a_folder || self.form && of_the_form,
            TheKeys::Folder(_) => of_a_folder,
            TheKeys::Place | TheKeys::Nothing => false,
        }
    }

    /// Nobody listens for `A`. `for_want_of_an_entry`: with one it would do
    /// something.
    fn leaves_out<A: Action>(&self, for_want_of_an_entry: bool) {
        let left_out = &mut *self.left_out.borrow_mut();
        left_out.commands.push(TypeId::of::<A>());
        if for_want_of_an_entry {
            Rc::make_mut(&mut left_out.for_want_of_an_entry).push(TypeId::of::<A>());
        }
    }
}

/// `root`, the root of the window, with the commands of `view`. The shell adds
/// them only to a frame in which `view` shows and nothing lies over it, so
/// under a dialog there are none. A dialog that opened after the last frame
/// is what the way in asks for (`on_screen.rs`). The commands of the shell are
/// added after these, all but the ones that are left out here.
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
    let root = if view.edits {
        on(root, view, |main, _: &CopyPassword, window, cx| {
            main.copy_in_form_by_key(window, cx);
            Then::Done
        })
    } else {
        on_the_entry(root, view, |main, _: &CopyPassword, window, cx| {
            main.copy_by_key(FieldId::Password, window, cx);
            Then::Done
        })
    };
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
        // So it does in a field of the form.
        if main.is_editing() || selected && main.search_has_focus(window, cx) {
            return Then::GoesOn;
        }
        // On a page without a user the key does nothing, as in any other field.
        // If it went on, the field's own command would use it up.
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
        if main.undo_is_about_the_form(window, cx) {
            return if main.undo_in_the_editor(window, cx) {
                Then::Done
            } else {
                Then::GoesOn
            };
        }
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
            if main.undo_is_about_the_form(window, cx) {
                return main.undo_in_the_editor(window, cx);
            }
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

    let root = on_the_keys::<EditEntry>(root, view, |main, keys, window, cx| {
        match keys {
            TheKeys::Entry => main.edit_by_key(window, cx),
            TheKeys::Folder(folder) => main.begin_rename(&folder, window, cx),
            TheKeys::Place | TheKeys::Nothing => {}
        }
        Then::Done
    });
    let root = on_the_keys::<MoveEntryToGroup>(root, view, |main, keys, window, cx| {
        if keys == TheKeys::Entry {
            main.edit_shown(Begin::Places, window, cx);
        }
        Then::Done
    });
    // A menu that is open says which folder is meant, so it closes on the way.
    let root = in_menus(root, view, |main, _: &NewEntry, window, cx| {
        if !key_repeat::is_a_repeat() {
            main.begin_new_entry(false, window, cx);
        }
        Then::Done
    });
    let root = in_menus(root, view, |main, _: &GeneratePassword, window, cx| {
        if !key_repeat::is_a_repeat() {
            main.begin_new_entry(true, window, cx);
        }
        Then::Done
    });
    let root = on(root, view, |main, _: &SaveVault, window, cx| {
        if !main.is_editing() {
            return Then::GoesOn;
        }
        main.answer(Answer::Save, None, window, cx);
        Then::Done
    });

    // The typing into another window is the shell's. A press of its key ends
    // a countdown, also when the entry is not on the screen any more.
    let hands_over =
        |main: &mut MainView,
         _: &PerformAutoTypeForSelected,
         window: &mut Window,
         cx: &mut Context<MainView>| { main.hand_over(window, cx) };
    let root = if view.counts_down {
        on(root, view, hands_over)
    } else {
        on_the_entry(root, view, hands_over)
    };

    // A key comes here once no command took it.
    let left_out = view.left_out.take();
    let wanting = left_out.for_want_of_an_entry.clone();
    let types = view.main.clone();
    let root = root.on_key_down(move |press: &KeyDownEvent, window, cx| {
        let wants = is_a_key_of(&wanting, &press.keystroke, window, cx);
        let taken = types.update(cx, |main, cx| {
            main.keys_are_free(window) && main.type_into_search(press, window, cx)
                || wants && main.wants_an_entry_by_key(window, cx)
        });
        if taken {
            cx.stop_propagation();
        }
    });
    (root, left_out)
}

/// Whether `key` is bound to one of `commands` where the keyboard is.
pub(super) fn is_a_key_of(commands: &[TypeId], key: &Keystroke, window: &Window, cx: &App) -> bool {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let (bound, _) = keymap.bindings_for_input(slice::from_ref(key), &window.context_stack());
    bound
        .iter()
        .any(|binding| commands.contains(&binding.action().as_any().type_id()))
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
        view.leaves_out::<A>(true);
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
        // After ⌘⌫ on the last entry the head of the list offers the way back.
        // The next press must not put a sentence in its place.
        let deletes = TypeId::of::<A>() == TypeId::of::<DeleteEntry>();
        view.leaves_out::<A>(view.keys == TheKeys::Entry && !deletes);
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
    /// or nowhere but in the window itself. Beside the form it has to be in
    /// the list.
    fn keys_are_free(&self, window: &Window) -> bool {
        self.list_is_on_screen()
            && (self.list_focus.is_focused(window)
                || !self.is_editing() && self.host.focus.is_focused(window))
    }

    /// Whether the arrow keys and Return mean the list, and not a button or a
    /// zone of the sidebar the focus is on.
    pub(super) fn keys_mean_the_list(&self, window: &Window, cx: &gpui::App) -> bool {
        self.list_is_on_screen()
            && (self.keys_are_free(window)
                || self.search_has_focus(window, cx)
                || !self.is_editing() && window.focused(cx).is_none())
    }

    fn step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) -> Then {
        if self.menu.is_some() {
            self.move_in_menu(delta, window, cx);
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
            self.move_to_end_of_menu(last, window, cx);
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
        if self.deleting.is_some() {
            return Then::Done;
        }
        if self.vm.apart().is_some() {
            self.press_return_apart(window, cx);
        } else if self.vm.asks() || !self.signs_in_too_early(cx) {
            let now = cx.background_executor().now();
            self.press(PressedBy::Return, now, window, cx);
        }
        Then::Done
    }

    /// Escape takes back one thing at a time. One that is held is one press.
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Then {
        // One that is held would answer the question it has just asked, or
        // clear the search once the editor is closed.
        if key_repeat::is_a_repeat() || self.carrying.is_some() && cx.stop_active_drag(window) {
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
            popover: self.menu.is_some() || self.list_is_open() || self.security.is_open(cx),
            naming: self.naming.is_some(),
            question: self.asks_to_save() || self.vm.asks() || self.deleting.is_some(),
            editing: self.is_editing() && !self.search_has_focus(window, cx),
            changed: self.has_unsaved_entry(cx),
            versions: self.vm.is_among_versions()
                && !self.search_has_focus(window, cx)
                && !self.in_the_sidebar(window),
            searching: self.vm.is_searching(),
            in_list: self.keys_are_free(window) || self.start_focus.is_focused(window),
        });
        match step {
            EscStep::StopWaiting => self.stop_waiting(cx),
            EscStep::ClosePopover if self.list_is_open() => self.close_list(true, window, cx),
            EscStep::ClosePopover if self.menu.is_some() => self.close_menu(window, cx),
            EscStep::ClosePopover => self.security.close(window, cx),
            EscStep::DropName => {
                self.end_name(false, window, cx);
            }
            EscStep::AnswerNo if self.is_editing() => {
                self.answer(Answer::Keep, None, window, cx);
            }
            EscStep::AnswerNo => {
                self.deleting = None;
                self.vm.answer_no();
                self.acted(window, cx);
                self.leave_the_page(window, cx);
            }
            EscStep::LeaveVersions => self.leave_versions(None, window, cx),
            EscStep::ClearSearch => {
                self.take_focus(window, cx);
                self.clear_search(window, cx);
            }
            // On "Security" there is a way back from an entry and from the
            // page behind it. The search field is left first.
            EscStep::GoToList | EscStep::Nothing
                if !self.is_editing()
                    && !self.search_has_focus(window, cx)
                    && self.go_back(window, cx) => {}
            EscStep::GoToList => self.take_focus(window, cx),
            EscStep::LeaveEditor | EscStep::AskToSave => {
                self.answer(Answer::Leave, None, window, cx);
            }
            EscStep::Nothing => {}
        }
        Then::Done
    }

    /// The entry that is shown, for a key that uses or changes it. While it is
    /// edited there is none: what is in the form is not what is saved. With one
    /// that is in the trash no such key does anything, and the head of the
    /// list says why, as it does where no entry is shown. The buttons on its
    /// page do what they say.
    pub(super) fn live_or_say(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<EntryKey> {
        let now = cx.background_executor().now();
        if !self.means_the_entry(now, window, cx) {
            if self.means_no_entry(now, cx) {
                self.say(tr!("main.action.select_first"), cx);
            }
            return None;
        }
        let page = self.vm.page().and_then(Page::entry)?;
        if !page.in_trash {
            return Some(page.key.clone());
        }
        self.say(tr!("main.action.restore_first"), cx);
        None
    }

    /// The key of a command that nobody listens for, because no entry is shown.
    /// Whether it is used up: then the head of the list says why nothing
    /// happened. macOS offers a key that is not used up to the menu bar, where
    /// the command is gray, and beeps.
    fn wants_an_entry_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.catch_up(window, cx);
        if !self.means_no_entry(cx.background_executor().now(), cx) {
            return false;
        }
        if !key_repeat::is_a_repeat() {
            self.put_away(window, cx);
            self.say(tr!("main.action.select_first"), cx);
        }
        true
    }

    /// ⌘E on the page. A folder in the trash has a name to edit too, once it
    /// is back.
    fn edit_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        if !self.means_the_entry(now, window, cx) {
            return;
        }
        let folder = self.vm.page().and_then(Page::folder);
        if folder.is_some_and(|folder| folder.in_trash) {
            self.say(tr!("main.folder.restore_first"), cx);
            return;
        }
        self.edit_shown(Begin::Name, window, cx);
    }

    /// Whether ⌘Z is about the form that is open. From the list, the sidebar
    /// and the search it takes back what went to the trash or to another
    /// folder, if that is what somebody did last there.
    fn undo_is_about_the_form(&self, window: &Window, cx: &gpui::App) -> bool {
        let is_elsewhere = self.list_focus.is_focused(window)
            || self.in_the_sidebar(window)
            || self.search_has_focus(window, cx);
        self.is_editing() && !(is_elsewhere && self.undo_means_a_change(window, cx))
    }

    /// Whether ⌘Z takes back what went to the trash or to another folder, and
    /// not what was typed into the search since, or into a name.
    fn undo_means_a_change(&self, window: &Window, cx: &gpui::App) -> bool {
        let now = cx.background_executor().now();
        let typing = self.name_has_focus(window, cx)
            || self.typed_since_deleting && self.search_has_focus(window, cx);
        self.vm.undoable(now).is_some() && !typing
    }

    /// Typing into another window is the shell's, and about the entry that is
    /// shown. Without one, or with one that is in the trash, the command ends
    /// here.
    fn hand_over(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Then {
        match self.live_or_say(window, cx) {
            Some(_) => Then::GoesOn,
            None => Then::Done,
        }
    }

    /// The entry such a command is about. Behind the form or the page about a
    /// version there is none.
    pub(crate) fn entry_to_type(&self) -> Option<String> {
        let page = self.vm.page().and_then(Page::entry)?;
        let types = self.page_is_on_screen() && !page.in_trash;
        types.then(|| page.key.as_str().to_string())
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
