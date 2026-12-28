//! What reaches the window from outside: a file from the Finder without a
//! window, the dialogs of macOS that are answered late, a file that is held
//! over it, and the other windows.

use std::time::SystemTime;

use global_hotkey::{GlobalHotKeyEvent, HotKeyState};

use super::together::{is_in_front, to_the_front, with_all_windows};
use super::*;
use crate::app::services::emergency_sheet::system::PRINTED;
use crate::app::services::hotkeys;
use crate::app::start::Place;
use crate::app::with_shared_shell;
use crate::autotype::hotkey::fake as os;
use crate::platform::open_panel::fake as open_panel;
use crate::ui::ds::a11y_prefs::fake::VOICEOVER;
use crate::ui::vm::start::ChoiceOf;
use crate::ui::windows::main::tests::unsaved;
use crate::ui::windows::panel;
use crate::ui::windows::panel::tests::run_in_own_home;

fn some_file(name: &str) -> PathBuf {
    let file = home().join(name);
    fs::write(&file, b"some file").unwrap();
    file
}

/// After ⌘W, and after a login that opened FerrisPass without a window.
#[gpui::test]
fn a_file_brings_the_window_with_it(cx: &mut TestAppContext) {
    for was_open in [true, false] {
        let state = prepare(cx);
        cx.update(|cx| cx.set_global(window::ComesWithTheApp));
        if was_open {
            cx.update(|cx| open(state.clone(), cx));
            cx.run_until_parked();
            the_window(cx, state.clone(), Rc::default()).close(cx);
        }
        assert_eq!(cx.update(|cx| cx.windows().len()), 0);
        let file = some_file("Doppelklick.kdbx");
        cx.update(|cx| incoming::open(file.clone(), cx));
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.windows().len()), 1);
        let app = the_window(cx, state, Rc::default());
        app.on(cx, Step::Unlock);
        assert_eq!(
            app.flow(cx, |flow| flow.chosen().map(PathBuf::from)),
            Some(file)
        );
        app.close(cx);
    }
}

/// Somebody lets FerrisPass open at login before there is a vault. Nobody has
/// asked for a window then, and the first one is for the Dock.
#[gpui::test]
fn a_login_without_a_vault_shows_no_window(cx: &mut TestAppContext) {
    let state = prepare(cx);
    cx.update(|cx| {
        cx.set_global(window::ComesWithTheApp);
        crate::app::open_main_window_at_login_for_test(cx, state.clone());
    });
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 0);
    cx.update(crate::app::show_main_window);
    cx.run_until_parked();
    the_window(cx, state, Rc::default()).on(cx, Step::Welcome);
}

/// A crash can leave a file with a password for SAP GUI. Without a vault there
/// is no main window, and at login no window at all, and the file goes anyway.
#[gpui::test]
fn a_start_without_a_vault_deletes_what_a_crash_has_left(cx: &mut TestAppContext) {
    let test = "a_start_without_a_vault_deletes_what_a_crash_has_left";
    if !run_in_own_home(module_path!(), test) {
        return;
    }
    let folder = crate::launch::launch_dir().expect("the launch folder");
    let left = |name: &str, seconds: u64| {
        let path = folder.join(name);
        let then = SystemTime::now() - Duration::from_secs(seconds);
        let file = fs::File::create(&path).expect("a file");
        file.set_modified(then).expect("its age");
        path
    };
    for on_screen in [true, false] {
        let state = prepare(cx);
        cx.update(|cx| cx.set_global(window::ComesWithTheApp));
        let old = left("old.sapc", 90);
        let young = left("young.sapc", 5);
        cx.update(|cx| {
            if on_screen {
                crate::app::open_main_window_for_test(cx, state.clone());
            } else {
                crate::app::open_main_window_at_login_for_test(cx, state.clone());
            }
        });
        cx.run_until_parked();
        assert!(cx.update(|cx| with_shared_shell(cx, |_, _| ())).is_none());
        assert!(!old.exists(), "on screen: {on_screen}");
        assert!(young.exists(), "somebody may be signing in with it");

        // The young one gets old, and another sign-in begins.
        left("young.sapc", 125);
        let another = left("another.sapc", 5);
        cx.executor().advance_clock(Duration::from_secs(120));
        cx.run_until_parked();
        assert!(!young.exists(), "the second look, on screen: {on_screen}");
        assert!(another.exists());
        if on_screen {
            the_window(cx, state, Rc::default()).close(cx);
        }
    }
}

