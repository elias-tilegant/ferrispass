//! The window as somebody uses it: by keys and by the mouse, with vaults in a
//! folder of the test, a Microsoft that is not one, and no browser.

use std::fs;

use gpui::{
    AnyWindowHandle, ClipboardItem, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, TestAppContext,
    VisualTestContext,
};

mod any_order;
mod buttons;
mod gone;
mod room;
mod there;
mod turning;

use super::*;
use crate::app::actions;
use crate::app::connect::{copy, there as files};
use crate::app::services::first_copy::tests as copies;
use crate::app::services::join::Chosen;
use crate::app::services::lock::{LockReason, lock_all};
use crate::app::services::sign_in_again::tests as sign_ins;
use crate::app::start::join::tests as joins;
use crate::platform::secure_input::fake::{self as secure_input, FakeApi};
use crate::sync::auth::AccessToken;
use crate::sync::graph::DriveItemHit;
use crate::sync::icloud::fake_drive;
use crate::ui::windows::panel::tests::run_in_own_home;

const DEVICE_LOGIN: &str = "https://microsoft.com/devicelogin";

/// What is there once for the whole app.
fn prepare(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        actions::init(cx);
        secure_input::install(cx, FakeApi::new());
    });
}

/// "Haus" is open and syncs with nothing, and the window for it is there.
fn haus(test: &str, cx: &mut TestAppContext) -> copies::Bench {
    prepare(cx);
    let app = copies::without_a_window(&format!("window-{test}"), cx);
    ask_for(About::Copy, app.vault(), cx);
    app
}

/// Asks for the window and waits until somebody can have read what it says.
fn ask_for(about: About, vault: PathBuf, cx: &mut TestAppContext) {
    cx.update(|cx| open(about, vault, cx));
    cx.run_until_parked();
    read(cx);
}

fn handle(cx: &mut TestAppContext) -> Option<AnyWindowHandle> {
    cx.update(|cx| window::handle(cx))
}

fn see(cx: &mut TestAppContext) -> VisualTestContext {
    let handle = handle(cx).expect("the window");
    VisualTestContext::from_window(handle, cx)
}

/// Runs `f` in the view, as a handler of one of its elements does.
fn with<R>(
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut ConnectView, &mut Window, &mut Context<ConnectView>) -> R,
) -> R {
    let (handle, view) = cx.update(|cx| window::view(cx)).expect("the window");
    let result = handle.update(cx, |_, window, cx| {
        view.update(cx, |view, cx| f(view, window, cx))
    });
    cx.run_until_parked();
    result.expect("the window")
}

fn at(cx: &mut TestAppContext) -> At {
    with(cx, |view, _, _| view.at)
}

fn page(cx: &mut TestAppContext) -> Page {
    with(cx, |view, window, cx| {
        view.page(view.pointed_at(window), cx)
    })
}

fn press(cx: &mut TestAppContext, keys: &str) {
    see(cx).simulate_keystrokes(keys);
    cx.run_until_parked();
}

/// A key goes down, and comes up a moment later.
fn tap(cx: &mut TestAppContext, key: &str) {
    press(cx, key);
    if handle(cx).is_some() {
        let keystroke = Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac).unwrap();
        see(cx).simulate_event(KeyUpEvent { keystroke });
        cx.run_until_parked();
    }
}

/// Until a page that has just come takes a press.
fn read(cx: &mut TestAppContext) {
    cx.executor().advance_clock(QUESTION_RESTS);
    cx.run_until_parked();
}

fn click(cx: &mut TestAppContext, what: &'static str) {
    let mut cx = see(cx);
    let place = cx.debug_bounds(what).unwrap_or_else(|| panic!("{what}"));
    cx.simulate_click(place.center(), Modifiers::none());
    cx.run_until_parked();
}

/// Return begins to count on `page`, which has just come, when a click does.
fn returns_count_after_a_moment(page: CopyPage, cx: &mut TestAppContext) {
    let last = Duration::from_millis(10);
    cx.executor().advance_clock(QUESTION_RESTS - last);
    press(cx, "enter");
    assert_eq!(at(cx), At::Copy(page), "too soon");
    cx.executor().advance_clock(last);
    press(cx, "enter");
    assert_ne!(at(cx), At::Copy(page));
}

