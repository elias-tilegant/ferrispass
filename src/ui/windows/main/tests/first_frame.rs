//! The first frame of a window over a vault that is open already: the first
//! start has made it, or quick access has unlocked it while there was no
//! window. The view asks the last frame where the keyboard is, and here there
//! is none yet.

use gpui::{AppContext as _, WindowOptions};
use gpui_component::Root;

use super::folders::with_folders;
use super::menu_bar::{ALL, offered_in};
use super::*;
use crate::app::differences::made_up::MadeUp;
use crate::ui::AppShell;
use crate::ui::vm::main::tests::differences as asked;
use crate::ui::vm::main::{Apart, Place};

/// Opens a new window over `document`, for somebody who `wants` to see
/// something in it. Also what the first frame offers in the menu bar.
fn opens_over(
    cx: &mut TestAppContext,
    document: VaultDocument,
    wants: impl FnOnce(&mut AppState, &mut Context<AppState>),
) -> (App, Vec<&'static str>) {
    let App {
        state,
        view,
        window,
        pasteboard,
    } = open_locked(cx);
    drop(view);
    window
        .update(cx, |_, window, _| window.remove_window())
        .expect("the window");
    cx.run_until_parked();
    state.update(cx, |state, cx| {
        state.open_for_test(path("Work"), document);
        wants(state, cx);
    });

    let made_view = std::rc::Rc::new(std::cell::RefCell::new(None));
    let (put, of_the_shell) = (made_view.clone(), state.clone());
    let made = cx.update(|cx| {
        cx.open_window(WindowOptions::default(), move |window, cx| {
            cx.set_global(actions::MainWindow(window.window_handle()));
            let shell = cx.new(|cx| AppShell::new(of_the_shell, window, cx));
            *put.borrow_mut() = Some(shell.read(cx).main_view_for_test());
            cx.new(|cx| Root::new(shell, window, cx))
        })
    });
    let made = cx.foreground_executor().block_test(made);
    let window = AnyWindowHandle::from(made.expect("a window"));
    let offers = window.update(cx, |_, window, cx| offered_in(window, cx));
    let offers = offers.expect("the window");
    let view = made_view.take();
    let app = App {
        state,
        view: view.expect("its view"),
        window,
        pasteboard,
    };
    (app, offers)
}

impl App {
    /// What the menu bar offers by now is what another frame would offer.
    #[track_caller]
    fn needs_no_other_frame(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        let offers = self.offered(cx);
        self.with(cx, |_, window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(self.offered(cx), offers);
    }
}

/// "Show in FerrisPass" asks for the entry first and opens the window then.
#[gpui::test]
fn an_entry_can_be_used_from_the_first_frame_on(cx: &mut TestAppContext) {
    let mut wanted = None;
    let (app, offers) = opens_over(cx, consultant(), |state, cx| {
        let vault = state.open_vault().expect("the vault");
        let entry = vault.entries_in(&Place::AllItems, "")[0].id.clone();
        wanted = Some(entry.clone());
        assert!(state.show_entry(&entry, cx));
    });
    let shown = app.shown(cx).map(|entry| entry.as_str().to_owned());
    assert_eq!(shown, wanted);
    assert_eq!(offers, ALL.concat());
    app.needs_no_other_frame(cx);
    assert_eq!(app.offered(cx), ALL.concat());
}

/// As after the first start, when the new vault has nothing in it yet.
#[gpui::test]
fn nothing_is_offered_where_nothing_is(cx: &mut TestAppContext) {
    let (app, offers) = opens_over(cx, vault(|_| {}), |_, _| {});
    assert_eq!(app.shown(cx), None);
    assert!(offers.is_empty(), "{offers:?}");
    app.needs_no_other_frame(cx);
}

#[gpui::test]
fn nothing_is_offered_before_an_entry_is_picked(cx: &mut TestAppContext) {
    let (app, offers) = opens_over(cx, with_folders(), |_, _| {});
    assert!(offers.is_empty(), "{offers:?}");
    app.needs_no_other_frame(cx);
}

/// The view is on its way to a question while the window is still being made.
#[gpui::test]
fn the_window_can_open_with_a_question(cx: &mut TestAppContext) {
    let (document, _) = asked::one_of_each();
    let (app, _) = opens_over(cx, document, |state, cx| {
        let vault = state.open_vault().expect("the vault").id();
        let vault = OpenVaultId::of(vault.session()).expect("an open vault");
        state.make_up(vault, MadeUp::new(vec![asked::settings(false)]));
        assert!(state.show_differences(&path("Work"), cx));
    });
    assert!(matches!(app.apart(cx), Some(Apart::Differences(_))));
    app.needs_no_other_frame(cx);
}

/// Command-W hides the window with its last frame, and a lock and quick access
/// can come before the next one. The keyboard was on a button in the sidebar,
/// which only that frame knows.
#[gpui::test]
fn a_window_that_comes_back_has_a_frame_to_ask(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.knows_another_vault(cx);
    app.lock_screen_is_gone(cx);
    app.pick(cx, "Mailbox");
    app.keys(cx, "tab");
    app.with(cx, |view, window, cx| {
        let plus = view.sidebar_pane.read(cx).new_vault.clone();
        window.focus(&plus, cx);
    });
    cx.run_until_parked();
    assert!(app.keys_are_in_the_sidebar(cx));

    cx.update(|cx| {
        // What the key does, without hiding the app, which a test cannot.
        lock_all(LockReason::WindowClosed, cx);
        assert!(app.state.read(cx).open_vault().is_none());
        app.state.update(cx, |state, cx| {
            state.open_for_test(path("Work"), with_folders());
            cx.notify();
        });
        crate::app::show_main_window(cx);
    });
    cx.run_until_parked();
    let main = cx.update(|cx| actions::main_window(cx));
    assert_eq!(main, Some(app.window), "it is the same one");
    app.needs_no_other_frame(cx);
    app.lock_screen_is_gone(cx);
    app.pick(cx, "Mailbox");
    app.keys(cx, "cmd-f");
    assert_eq!(app.offered(cx), ALL.concat());
}
