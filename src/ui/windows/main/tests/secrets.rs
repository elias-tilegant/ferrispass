//! What is secret shows for a moment, on the entry it belongs to, and is
//! copied through the one service that clears it again.

use super::*;
use crate::app::services::{one_time_code, settings::change_in_memory};
use crate::platform::{dock_picture, minimized};

impl App {
    fn password_on_screen(&self, cx: &mut TestAppContext, key: &EntryKey) -> bool {
        self.view.read_with(cx, |view, cx| {
            view.revealed_value(key, &FieldId::Password, cx).is_some()
        })
    }

    fn show_password(&self, cx: &mut TestAppContext, key: &EntryKey) {
        self.with(cx, |view, window, cx| {
            view.toggle_secret(key, FieldId::Password, window, cx);
        });
        assert!(self.password_on_screen(cx, key), "the eye shows it");
    }
}

#[gpui::test]
fn a_shown_password_hides_by_itself(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    // Its password is the one secret of this entry.
    let key = app.pick(cx, "NHD 200");
    let frame = |cx: &mut TestAppContext| {
        let secret = app.at(cx, "fp-field-secret").is_some();
        let dots = app.at(cx, "fp-field-dots").is_some();
        (secret, dots)
    };
    assert_eq!(frame(cx), (false, true), "dots at first");
    app.keys(cx, "cmd-y");
    assert_eq!(frame(cx), (true, false), "a look at it");
    app.wait(cx, Duration::from_secs(7));
    assert!(!app.password_on_screen(cx, &key));
    assert_eq!(frame(cx), (false, true), "and the frame has dots again");
    app.show_password(cx, &key);
    app.wait(cx, Duration::from_secs(61));
    assert!(!app.password_on_screen(cx, &key), "the eye has its end too");
}

/// The Dock keeps the last picture of the window.
#[gpui::test]
fn a_shown_password_does_not_go_to_the_dock(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    app.show_password(cx, &key);
    minimized::fake::take();
    app.keys(cx, "cmd-m");
    assert!(!app.password_on_screen(cx, &key));
    assert_eq!(minimized::fake::take(), (1, 0), "with a new picture");
}

/// macOS keeps the last picture of a window that nobody can see, and GPUI draws
/// no other one by itself.
#[gpui::test]
fn a_window_out_of_sight_keeps_no_picture_of_what_went(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    app.show_password(cx, &key);
    app.wait(cx, Duration::from_secs(60));
    app.lock(cx);
    assert!(
        !app.has_a_new_picture(cx),
        "it can be seen and draws itself"
    );

    app.unlock(cx, "Work", consultant());
    let key = app.pick(cx, "NHQ 100");
    app.show_password(cx, &key);
    app.goes_out_of_sight(cx);
    assert!(!app.has_a_new_picture(cx), "nothing went");
    app.wait(cx, Duration::from_secs(60));
    assert!(!app.password_on_screen(cx, &key));
    assert!(app.has_a_new_picture(cx), "the password had its time");
    app.lock(cx);
    assert!(app.has_a_new_picture(cx), "the vault is locked");
}

/// A shown password goes as another app comes to the front. The window can be
/// covered by then or a moment later, and either way nothing draws it any more.
#[gpui::test]
fn a_password_that_went_with_another_app_leaves_no_picture(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    app.show_password(cx, &key);
    app.goes_out_of_sight(cx);
    app.see(cx).deactivate_window();
    cx.run_until_parked();
    assert!(!app.password_on_screen(cx, &key));
    assert!(app.has_a_new_picture(cx), "covered before");

    app.see(cx)
        .simulate_visibility_change(WindowVisibility::Visible);
    assert!(!app.has_a_new_picture(cx));
    app.see(cx)
        .simulate_visibility_change(WindowVisibility::Hidden);
    assert!(app.has_a_new_picture(cx), "covered a moment later");
}

/// After a lock the window has another picture in the Dock, and its own again as
/// soon as it is back: it can come back to its Space and be the active one
/// already, or show and become that later.
#[gpui::test]
fn a_window_that_comes_out_of_the_dock_shows_itself(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let ways: [fn(&App, &mut TestAppContext); 2] = [
        |app, cx| {
            app.see(cx)
                .simulate_visibility_change(WindowVisibility::Visible);
        },
        |app, cx| app.with(cx, |_, window, _| window.activate_window()),
    ];
    for comes_back in ways {
        dock_picture::fake::clear();
        dock_picture::fake::put("main", true);
        app.see(cx).deactivate_window();
        app.goes_out_of_sight(cx);
        app.lock(cx);
        app.wait(cx, Duration::from_secs(60));
        assert_eq!(dock_picture::fake::covered(), ["main"]);
        dock_picture::fake::put("main", false);
        comes_back(&app, cx);
        app.wait(cx, Duration::ZERO);
        assert!(dock_picture::fake::covered().is_empty());
        app.unlock(cx, "Work", consultant());
    }

    // Long after a lock it goes there, and gets the chest as well.
    app.lock(cx);
    app.wait(cx, Duration::from_secs(60));
    app.see(cx)
        .simulate_visibility_change(WindowVisibility::Visible);
    app.wait(cx, Duration::from_secs(60));
    app.goes_out_of_sight(cx);
    dock_picture::fake::put("main", true);
    app.wait(cx, Duration::from_secs(60));
    assert_eq!(dock_picture::fake::covered(), ["main"]);
}