/// From the first page to the one that says what a sign-in means.
fn to_the_sign_in(cx: &mut TestAppContext) {
    press(cx, "2");
    assert_eq!(at(cx), At::Copy(CopyPage::SignIn));
}

fn to_the_browser(cx: &mut TestAppContext) {
    to_the_sign_in(cx);
    read(cx);
    press(cx, "enter");
    assert_eq!(at(cx), At::Copy(CopyPage::Browser));
}

/// Puts the window on `page` of a copy.
fn shows_a_copy(page: CopyPage, cx: &mut TestAppContext) {
    with(cx, |view, _, cx| {
        let mut copies = copy::tests::every_page_of(&view.vault, "Haus").into_iter();
        let copy = copies.find(|copy| copy.page() == page).expect("the page");
        let Steps::Copy(service) = &view.steps else {
            panic!("a copy");
        };
        service.update(cx, |service, cx| service.show_for_test(copy, cx));
    });
    assert_eq!(at(cx), At::Copy(page));
}

/// The plan for a copy in OneDrive, for somebody who has signed in.
fn shows_the_plan(name: &str, cx: &mut TestAppContext) {
    let is_it = |copy: &FirstCopy| {
        copy.page() == CopyPage::Plan && copy.cloud() == Cloud::OneDrive && copy.second().is_none()
    };
    let mut copies = copy::tests::every_page(name).into_iter();
    let copy = copies.find(is_it).expect("the plan");
    with(cx, |view, _, cx| {
        let Steps::Copy(service) = &view.steps else {
            panic!("a copy");
        };
        service.update(cx, |service, cx| service.show_for_test(copy, cx));
    });
}

/// Shows any page for choosing a file, whatever has led to it.
fn shows_a_choice(join: Join, name: &str, cx: &mut TestAppContext) {
    if !matches!(at(cx), At::Which(_)) {
        shows_the_plan(name, cx);
        with(cx, |view, window, cx| view.choose_a_file(window, cx));
    }
    with(cx, |view, _, cx| {
        let Steps::Which(service, _) = &view.steps else {
            panic!("a choice");
        };
        service.update(cx, |service, cx| service.show_for_test(join, cx));
    });
}

/// Shows any page about a file that is there. Somebody has pointed to it, or it has the
/// name of the copy.
fn shows_a_file(there: There, name: &str, cx: &mut TestAppContext) {
    let is_like_it = with(cx, |view, _, cx| match &view.steps {
        Steps::There { there: now, .. } => {
            let now = now.read(cx).there();
            (now.is_chosen(), now.cloud()) == (there.is_chosen(), there.cloud())
        }
        _ => false,
    });
    if !is_like_it {
        leads_to_a_file(&there, name, cx);
    }
    with(cx, |view, window, cx| {
        let steps = std::mem::replace(&mut view.steps, Steps::Elsewhere);
        let Steps::There { copy, pointed, .. } = steps else {
            panic!("a file");
        };
        let (state, vault) = (view.state.clone(), view.vault.clone());
        let there = cx.new(|cx| FileThereService::showing(there, state, vault, cx));
        view.is_there(there, pointed, copy, window, cx);
        view.follow(window, cx);
    });
}

