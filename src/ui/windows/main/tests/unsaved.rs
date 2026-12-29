//! What the main window shows, for the tests of the other windows. Most of it
//! is about an entry that nobody has saved, and what that holds up there.

use super::*;
use crate::app::actions::NewEntry;
use crate::app::with_shared_shell;
use crate::ui::vm::main::Does;

/// The view of the main window.
pub(crate) fn view(cx: &mut TestAppContext) -> Entity<MainView> {
    let view = cx.update(|cx| with_shared_shell(cx, |shell, _| shell.main_view_for_test()));
    view.expect("the view of the main window")
}

/// Somebody begins a new entry and types its name. What waits in the
/// background goes on waiting.
pub(crate) fn begin(cx: &mut TestAppContext, main: AnyWindowHandle) {
    main.update(cx, |_, window, cx| {
        window.dispatch_action(Box::new(NewEntry), cx);
    })
    .expect("the main window");
    let view = view(cx);
    main.update(cx, |_, window, cx| {
        view.update(cx, |view, cx| view.type_the_name("Router", window, cx));
    })
    .expect("the main window");
    assert!(is_there(cx));
}

pub(crate) fn is_there(cx: &mut TestAppContext) -> bool {
    view(cx).read_with(cx, |view, cx| view.has_unsaved_entry(cx))
}

/// Whether the main window asks what to do with it.
pub(crate) fn is_asked_about(cx: &mut TestAppContext) -> bool {
    view(cx).read_with(cx, |view, _| view.asks_to_save())
}

/// The password in the form, if one is open.
pub(crate) fn password(cx: &mut TestAppContext) -> Option<String> {
    view(cx).read_with(cx, |view, _| view.password_in_the_form())
}

/// Whether the main window shows what is to be decided about its vault.
pub(crate) fn is_at_the_questions(cx: &mut TestAppContext) -> bool {
    view(cx).read_with(cx, |view, _| view.vm.differences().is_some())
}

/// Whether a copy in the main window waits for the next one-time code.
pub(crate) fn waits_for_code(cx: &mut TestAppContext) -> bool {
    view(cx).read_with(cx, |view, _| view.waits_for_code())
}

/// Closes the form, whatever is in it.
pub(crate) fn leave(cx: &mut TestAppContext, main: AnyWindowHandle) {
    cx.simulate_keystrokes(main, "escape");
    cx.run_until_parked();
    if is_there(cx) {
        give_up(cx, main);
    }
}

/// The answer "Discard".
pub(crate) fn give_up(cx: &mut TestAppContext, main: AnyWindowHandle) {
    answer(cx, main, "cmd-backspace");
}

/// The answer "Keep editing".
pub(crate) fn keep(cx: &mut TestAppContext, main: AnyWindowHandle) {
    answer(cx, main, "escape");
    assert!(is_there(cx));
}

fn answer(cx: &mut TestAppContext, main: AnyWindowHandle, key: &str) {
    assert!(is_asked_about(cx));
    // As long as it takes to read the question.
    cx.executor().advance_clock(QUESTION_RESTS);
    cx.run_until_parked();
    cx.simulate_keystrokes(main, key);
    cx.run_until_parked();
    assert!(!is_asked_about(cx));
}

/// Somebody begins a folder there, in the one called `inside` or at the top,
/// and writes its name. Nothing has kept it yet.
pub(crate) fn begin_a_folder(
    cx: &mut TestAppContext,
    main: AnyWindowHandle,
    inside: Option<&str>,
    name: &str,
) {
    write_a_name(cx, main, name, |view, window, cx| {
        let inside = inside.map(|folder| folder_called(view, folder, cx));
        view.begin_folder(inside, window, cx);
    });
}

/// The same with another name for the folder called `folder`.
pub(crate) fn rename_a_folder(
    cx: &mut TestAppContext,
    main: AnyWindowHandle,
    folder: &str,
    name: &str,
) {
    write_a_name(cx, main, name, |view, window, cx| {
        let folder = folder_called(view, folder, cx);
        view.begin_rename(&folder, window, cx);
    });
}

fn write_a_name(
    cx: &mut TestAppContext,
    main: AnyWindowHandle,
    name: &str,
    begin: impl FnOnce(&mut MainView, &mut Window, &mut Context<MainView>),
) {
    in_the_view(cx, main, |view, window, cx| {
        window.activate_window();
        begin(view, window, cx);
    });
    cx.simulate_input(main, name);
    cx.run_until_parked();
    assert!(is_naming(cx), "the test needs a name that is not kept");
}

/// Whether the name of a folder is being written there.
pub(crate) fn is_naming(cx: &mut TestAppContext) -> bool {
    view(cx).read_with(cx, |view, _| view.naming.is_some())
}

fn folder_called(view: &MainView, name: &str, cx: &gpui::App) -> SharedString {
    let vault = view.state.read(cx).open_vault().expect("an open vault");
    let mut look = vec![&vault.snapshot().root];
    while let Some(group) = look.pop() {
        if group.name == name {
            return group.id.clone().into();
        }
        look.extend(&group.groups);
    }
    panic!("no folder called {name}");
}

/// Somebody is asked there whether to delete the entry with this id, which is
/// in the trash, for good.
pub(crate) fn ask_to_delete(cx: &mut TestAppContext, main: AnyWindowHandle, id: &str) {
    in_the_view(cx, main, |view, window, cx| {
        let vault = view.state.read(cx).open_vault().expect("an open vault");
        let key = EntryKey::new(vault.id().session(), id);
        view.go_to(Place::Trash, window, cx);
        view.pick(&key, window, cx);
        view.run(&key, Does::DeleteForever, window, cx);
    });
    assert!(asks_to_delete(cx), "it asks first");
}

pub(crate) fn asks_to_delete(cx: &mut TestAppContext) -> bool {
    view(cx).read_with(cx, |view, _| view.deleting.is_some())
}

fn in_the_view(
    cx: &mut TestAppContext,
    main: AnyWindowHandle,
    act: impl FnOnce(&mut MainView, &mut Window, &mut Context<MainView>),
) {
    let view = view(cx);
    main.update(cx, |_, window, cx| {
        view.update(cx, |view, cx| act(view, window, cx));
    })
    .expect("the main window");
    cx.run_until_parked();
}