/// Before there is a vault, the shortcut of Quick Access does what the icon in
/// the menu bar does: the panel says that nothing is set up yet, and Return
/// leads to this window, also when it lies behind another app or is closed, and
/// after a login that has shown none.
#[gpui::test]
fn quick_access_leads_to_the_window(cx: &mut TestAppContext) {
    os::reset();
    let state = with_all_windows(cx);
    cx.update(|cx| crate::app::open_main_window_at_login_for_test(cx, state.clone()));
    cx.run_until_parked();
    assert!(cx.update(|cx| cx.windows()).is_empty());
    let by_the_shortcut = |cx: &mut TestAppContext| {
        let id = cx.update(|cx| hotkeys::registered(cx).quick_access);
        let state = HotKeyState::Pressed;
        let id = id.expect("macOS has the shortcut");
        os::send(GlobalHotKeyEvent { id, state });
        cx.executor().advance_clock(Duration::from_millis(40));
        cx.run_until_parked();
    };
    let by_the_icon = |cx: &mut TestAppContext| {
        cx.update(panel::open);
        cx.run_until_parked();
    };
    for closes in [false, true, false] {
        for by_key in [true, false] {
            let was_there = cx.update(|cx| handle(cx)).is_some();
            if by_key {
                by_the_shortcut(cx);
            } else {
                by_the_icon(cx);
            }
            let panel = cx.update(|cx| panel::for_test(cx).0).expect("the panel");
            to_the_front(cx, panel);
            let buttons = VisualTestContext::from_window(panel, cx)
                .update(|window, _| gpui_base::test_support::snapshots(window));
            let mut names = buttons.iter().filter_map(|button| button.label());
            assert!(names.any(|name| name == "Set up"), "it says what to do");
            cx.simulate_keystrokes(panel, "enter");
            cx.run_until_parked();
            assert!(!cx.update(|cx| panel::is_open(cx)));
            let there = cx.update(|cx| handle(cx)).expect("the window");
            // macOS puts a new window in front by itself, the platform of the
            // tests does not.
            assert!(is_in_front(cx, there) || !was_there);
            VisualTestContext::from_window(there, cx).deactivate_window();
            if closes {
                the_window(cx, state.clone(), Rc::default()).close(cx);
                assert!(cx.update(|cx| cx.windows()).is_empty());
            }
        }
    }
}

/// Two clicks in the Dock before the window is there.
#[gpui::test]
fn there_is_one_window(cx: &mut TestAppContext) {
    let state = prepare(cx);
    cx.update(|cx| {
        cx.set_global(window::ComesWithTheApp);
        open(state.clone(), cx);
        open_the_main_window(cx);
        open(state.clone(), cx);
    });
    cx.run_until_parked();
    let windows = cx.update(|cx| cx.windows());
    assert_eq!(windows, [cx.update(|cx| handle(cx)).unwrap()]);
    cx.update(|cx| open(state.clone(), cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows()), windows);
}

/// A dialog belongs to the vault it was opened for.
#[gpui::test]
fn a_key_file_is_for_the_vault_it_was_asked_for(cx: &mut TestAppContext) {
    let app = start(cx);
    let [first, second] = ["Davor.kdbx", "Danach.kdbx"].map(some_file);
    let key_file = some_file("Schlüssel.keyx");
    let chosen = |cx: &mut TestAppContext| app.key_file(cx);
    let ask = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| view.choose_a_key_file(window, cx));
        assert!(cx.did_prompt_for_paths());
    };
    let answer = |cx: &mut TestAppContext| {
        cx.simulate_path_prompt_response(|_| Some(vec![key_file.clone()]));
        cx.run_until_parked();
    };
    let opens = |cx: &mut TestAppContext, file: &PathBuf| {
        cx.update(|cx| incoming::open(file.clone(), cx));
        cx.run_until_parked();
    };
    opens(cx, &first);
    ask(cx);
    opens(cx, &second);
    answer(cx);
    assert_eq!(chosen(cx), None, "of another vault");
    ask(cx);
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    answer(cx);
    assert_eq!(chosen(cx), None, "from before a lock");
    ask(cx);
    app.keys(cx, "escape");
    opens(cx, &second);
    answer(cx);
    assert_eq!(chosen(cx), None, "from an earlier visit");
    ask(cx);
    answer(cx);
    assert_eq!(chosen(cx), Some(key_file.clone()));
}