fn leads_to_a_file(there: &There, name: &str, cx: &mut TestAppContext) {
    let vault = with(cx, |view, _, _| view.vault.clone());
    if !matches!(at(cx), At::Copy(_)) {
        with(cx, |view, window, cx| {
            view.begin(About::Copy, false, window, cx)
        });
    }
    if there.is_chosen() {
        shows_a_choice(joins::every_page_to_choose(name).remove(1), name, cx);
        with(cx, |view, window, cx| {
            let chosen = Chosen {
                file: DriveItemHit {
                    item_id: "file".into(),
                    site_id: String::new(),
                    drive_id: "drive".into(),
                    name: format!("{name}.kdbx"),
                    web_url: format!("https://nordhafen.sharepoint.com/sites/{name}/{name}.kdbx"),
                    path: String::new(),
                    last_modified: String::new(),
                },
                token: AccessToken::provider_placeholder(),
                tenant: None,
            };
            view.chosen(chosen, window, cx);
        });
    } else {
        let mut copies = copy::tests::every_page_of(&vault, name).into_iter();
        let is_it =
            |copy: &FirstCopy| copy.page() == CopyPage::Taken && copy.cloud() == there.cloud();
        let copy = copies.find(is_it).expect("the name is taken");
        with(cx, |view, _, cx| {
            let Steps::Copy(service) = &view.steps else {
                panic!("a copy");
            };
            service.update(cx, |service, cx| service.show_for_test(copy, cx));
        });
    }
    assert!(matches!(at(cx), At::There(_)));
}

/// Microsoft is asked every five seconds whether somebody was there.
fn wait(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
}

/// iCloud Drive of this test process. It has to have a home of its own.
fn icloud_drive() -> PathBuf {
    let drive = Folders::here().icloud_drive().to_path_buf();
    fs::create_dir_all(&drive).unwrap();
    fake_drive::add(&drive);
    assert!(Folders::here().icloud_is_on());
    drive
}

// The window.

#[gpui::test]
fn there_is_one_window(cx: &mut TestAppContext) {
    let app = haus("one", cx);
    let first = handle(cx);
    let title = |cx: &mut TestAppContext| see(cx).window_title();
    ask_for(About::Copy, app.vault(), cx);
    assert_eq!((handle(cx), cx.windows().len()), (first, 1));
    // Nothing on the first page would be lost.
    let other = PathBuf::from("/nonexistent/Büro.kdbx");
    ask_for(About::Elsewhere, other.clone(), cx);
    assert_eq!((handle(cx), at(cx)), (first, At::Elsewhere));
    assert!(title(cx).is_some_and(|title| title.contains("Büro")));
    ask_for(About::Copy, app.vault(), cx);
    assert!(title(cx).is_some_and(|title| title.contains("Haus")));
    // Somebody is about to sign in here.
    to_the_sign_in(cx);
    ask_for(About::Elsewhere, other, cx);
    assert_eq!(at(cx), At::Copy(CopyPage::SignIn));
    assert!(title(cx).is_some_and(|title| title.contains("Haus")));
    app.end();
}

/// Only this window, and nothing is locked.
#[gpui::test]
fn closing_it_locks_nothing(cx: &mut TestAppContext) {
    let app = haus("close", cx);
    let ways: [&dyn Fn(&mut TestAppContext); 3] =
        [&|cx| press(cx, "cmd-w"), &|cx| press(cx, "escape"), &|cx| {
            let own = handle(cx).expect("the window");
            assert!(see(cx).simulate_close(), "nothing holds it");
            // What macOS does then.
            let _ = own.update(cx, |_, window, _| window.remove_window());
        }];
    for close in ways {
        ask_for(About::Copy, app.vault(), cx);
        close(cx);
        assert_eq!((handle(cx), cx.windows().len()), (None, 0));
        let is_open = |state: &AppState| state.is_unlocked_path(&app.vault());
        assert!(app.state.read_with(cx, |state, _| is_open(state)));
    }
    app.end();
}

/// The pages of a copy are about a vault that is open.
#[gpui::test]
fn a_lock_closes_it(cx: &mut TestAppContext) {
    let app = haus("lock", cx);
    to_the_browser(cx);
    press(cx, "cmd-l");
    assert_eq!(handle(cx), None);
    // Nobody waits for that sign-in any more.
    app.microsoft.has_signed_in.set(true);
    let codes = app.microsoft.codes.get();
    wait(cx);
    assert_eq!(app.microsoft.codes.get(), codes);
    assert!(app.settings().is_none());
    // And one that was asked for before a lock does not come after it.
    cx.update(|cx| {
        open(About::Copy, app.vault(), cx);
        lock_all(LockReason::Session, cx);
    });
    cx.run_until_parked();
    assert_eq!(handle(cx), None);
    app.end();
}

