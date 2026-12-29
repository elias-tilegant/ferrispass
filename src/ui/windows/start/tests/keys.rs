//! Keys that are held, and where the keyboard is when what it was on goes
//! away.

use super::*;
use crate::platform::key_repeat;
use crate::ui::ds::components::main_window::heard;

impl Start {
    /// The key is down for a while.
    fn hold(&self, cx: &mut TestAppContext, key: &str) {
        self.keys(cx, key);
        self.goes_on(cx, key);
    }

    /// The key that led here is still down.
    fn goes_on(&self, cx: &mut TestAppContext, key: &str) {
        key_repeat::fake::set_held(true);
        for _ in 0..3 {
            let keystroke = Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac)
                .unwrap()
                .with_simulated_ime();
            let text = keystroke.key_char.clone();
            let event = KeyDownEvent {
                keystroke,
                is_held: true,
                prefer_character_input: false,
            };
            let taken = self
                .window
                .update(cx, |_, window, cx| {
                    use gpui::InputEvent as _;
                    let result = window.dispatch_event(event.to_platform_input(), cx);
                    !result.propagate || result.default_prevented
                })
                .expect("the window");
            // What macOS does with a key that nobody took.
            if let Some(text) = text.filter(|_| !taken) {
                self.type_text(cx, &text);
            }
            cx.run_until_parked();
        }
        key_repeat::fake::set_held(false);
    }
}

/// The main window answers these, and here is no place for an answer. So nobody
/// listens for them, and the menu bar has them gray.
#[gpui::test]
fn no_command_of_the_main_window_is_on_offer(cx: &mut TestAppContext) {
    let app = start(cx);
    let commands: [&dyn gpui::Action; 5] = [
        &actions::NewEntry,
        &actions::GeneratePassword,
        &actions::ToggleTheme,
        &actions::CopyCode,
        &actions::CopyPassword,
    ];
    for command in commands {
        let is_offered = app.with(cx, |_, window, cx| window.is_action_available(command, cx));
        assert!(!is_offered, "{}", command.name());
    }
}

/// One press goes one page on, also out of a field.
#[gpui::test]
fn a_held_return_is_one_return(cx: &mut TestAppContext) {
    let app = start(cx);
    app.keys(cx, "1");
    app.with(cx, |view, window, cx| {
        view.focus_field(&view.name.clone(), window, cx);
    });
    app.type_text(cx, "Gedrückt");
    app.hold(cx, "enter");
    app.on(cx, Step::Words);
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::make_up_own));
    app.type_text(cx, "regen tuba blechdach sieben");
    app.hold(cx, "enter");
    app.on(cx, Step::Confirm);
    // Also out of the field on that page.
    app.type_text(cx, "regen");
    app.goes_on(cx, "enter");
    let was_wrong = |cx: &mut TestAppContext| app.flow(cx, |flow| flow.recall().own_was_wrong());
    assert!(!was_wrong(cx), "nobody pressed it");
    app.keys(cx, "enter");
    assert!(was_wrong(cx));
}

/// The page stays while the dialog for a file is open. One press opens one.
#[gpui::test]
fn a_held_return_asks_for_one_file(cx: &mut TestAppContext) {
    let app = start(cx);
    app.keys(cx, "2");
    app.on(cx, Step::Open);
    app.hold(cx, "enter");
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_paths(), "one was asked for already");
}

/// The key that chose the way does not type into the page behind it.
#[gpui::test]
fn a_held_number_types_nothing(cx: &mut TestAppContext) {
    let app = start(cx);
    app.hold(cx, "3");
    assert_eq!(app.page(cx), Page::Join(JoinPage::Link));
    let typed = |cx: &mut TestAppContext| {
        app.view
            .read_with(cx, |view, cx| view.link.read(cx).value().to_string())
    };
    assert_eq!(typed(cx), "");
    // Whoever lets go and holds it again means it.
    app.type_text(cx, "3");
    assert_eq!(typed(cx), "3");
}