/// As on the lock screen of the main window: one dialog at a time, and what
/// somebody does last counts.
#[gpui::test]
fn the_newest_word_about_the_key_file_counts(cx: &mut TestAppContext) {
    let app = start(cx);
    cx.update(|cx| incoming::open(some_file("Zwei Dialoge.kdbx"), cx));
    cx.run_until_parked();
    let [late, dropped] = ["Spät.keyx", "Neu.keyx"].map(some_file);
    let ask = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| view.choose_a_key_file(window, cx));
        cx.run_until_parked();
    };
    let answer = |cx: &mut TestAppContext| {
        cx.simulate_path_prompt_response(|_| Some(vec![late.clone()]));
        cx.run_until_parked();
    };
    open_panel::finds(true);
    ask(cx);
    ask(cx);
    assert_eq!(open_panel::take(), (1, 0));
    for counts in [None, Some(dropped)] {
        ask(cx);
        app.with(cx, |view, window, cx| match counts.clone() {
            Some(file) => view.drop_a_key_file(file, window, cx),
            None => view.use_key_file(None, window, cx),
        });
        cx.run_until_parked();
        answer(cx);
        assert!(!cx.did_prompt_for_paths(), "there was only one");
        assert_eq!(app.key_file(cx), counts);
    }
}

/// A folder that is chosen once the page is another one changes nothing.
#[gpui::test]
fn a_folder_is_for_the_page_it_was_asked_on(cx: &mut TestAppContext) {
    let app = start(cx);
    let folder = home().join("Zu spät");
    fs::create_dir_all(&folder).unwrap();
    app.keys(cx, "1");
    let ask = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| {
            view.choose_place(ChoiceOf::Other, window, cx)
        });
        assert!(cx.did_prompt_for_paths());
    };
    let answer = |cx: &mut TestAppContext| {
        cx.simulate_path_prompt_response(|_| Some(vec![folder.clone()]));
        cx.run_until_parked();
        app.flow(cx, |flow| flow.place() == &Place::Folder(folder.clone()))
    };
    ask(cx);
    app.keys(cx, "enter");
    app.on(cx, Step::Words);
    assert!(!answer(cx));
    app.keys(cx, "escape");
    ask(cx);
    app.keys(cx, "enter");
    app.keys(cx, "escape");
    app.on(cx, Step::Place);
    assert!(!answer(cx), "from an earlier visit");
    ask(cx);
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    app.on(cx, Step::Place);
    assert!(!answer(cx), "from before a lock");
    ask(cx);
    assert!(answer(cx));
}

#[gpui::test]
fn a_file_is_for_the_visit_it_was_asked_on(cx: &mut TestAppContext) {
    let app = start(cx);
    let ask = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| view.choose_a_file(window, cx));
        assert!(cx.did_prompt_for_paths());
    };
    let answer = |cx: &mut TestAppContext| {
        cx.simulate_path_prompt_response(|_| Some(vec![some_file("Hin und her.kdbx")]));
        cx.run_until_parked();
    };
    app.keys(cx, "2");
    ask(cx);
    app.keys(cx, "escape");
    app.on(cx, Step::Welcome);
    app.keys(cx, "2");
    answer(cx);
    app.on(cx, Step::Open);
    ask(cx);
    answer(cx);
    app.on(cx, Step::Unlock);
}