#[gpui::test]
fn a_shown_password_goes_with_its_entry_the_window_and_the_vault(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");

    app.show_password(cx, &key);
    let other = app.pick(cx, "NHD 200");
    assert!(!app.password_on_screen(cx, &other) && !app.password_on_screen(cx, &key));
    app.pick(cx, "NHQ 100");
    assert!(!app.password_on_screen(cx, &key), "it does not come back");

    app.show_password(cx, &key);
    app.see(cx).deactivate_window();
    cx.run_until_parked();
    assert!(!app.password_on_screen(cx, &key), "another app is in front");
    app.window
        .update(cx, |_, window, _| window.activate_window())
        .expect("the window");
    cx.run_until_parked();
    assert!(!app.password_on_screen(cx, &key));

    app.show_password(cx, &key);
    app.lock(cx);
    assert!(!app.password_on_screen(cx, &key));
    app.unlock(cx, "Work", consultant());
    assert!(!app.password_on_screen(cx, &key), "nor after a lock");
}

/// A route to a system can have a password in it. Its line looks like the
/// one of a password, and the eye and the copy work.
#[gpui::test]
fn a_covered_line_of_a_system_can_be_shown_and_copied(cx: &mut TestAppContext) {
    const ROUTE: &str = "/H/router.example/W/route-secret/H/nhp.example";
    let app = open(
        cx,
        vault(|root| {
            new("NHQ 100")
                .login("nora", "pw")
                .system(ROUTE, "100")
                .add(root);
        }),
    );
    let key = app.pick(cx, "NHQ 100");
    let covered: Vec<FieldId> = app.view.read_with(cx, |view, _| {
        let page = view.vm.page().and_then(Page::entry).expect("the page");
        let secrets = page.fields.iter().filter(|field| field.is_secret());
        secrets.map(|field| field.id.clone()).collect()
    });
    let route = covered.last().expect("a covered line").clone();
    assert_ne!(route, FieldId::Password);
    let shown = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, cx| {
            let value = view.revealed_value(&key, &route, cx);
            value.map(|value| value.to_string())
        })
    };
    assert_eq!(shown(cx), None, "covered at first");
    app.with(cx, |view, window, cx| {
        view.toggle_secret(&key, route.clone(), window, cx)
    });
    assert_eq!(shown(cx).as_deref(), Some(ROUTE));
    app.with(cx, |view, window, cx| {
        view.copy(&key, route.clone(), window, cx)
    });
    assert_eq!(app.copied().as_deref(), Some(ROUTE));
}

/// The eye of a page that is gone by now shows nothing of the next one.
#[gpui::test]
fn a_late_click_on_the_eye_shows_nothing(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let first = app.pick(cx, "NHQ 100");
    let second = app.pick(cx, "NHD 200");
    app.with(cx, |view, window, cx| {
        view.toggle_secret(&first, FieldId::Password, window, cx);
    });
    assert!(!app.password_on_screen(cx, &first) && !app.password_on_screen(cx, &second));
}

/// A copy is cleared after the time the settings give, and the window says
/// how long it has left in one place.
#[gpui::test]
fn a_copy_is_cleared_and_said_in_one_place(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    cx.update(|cx| {
        change_in_memory(cx, |settings| settings.clipboard_clear_secs = Some(12));
    });
    let key = app.pick(cx, "NHQ 100");
    app.keys(cx, "cmd-shift-c");
    assert_eq!(app.copied().as_deref(), Some("pw-nhq"));
    let places = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, cx| {
            let field = view.copy_at(&key, &FieldId::Password, None).0 != Face::Nothing;
            let head = matches!(view.says(cx), Some(list::Says::Copied(..)));
            (field, head)
        })
    };
    assert_eq!(places(cx), (true, false), "at the field");
    app.pick(cx, "NHD 200");
    let said = app.view.read_with(cx, |view, cx| {
        matches!(view.says(cx), Some(list::Says::Copied(..)))
    });
    assert!(said, "in the head of the list, once another entry shows");
    app.wait(cx, Duration::from_secs(6));
    assert_eq!(
        app.copied().as_deref(),
        Some("pw-nhq"),
        "not before its time"
    );
    app.wait(cx, Duration::from_secs(7));
    assert_eq!(app.copied(), None, "after the time of the settings");
}