// The keys.

#[gpui::test]
fn the_digits_and_the_arrows_choose(cx: &mut TestAppContext) {
    let app = haus("choose", cx);
    // Return is for nobody here: the choice is somebody's own.
    read(cx);
    press(cx, "enter");
    assert_eq!(at(cx), At::Copy(CopyPage::Where));
    let place = |cx: &mut TestAppContext| match page(cx).stage {
        vm::Stage::Route(route) => route.place.map(|place| place.to_string()),
        _ => panic!("the way"),
    };
    assert_eq!(place(cx), None);
    for (key, shows) in [
        ("down", vm::ICLOUD),
        ("down", vm::ONEDRIVE),
        ("down", vm::ONEDRIVE),
        ("up", vm::ICLOUD),
        ("up", vm::ICLOUD),
    ] {
        press(cx, key);
        assert_eq!(place(cx).as_deref(), Some(shows), "{key}");
    }
    press(cx, "down");
    press(cx, "enter");
    let keystroke = Keystroke::parse_with_os("enter", gpui::OperatingSystem::Mac).unwrap();
    see(cx).simulate_event(KeyUpEvent { keystroke });
    cx.run_until_parked();
    assert_eq!(at(cx), At::Copy(CopyPage::SignIn), "the one with the ring");
    read(cx);
    press(cx, "escape");
    assert_eq!(at(cx), At::Copy(CopyPage::Where));
    press(cx, "1");
    assert_eq!(at(cx), At::Copy(CopyPage::ICloudOff));
    app.end();
}

#[gpui::test]
fn the_pointer_shows_the_place(cx: &mut TestAppContext) {
    let app = haus("point", cx);
    let mut window = see(cx);
    let second = window.debug_bounds("fp-way-2").expect("the second way");
    let title = window.debug_bounds("fp-start-title").expect("the title");
    for (at, shows) in [(second, Some(Act::OneDrive)), (title, None)] {
        window.simulate_mouse_move(at.center(), None, Modifiers::none());
        window.run_until_parked();
        assert_eq!(with(cx, |view, _, _| view.points_at), shows);
    }
    click(cx, "fp-way-2");
    assert_eq!(at(cx), At::Copy(CopyPage::SignIn));
    app.end();
}

/// A Return that was meant for the page before starts nothing on this one.
#[gpui::test]
fn a_return_counts_a_moment_after_the_page_has_come(cx: &mut TestAppContext) {
    let app = haus("return", cx);
    to_the_sign_in(cx);
    press(cx, "enter");
    assert_eq!(at(cx), At::Copy(CopyPage::SignIn), "too soon");
    read(cx);
    let held = KeyDownEvent {
        keystroke: Keystroke::parse_with_os("enter", gpui::OperatingSystem::Mac).unwrap(),
        is_held: true,
        prefer_character_input: false,
    };
    see(cx).simulate_event(held);
    cx.run_until_parked();
    assert_eq!(at(cx), At::Copy(CopyPage::SignIn), "still down");
    press(cx, "enter");
    assert_ne!(at(cx), At::Copy(CopyPage::SignIn));
    app.end();
}

/// Whoever presses a button that is gone by then has not pressed another one.
#[gpui::test]
fn only_what_stands_on_the_page_can_be_done(cx: &mut TestAppContext) {
    let app = haus("only", cx);
    for act in [
        Act::Create,
        Act::SignIn,
        Act::NewCode,
        Act::TryAgain,
        Act::Done,
    ] {
        with(cx, |view, window, cx| view.run(act, window, cx));
        assert_eq!(at(cx), At::Copy(CopyPage::Where), "{act:?}");
    }
    app.end();
}

// The browser.