/// The PDF is the one that was asked for, whatever came after the question.
#[gpui::test]
fn a_pdf_is_saved_wherever_the_pages_are_by_then(cx: &mut TestAppContext) {
    for closes in [false, true] {
        let app = start(cx);
        app.with_a_vault(cx, &format!("Als PDF {closes}"));
        let pdf = home().join(format!("Notfallblatt {closes}.pdf"));
        app.with(cx, |view, _, cx| view.save_as_pdf(cx));
        assert!(cx.did_prompt_for_new_path());
        app.with(cx, |view, _, cx| view.act(cx, FirstStart::sheet_done));
        app.on(cx, Step::Ready);
        let app = if closes {
            app.close(cx);
            // Nothing is left of the window, as in the app.
            drop(app);
            cx.run_until_parked();
            None
        } else {
            Some(app)
        };
        cx.simulate_new_path_selection(|_| Some(pdf.clone()));
        cx.run_until_parked();
        assert!(pdf.exists(), "somebody chose a place and pressed Save");
        if let Some(app) = app {
            app.close(cx);
        }
    }
}

/// The dialog is on the window that asked for it. It comes up a moment later,
/// and not if that window is behind another one by then, or after a lock.
#[gpui::test]
fn the_print_dialog_is_on_this_window(cx: &mut TestAppContext) {
    let app = start(cx);
    app.with_a_vault(cx, "Auf Papier");
    cx.update(open_the_main_window);
    cx.run_until_parked();
    let main = cx.update(|cx| actions::main_window(cx)).expect("beside it");
    let to_the_front = |window: AnyWindowHandle, cx: &mut TestAppContext| {
        window
            .update(cx, |_, window, _| window.activate_window())
            .unwrap();
        cx.run_until_parked();
    };
    let dialogs = |locks: bool, cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| {
            view.go_on(window, cx);
            if locks {
                cx.defer(|cx| lock_all(LockReason::Session, cx));
            }
        });
        cx.run_until_parked();
        let printed = PRINTED.take().into_iter().map(|(_, on)| on);
        printed.collect::<Vec<_>>()
    };
    to_the_front(main, cx);
    assert_eq!(dialogs(false, cx), []);
    to_the_front(app.window, cx);
    assert_eq!(dialogs(true, cx), []);
    app.on(cx, Step::Sheet);
    assert_eq!(dialogs(false, cx), [app.window]);
}

/// A vault whose last change is not in its file waits behind the lock. The
/// main window says so and helps, and the last page leads there.
#[gpui::test]
fn a_vault_that_waits_for_its_save_is_for_the_main_window(cx: &mut TestAppContext) {
    let app = start(cx);
    app.with_a_vault(cx, "Ohne Datei");
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::sheet_done));
    // Somebody takes the file away, so there is nothing to save to.
    fs::remove_file(file("Ohne Datei")).unwrap();
    app.state.update(cx, |state, cx| state.save_async(cx));
    cx.update(|cx| lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    let waits = |cx: &mut TestAppContext| {
        app.state
            .read_with(cx, |state, _| state.failed_save_behind_the_lock())
    };
    assert_eq!(waits(cx).as_deref(), Some("Ohne Datei.kdbx"));
    // Nothing here says so. The words wait for the window that has a place
    // for them.
    let words = (app.state).update(cx, |state, _| state.take_pending_notice());
    let not_saved = tr!("lock.not_saved", vault = "Ohne Datei.kdbx");
    assert_eq!(words.as_deref(), Some(&*not_saved));
    app.on(cx, Step::Ready);
    app.keys(cx, "enter enter");
    cx.run_until_parked();
    assert!(!app.is_there(cx));
    assert!(waits(cx).is_some(), "the change is still there");
    let says_so = cx.update(|cx| with_shared_shell(cx, |shell, cx| shell.waiting_lock(cx)));
    assert!(says_so.expect("the main window").is_some());
}

// ------------------------------------------------------- a file in the air --

fn hold(app: &Start, cx: &mut TestAppContext) -> bool {
    let position = point(px(200.), px(300.));
    let paths = ExternalPaths([some_file("Gehalten.kdbx")].into_iter().collect());
    let mut cx = app.see(cx);
    cx.simulate_event(FileDropEvent::Entered { position, paths });
    cx.simulate_event(FileDropEvent::Pending { position });
    cx.run_until_parked();
    cx.debug_bounds("fp-drop-area").is_some()
}