/// "Clear now" clears the copy, and somebody who came with the keyboard goes
/// on at the line it was made from.
#[gpui::test]
fn clearing_a_copy_gives_the_line_the_keyboard(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    app.keys(cx, "cmd-shift-c");
    app.with(cx, |view, window, cx| view.clear_copy(window, cx));
    assert_eq!(app.copied(), None);
    let at_the_line = app.with(cx, |view, window, cx| {
        let pane = view.page_pane.read(cx);
        pane.line_focus(&FieldId::Password)
            .is_some_and(|line| line.is_focused(window))
    });
    assert!(at_the_line);
}

/// No sentence of the window has a value in it, also when something fails.
#[gpui::test]
fn no_sentence_names_a_secret(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Portal")
                .login("the-user", "the-password")
                .url("ftp://the-address.example")
                .secret("PIN", "the-pin")
                .add(root);
        }),
    );
    let key = app.pick(cx, "Portal");
    let secrets = ["the-password", "the-pin"];
    let mut said = Vec::new();
    app.pasteboard.fail_writes(true);
    for field in [
        FieldId::Password,
        FieldId::User,
        FieldId::Code,
        FieldId::Custom("PIN".into()),
    ] {
        app.with(cx, |view, window, cx| {
            view.copy(&key, field, window, cx);
            said.extend(view.news.clone());
            view.open_website(&key, cx);
            said.push(format!("{:?}", view.told).into());
            said.push(format!("{:?}", view.vm.page()).into());
            said.push(view.search_name(cx));
            view.focus_list(window, cx);
        });
    }
    assert!(said.len() > 8, "something was said");
    for (at, words) in said.iter().enumerate() {
        let is_in = secrets.iter().position(|secret| words.contains(secret));
        assert_eq!(is_in, None, "text {at} has the secret of this number");
    }
}

/// The code is about to end, so its copy waits for the next one. The password
/// that was copied before is still on the clipboard, and its countdown on the
/// screen.
#[gpui::test]
fn a_wait_for_the_code_keeps_the_countdown_of_the_copy(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    cx.update(|cx| one_time_code::test_clock::start_with(Duration::from_secs(4), cx));
    app.keys(cx, "cmd-shift-c");
    app.keys(cx, "alt-cmd-c");
    assert_eq!(app.copied().as_deref(), Some("pw-nhq"));
    let (waits, face) = app.view.read_with(cx, |view, _| {
        (
            view.waits_for_code(),
            view.copy_at(&key, &FieldId::Password, None).0,
        )
    });
    assert!(waits);
    assert!(matches!(face, copy::Face::Running(_)), "{face:?}");
    app.wait(cx, Duration::from_secs(5));
    assert_ne!(app.copied().as_deref(), Some("pw-nhq"), "then the code");
}

/// A copy that does not work names the field it was asked for.
#[gpui::test]
fn an_error_names_the_field(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("NHQ 100")
                .login("NWEISS", "pw")
                .system("nhq.example", "100")
                .field("SAP_USER", "OTHER")
                .field("Contract", "4711")
                .field("\u{200b}", "4712")
                .add(root);
        }),
    );
    let key = app.pick(cx, "NHQ 100");
    // The page is drawn, and a sync has emptied the fields meanwhile.
    app.edit(cx, &key, |draft| {
        *draft = crate::keepass::EntryDraft {
            title: "NHQ 100".into(),
            ..Default::default()
        };
    });
    for (field, says) in [
        (
            FieldId::Custom("SAP_USER".into()),
            tr!("quick.error.nothing_to_copy.user"),
        ),
        (
            FieldId::Custom("Contract".into()),
            tr!("main.field.nothing_to_copy", field = "Contract"),
        ),
        (
            FieldId::Custom("\u{200b}".into()),
            tr!("main.field.nothing_to_copy", field = "Untitled field"),
        ),
        (FieldId::Address, tr!("quick.error.nothing_to_copy.address")),
        (
            FieldId::Password,
            tr!("quick.error.nothing_to_copy.password"),
        ),
    ] {
        app.with(cx, |view, window, cx| view.copy(&key, field, window, cx));
        let news = app.view.read_with(cx, |view, _| view.news.clone());
        assert_eq!(news, Some(says));
    }
    assert_eq!(app.copied(), None);
}