#[gpui::test]
fn the_browser_opens_once_for_each_press(cx: &mut TestAppContext) {
    let app = haus("browser", cx);
    to_the_sign_in(cx);
    assert_eq!(cx.opened_url(), None);
    read(cx);
    press(cx, "enter");
    assert_eq!(cx.opened_url().as_deref(), Some(DEVICE_LOGIN));
    // The code is copied by another press, and that opens nothing.
    cx.update(|cx| cx.open_url(""));
    for keys in ["enter", "cmd-c"] {
        cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
        read(cx);
        press(cx, keys);
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some("KTRW4HPQ"), "{keys}");
        assert_eq!(page(cx).main.and_then(|main| main.act), Some(Act::CopyCode));
        assert!(with(cx, |view, _, _| view.has_copied(Act::CopyCode)));
    }
    cx.executor().advance_clock(COPIED);
    cx.run_until_parked();
    assert!(!with(cx, |view, _, _| view.has_copied(Act::CopyCode)));
    assert_eq!(cx.opened_url().as_deref(), Some(""));
    // Then it goes on by itself.
    app.microsoft.has_signed_in.set(true);
    wait(cx);
    assert_eq!(at(cx), At::Copy(CopyPage::Plan));
    app.end();
}

/// Somebody who goes back while the code is on its way does not get a browser.
#[gpui::test]
fn no_browser_opens_for_a_page_that_is_left(cx: &mut TestAppContext) {
    let app = haus("left", cx);
    to_the_sign_in(cx);
    with(cx, |view, window, cx| {
        view.run(Act::SignIn, window, cx);
        view.goes_out(WayOut::Back, window, cx);
    });
    wait(cx);
    assert_eq!(at(cx), At::Copy(CopyPage::SignIn));
    assert_eq!(cx.opened_url(), None);
    app.end();
}

/// "Try again" gets a new code and says nothing of a browser.
#[gpui::test]
fn no_browser_opens_after_a_failure(cx: &mut TestAppContext) {
    let app = haus("failure", cx);
    to_the_sign_in(cx);
    with(cx, |view, _, _| view.opens_browser = true);
    shows_a_copy(CopyPage::Offline, cx);
    shows_a_copy(CopyPage::Code, cx);
    assert_eq!(cx.opened_url(), None);
    app.end();
}

/// The address comes from an answer of a server.
#[gpui::test]
fn only_a_safe_address_opens(cx: &mut TestAppContext) {
    let app = haus("address", cx);
    let addresses = [
        (DEVICE_LOGIN, true),
        ("http://microsoft.com/devicelogin", false),
        ("file:///etc/hosts", false),
        ("x-apple.systempreferences:", false),
    ];
    for (number, (address, opens)) in addresses.into_iter().enumerate() {
        cx.update(|cx| cx.open_url(""));
        with(cx, |view, _, cx| {
            let mut copy = FirstCopy::new(app.vault());
            copy.one_drive();
            copy.nobody_is_known();
            copy.sign_in();
            copy.code_came(Code {
                code: "KTRW4HPQ".into(),
                address: address.into(),
                valid_until: SystemTime::now() + Duration::from_secs(900),
            });
            let Steps::Copy(service) = &view.steps else {
                panic!("a copy");
            };
            service.update(cx, |service, cx| service.show_for_test(copy, cx));
        });
        assert_eq!(at(cx), At::Copy(CopyPage::Code));
        read(cx);
        with(cx, |view, window, cx| {
            view.run(Act::ToTheBrowser, window, cx);
        });
        let opened = cx.opened_url().filter(|address| !address.is_empty());
        assert_eq!(opened.is_some(), opens, "{number}");
    }
    app.end();
}

// iCloud Drive.

#[gpui::test]
fn it_notices_that_icloud_drive_was_switched_on(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "it_notices_that_icloud_drive_was_switched_on",
    ) {
        return;
    }
    let app = haus("off", cx);
    press(cx, "1");
    assert_eq!(at(cx), At::Copy(CopyPage::ICloudOff));
    // This button leads out of FerrisPass, so Return does not press it.
    read(cx);
    press(cx, "enter");
    assert_eq!(cx.opened_url(), None);
    click(cx, "fp-main-action");
    let settings = cx.opened_url().expect("the System Settings");
    assert!(settings.starts_with("x-apple.systempreferences:"));
    see(cx).deactivate_window();
    icloud_drive();
    assert_eq!(at(cx), At::Copy(CopyPage::ICloudOff));
    see(cx).update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert_eq!(at(cx), At::Copy(CopyPage::Plan));
    app.end();
}