/// A key file that was chosen just then is taken. The caret waits for the
/// field.
#[gpui::test]
fn a_key_file_is_taken_under_a_held_file(cx: &mut TestAppContext) {
    let app = start(cx);
    cx.update(|cx| incoming::open(some_file("Unter dem Schlüssel.kdbx"), cx));
    cx.run_until_parked();
    app.with(cx, |view, window, cx| view.choose_a_key_file(window, cx));
    assert!(hold(&app, cx));
    let key_file = some_file("Gehalten.keyx");
    cx.simulate_path_prompt_response(|_| Some(vec![key_file.clone()]));
    cx.run_until_parked();
    assert_eq!(app.key_file(cx), Some(key_file));
    app.see(cx).simulate_event(FileDropEvent::Exited);
    cx.run_until_parked();
    app.type_text(cx, "abc");
    assert_eq!(app.secrets(cx), ["", "", "abc"]);
}

/// A key file that is dropped on the lock screen goes with the password there.
/// On any other page there is nothing it could be for.
#[gpui::test]
fn a_key_file_can_be_dropped_on_the_lock_screen(cx: &mut TestAppContext) {
    let app = start(cx);
    let key_file = some_file("Vom Schreibtisch.keyx");
    let drops = |cx: &mut TestAppContext| {
        let position = point(px(200.), px(300.));
        let paths = ExternalPaths([key_file.clone()].into_iter().collect());
        let mut view = app.see(cx);
        view.simulate_event(FileDropEvent::Entered { position, paths });
        view.simulate_event(FileDropEvent::Pending { position });
        view.simulate_event(FileDropEvent::Submit { position });
        cx.run_until_parked();
    };
    // It is said to be no vault, like any other file that is none.
    drops(cx);
    app.on(cx, Step::Open);
    cx.update(|cx| incoming::open(some_file("Mit Schlüssel.kdbx"), cx));
    cx.run_until_parked();
    app.on(cx, Step::Unlock);
    drops(cx);
    app.on(cx, Step::Unlock);
    assert_eq!(app.key_file(cx), Some(key_file.clone()));
    app.type_text(cx, "abc");
    assert_eq!(app.secrets(cx), ["", "", "abc"]);
}

/// The page that comes under a held file may be one that takes none.
#[gpui::test]
fn a_page_that_takes_no_file_does_not_ask_for_one(cx: &mut TestAppContext) {
    let app = start(cx);
    let words = app.up_to_the_words(cx, "Unter der Datei");
    app.type_text(cx, &words);
    assert!(hold(&app, cx));
    app.with(cx, |view, window, cx| view.go_on(window, cx));
    app.on(cx, Step::Sheet);
    assert!(app.see(cx).debug_bounds("fp-drop-area").is_none());
    assert!(!hold(&app, cx));
}

/// Nothing of the page is there under the file, neither for Tab nor for
/// Return, and other programs are not kept from the keys for a field nobody
/// sees. Once the file is gone the caret is back where it was.
#[gpui::test]
fn the_page_comes_back_from_under_a_file(cx: &mut TestAppContext) {
    let lets_go = |app: &Start, cx: &mut TestAppContext| {
        app.see(cx).simulate_event(FileDropEvent::Exited);
        cx.run_until_parked();
    };
    let app = start(cx);
    app.up_to_the_words(cx, "Darunter");
    app.type_text(cx, "eins zwei");
    let at = |cx: &mut TestAppContext| app.with(cx, |view, window, _| view.slots.focused(window));
    assert_eq!(at(cx), Some(1));
    assert!(hold(&app, cx));
    assert!(app.see(cx).debug_bounds("fp-slot-1").is_none());
    assert!(app.see(cx).debug_bounds("fp-main-action").is_none());
    app.type_text(cx, "drei");
    app.keys(cx, "enter");
    app.on(cx, Step::Confirm);
    lets_go(&app, cx);
    assert_eq!(at(cx), Some(1));
    app.type_text(cx, "n");
    let words = app.flow(cx, |flow| [0, 1].map(|n| flow.recall().word(n).to_owned()));
    assert_eq!(words, ["eins", "zwein"]);

    cx.update(|cx| incoming::open(some_file("Darunter auch.kdbx"), cx));
    cx.run_until_parked();
    app.type_text(cx, "abc");
    assert!(app.password_has_the_caret(cx) && holds(cx));
    assert!(hold(&app, cx));
    assert!(!holds(cx));
    app.type_text(cx, "nobody sees this");
    lets_go(&app, cx);
    assert!(app.password_has_the_caret(cx) && holds(cx));
    app.type_text(cx, "d");
    assert_eq!(app.secrets(cx)[2], "abcd");
}