/// The caret goes to what was wrong, wherever the button was pressed from.
#[gpui::test]
fn the_caret_goes_to_what_was_wrong(cx: &mut TestAppContext) {
    let app = start(cx);
    let words = app.up_to_the_words(cx, "Mit der Maus");
    let mut typed: Vec<&str> = words.split(' ').collect();
    typed[3] = "quatsch";
    app.type_text(cx, &typed.join(" "));
    app.with(cx, |view, window, cx| {
        window.focus(&view.focus, cx);
        view.go_on(window, cx);
    });
    let at = app.with(cx, |view, window, _| view.slots.focused(window));
    assert_eq!(at, Some(3));

    app.keys(cx, "escape");
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::make_up_own));
    app.type_text(cx, "regen tuba blechdach sieben");
    app.keys(cx, "enter");
    app.type_text(cx, "regen");
    app.with(cx, |view, window, cx| {
        window.focus(&view.focus, cx);
        view.go_on(window, cx);
    });
    let has_caret = app.with(cx, |view, window, cx| {
        StartView::is_focused(&view.again, window, cx)
    });
    assert!(has_caret);
}

/// The password is hidden by a lock, and with it the button that hides it.
#[gpui::test]
fn the_focus_does_not_stay_on_what_is_gone(cx: &mut TestAppContext) {
    let app = start(cx);
    app.with_a_vault(cx, "Fokus");
    let has_row = |cx: &mut TestAppContext| app.see(cx).debug_bounds("fp-start-row").is_some();
    assert!(has_row(cx));
    // The first thing on the page that Tab reaches.
    app.keys(cx, "tab");
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    assert!(!has_row(cx));
    assert!(app.focus_is_seen(cx));
    let on_the_page =
        |cx: &mut TestAppContext| app.with(cx, |view, window, _| view.focus.is_focused(window));
    assert!(on_the_page(cx), "so that Return is the button again");
}

/// Nobody has to say that they know five new words by heart. The page says what
/// cannot be undone and that it may be written down, and so does the one for a
/// password of their own.
#[gpui::test]
fn a_new_password_may_be_written_down(cx: &mut TestAppContext) {
    let app = start(cx);
    app.up_to_the_words(cx, "Aufgeschrieben");
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::look_again));
    for step in [Step::Words, Step::Own] {
        app.on(cx, step);
        let said = heard::again(&mut app.see(cx));
        let warns = "Nobody can reset it. Feel free to write it down. \
                     In a moment you can print an emergency sheet for it.";
        assert!(said.iter().any(|it| it.value == warns), "{step:?}");
        assert!(heard::names(&said).contains(&"Continue"), "{step:?}");
        app.with(cx, |view, _, cx| view.act(cx, FirstStart::make_up_own));
    }
}

/// The page that asks for the new password comes after one that says it may be
/// written down. So it asks nobody to know it, neither the words nor a password
/// of their own.
#[gpui::test]
fn nobody_has_to_know_the_password_by_heart(cx: &mut TestAppContext) {
    for (language, title) in [
        (Language::English, "Give it a try"),
        (Language::German, "Einmal zur Probe"),
    ] {
        shown_in::with(language, || {
            let app = start(cx);
            app.up_to_the_words(cx, "Vom Zettel");
            app.with(cx, |view, _, cx| view.act(cx, FirstStart::words_done));
            for own in [false, true] {
                app.on(cx, Step::Confirm);
                assert_eq!(app.flow(cx, FirstStart::takes_own), own);
                let said = heard::again(&mut app.see(cx));
                assert!(heard::names(&said).contains(&title), "{title}, {own}");
                for text in said.iter().flat_map(heard::Heard::texts) {
                    let asks = ["memory", "by heart", "Kopf", "auswendig"];
                    assert!(!asks.iter().any(|it| text.contains(it)), "{text}");
                }
                if own {
                    break;
                }
                app.with(cx, |view, _, cx| {
                    view.act(cx, FirstStart::look_again);
                    view.act(cx, FirstStart::make_up_own);
                    view.act(cx, |flow| flow.type_own("Regen tuba blechdach sieben"));
                    view.act(cx, FirstStart::own_done);
                });
            }
            app.close(cx);
        });
    }
}