/// From the first press to "Done", and what the copy leaves behind.
#[gpui::test]
fn a_copy_in_icloud_drive(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_copy_in_icloud_drive") {
        return;
    }
    let there = icloud_drive().join("FerrisPass/Haus.kdbx");
    let app = haus("icloud", cx);
    press(cx, "1");
    assert_eq!(at(cx), At::Copy(CopyPage::Plan));
    assert!(!there.exists(), "nothing is made by looking");
    read(cx);
    press(cx, "enter");
    assert_eq!(at(cx), At::Copy(CopyPage::Done));
    assert_eq!(fs::read(&there).unwrap(), fs::read(app.vault()).unwrap());
    read(cx);
    finder::shown::take();
    with(cx, |view, window, cx| {
        view.run(Act::ShowTheCopy, window, cx)
    });
    assert_eq!(finder::shown::take(), [there]);
    // Nothing goes back from here.
    press(cx, "escape");
    assert_eq!(at(cx), At::Copy(CopyPage::Done));
    read(cx);
    press(cx, "enter");
    assert_eq!(handle(cx), None);
    assert!(app.settings().is_some());
    app.end();
}

/// Closing the window while the copy is on its way is "Cancel".
#[gpui::test]
fn closing_it_takes_a_copy_back(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "closing_it_takes_a_copy_back") {
        return;
    }
    let there = icloud_drive().join("FerrisPass/Haus.kdbx");
    let app = haus("back", cx);
    press(cx, "1");
    with(cx, |view, window, cx| {
        view.run(Act::Create, window, cx);
        view.close(window, cx);
    });
    assert_eq!(handle(cx), None);
    assert!(!there.exists() && app.settings().is_none());
    app.end();
}

// Signing in again.

fn again(test: &str, cx: &mut TestAppContext) -> sign_ins::Bench {
    prepare(cx);
    let app = sign_ins::bench(&format!("window-{test}"), cx);
    let mine = app.vault("mine");
    // As with every vault that somebody has opened.
    (app.state).update(cx, |state, _| state.remember_for_test(mine.clone()));
    ask_for(About::SignInAgain, mine, cx);
    assert_eq!(at(cx), At::Again(AgainPage::Code));
    app
}

#[gpui::test]
fn one_press_copies_the_code_and_opens_the_browser(cx: &mut TestAppContext) {
    let app = again("press", cx);
    assert_eq!(cx.opened_url(), None, "nobody has pressed anything");
    read(cx);
    press(cx, "enter");
    assert!(cx.opened_url().is_some());
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert!(copied.is_some_and(|code| with(cx, |view, _, cx| {
        view.code(cx).is_some_and(|now| now.code == code)
    })));
    app.signs_in(&app.me);
    wait(cx);
    assert_eq!(at(cx), At::Again(AgainPage::Done));
}

/// Whoever is in the browser while the Mac locks does not begin again.
#[gpui::test]
fn signing_in_again_goes_on_behind_a_lock(cx: &mut TestAppContext) {
    let app = again("lock", cx);
    read(cx);
    press(cx, "enter");
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    assert_eq!(at(cx), At::Again(AgainPage::Browser));
    app.signs_in(&app.me);
    wait(cx);
    assert_eq!(at(cx), At::Again(AgainPage::Done));
    let page = page(cx);
    assert!(matches!(page.stage, vm::Stage::Asleep));
    assert_eq!(page.acts(), [Act::Unlock, Act::Done]);
}

/// Without the window nobody asks Microsoft any more.
#[gpui::test]
fn closing_it_ends_the_sign_in(cx: &mut TestAppContext) {
    let app = again("end", cx);
    press(cx, "escape");
    assert_eq!(handle(cx), None);
    let asked = app.asked();
    wait(cx);
    wait(cx);
    assert!(app.asked() <= asked + 1, "one answer can be on its way");
}