/// Somebody drops a letter. The page that says so is there at once, and does
/// not slide up beside what went wrong.
#[gpui::test]
fn nothing_slides_beside_what_went_wrong(cx: &mut TestAppContext) {
    let letter = some_file("Brief.txt");
    for goes_wrong in [false, true] {
        let app = start(cx);
        app.see(cx)
            .simulate_click(point(px(5.), px(200.)), Modifiers::default());
        app.on(cx, Step::Welcome);
        let edge = |cx: &mut TestAppContext| {
            let bounds = app.see(cx).debug_bounds("fp-start-sheet");
            bounds.expect("the sheet").top()
        };
        let before = edge(cx);
        app.with(cx, |view, window, cx| {
            match goes_wrong {
                true => view.take_file(letter.clone(), cx),
                false => view.act(cx, FirstStart::existing_file),
            }
            window.refresh();
        });
        app.on(cx, Step::Open);
        assert_eq!(edge(cx) == before, !goes_wrong);
        app.close(cx);
        cx.run_until_parked();
    }
}

/// Straight from this window over another one of FerrisPass there is a file in
/// the air all the time.
#[gpui::test]
fn a_file_that_left_the_window_is_not_over_it(cx: &mut TestAppContext) {
    use gpui::InputEvent as _;

    let app = start(cx);
    assert!(hold(&app, cx));
    let is_held = app.window.update(cx, |_, window, cx| {
        window.dispatch_event(FileDropEvent::Exited.to_platform_input(), cx);
        app.view.read(cx).held.is_some()
    });
    assert!(!is_held.unwrap());
}

// ------------------------------------------------------- the other windows --

/// Closing the last window locks, also after the main window went on its own.
#[gpui::test]
fn the_last_window_locks(cx: &mut TestAppContext) {
    let app = start(cx);
    app.with_a_vault(cx, "Letztes Fenster");
    cx.update(|cx| cx.remove_global::<actions::MainWindow>());
    app.close(cx);
    assert!(!app.is_there(cx));
    assert!(
        !app.state.read_with(cx, |state, _| state.has_any_unlocked()),
        "a vault stayed open without a window"
    );
}

/// An entry that is not saved yet belongs to the main window. This one can go
/// without it, and the entry stays.
#[gpui::test]
fn an_unsaved_entry_does_not_hold_the_window_back(cx: &mut TestAppContext) {
    let app = start(cx);
    app.with_a_vault(cx, "Ungesichert");
    cx.update(open_the_main_window);
    cx.run_until_parked();
    let main = cx.update(|cx| actions::main_window(cx)).expect("beside it");
    assert_ne!(main, app.window);
    unsaved::begin(cx, main);
    app.close(cx);
    assert!(!app.is_there(cx));
    assert_eq!(cx.update(|cx| cx.windows()), [main]);
    app.state.read_with(cx, |state, _| {
        assert!(state.has_any_unlocked());
    });
    assert!(unsaved::is_there(cx) && !unsaved::is_asked_about(cx));
}

/// VoiceOver can be switched on while the window is in front.
#[gpui::test]
fn voiceover_is_asked_for_at_every_picture(cx: &mut TestAppContext) {
    let app = start(cx);
    for runs in [true, false] {
        VOICEOVER.set(runs);
        app.with(cx, |_, window, _| window.refresh());
        let assistive = app.view.read_with(cx, |view, _| view.assistive);
        assert_eq!(assistive, runs);
    }
}