/// The page shows the password for the last time, so the way on says that it is
/// one without the sheet, and nothing on the page is for later.
#[gpui::test]
fn nobody_leaves_the_sheet_for_later(cx: &mut TestAppContext) {
    let app = start(cx);
    app.with_a_vault(cx, "Kein Später");
    app.on(cx, Step::Sheet);
    let said = heard::again(&mut app.see(cx));
    let buttons: Vec<&str> = (said.iter().filter(|it| it.pressable))
        .map(|it| it.name.as_str())
        .collect();
    let without = tr!("start.sheet.go_without");
    assert!(buttons.contains(&&*without), "{buttons:?}");
    let later = |it: &&str| it.to_lowercase().contains("later");
    assert!(!buttons.iter().any(later), "{buttons:?}");
}

/// While the words are open for everybody to see, Escape covers them. It is no
/// way back from here, with the words or without.
#[gpui::test]
fn escape_covers_the_words(cx: &mut TestAppContext) {
    let app = start(cx);
    app.with_a_vault(cx, "Schnell weg");
    let are_open = |cx: &mut TestAppContext| app.flow(cx, |flow| flow.secret_to_copy().is_some());
    app.with(cx, |view, _, cx| {
        view.act(cx, |flow| flow.show_secret(true));
    });
    assert!(are_open(cx));
    for _ in 0..2 {
        app.keys(cx, "escape");
        assert!(!are_open(cx));
        app.on(cx, Step::Sheet);
    }
}

/// There is one more page after "All done", and the button says what is on it.
#[gpui::test]
fn the_last_button_says_where_it_leads(cx: &mut TestAppContext) {
    let app = start(cx);
    app.with_a_vault(cx, "Fast fertig");
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::sheet_done));
    app.on(cx, Step::Ready);
    let said = heard::again(&mut app.see(cx));
    let names = heard::names(&said);
    for name in ["Get to know Quick Access", "Go to the vault"] {
        assert!(names.contains(&name), "{names:?}");
    }
    app.keys(cx, "enter");
    app.on(cx, Step::Reach);
}

/// "Go on without the sheet" goes once there is one, and it may be what Tab
/// came to.
#[gpui::test]
fn a_button_that_goes_hands_the_focus_to_the_page(cx: &mut TestAppContext) {
    for tabs in 1..=4 {
        let app = start(cx);
        app.with_a_vault(cx, &format!("Später {tabs}"));
        for _ in 0..tabs {
            app.keys(cx, "tab");
        }
        app.with(cx, |view, _, cx| {
            view.act(cx, |flow| flow.pdf_saved(true));
        });
        assert!(app.focus_is_seen(cx), "after {tabs}");
        app.close(cx);
    }
}

/// The clock of the page with the code stops with the page, whatever took its
/// place.
#[gpui::test]
fn the_clock_stops_with_the_page(cx: &mut TestAppContext) {
    let _microsoft = microsoft("Uhr", 200);
    let app = start(cx);
    app.keys(cx, "3");
    app.type_text(cx, LINK);
    app.keys(cx, "enter enter");
    assert_eq!(app.page(cx), Page::Join(JoinPage::Code));
    let runs = |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.clock.is_some());
    assert!(runs(cx));
    let vault = home().join("Statt des Codes.kdbx");
    fs::write(&vault, b"some vault").unwrap();
    cx.update(|cx| incoming::open(vault, cx));
    cx.run_until_parked();
    app.on(cx, Step::Unlock);
    assert!(!runs(cx));
}
