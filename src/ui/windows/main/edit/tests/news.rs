//! The page about a version in the place of the form. It is a way out like
//! every other, and the two are never there together.

use super::*;
use crate::app::actions::{GeneratePassword, NewEntry, OpenWhatsNew, RestartToUpdate};
use crate::news::{About, Act, RUNS};
use crate::ui::windows::news::{self, Does, NewsPane};
use crate::update::{Trouble, UpdateStatus, fake};

const NEWER: &str = "1.0.1";

fn offer() -> About {
    About::Update(Box::new(fake::info(NEWER)))
}

impl App {
    /// The page, if it is there.
    fn about_a_version(&self, cx: &mut TestAppContext) -> Option<Entity<NewsPane>> {
        let page = self.news_pane(cx);
        assert!(!(page.is_some() && self.is_editing(cx)), "one of the two");
        assert_eq!(self.at(cx, "fp-news").is_some(), page.is_some());
        page
    }
}

/// 1.0 runs, and there is a newer one.
fn offered(cx: &mut TestAppContext, app: &App) {
    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    app.update_is(cx, UpdateStatus::Available(fake::info(NEWER)));
}

/// The menu, "About FerrisPass" and the settings lead to the page, and so does
/// the line in the sidebar about an update that was not installed.
#[gpui::test]
fn the_page_about_a_version_asks_first(cx: &mut TestAppContext) {
    let app = open(cx, family());
    offered(cx, &app);
    let failed = UpdateStatus::InstallFailed {
        info: fake::info(NEWER),
        trouble: Trouble::NotReached,
        reason: String::new(),
        release_changed: false,
    };
    let key = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    type Way<'a> = &'a dyn Fn(&mut TestAppContext);
    let ways: [Way<'_>; 4] = [
        &|cx| app.dispatch(cx, &OpenWhatsNew),
        // What a press in "About FerrisPass" does, and one in the settings.
        &|cx| cx.update(|cx| news::show(About::Running, cx)),
        &|cx| cx.update(|cx| news::show(offer(), cx)),
        &|cx| {
            app.update_is(cx, failed.clone());
            app.with(cx, |view, window, cx| view.open_what_failed(window, cx));
        },
    ];
    for (number, way) in ways.iter().enumerate() {
        way(cx);
        cx.run_until_parked();
        assert!(app.asks_to_save(cx), "way {number}");
        assert_eq!(app.about_a_version(cx), None, "way {number}");
        app.answers(cx, "escape");
        assert!(app.is_editing(cx) && !app.asks_to_save(cx));
        assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
    }

    ways[0](cx);
    app.answers(cx, "cmd-backspace");
    assert!(app.about_a_version(cx).is_some());
    assert!(app.keyboard_is_on_something(cx));
    assert_eq!(app.titles(cx), ["Alarm", "Mailbox", "Savings"]);
    app.keys(cx, "escape");
    assert_eq!(app.about_a_version(cx), None);
    assert_eq!(app.shown(cx), Some(key), "the entry is there again");
    assert!(app.list_has_focus(cx));
}

/// Without anything to lose nobody is asked. After "Save" the page is there
/// once the file has the change.
#[gpui::test]
fn the_page_about_a_version_comes_after_the_form(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.dispatch(cx, &OpenWhatsNew);
    assert!(app.about_a_version(cx).is_some());
    app.keys(cx, "escape");

    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.dispatch(cx, &OpenWhatsNew);
    app.answers(cx, "cmd-s");
    assert!(app.about_a_version(cx).is_some());
    assert_eq!(saved.titles(), ["Alarm", "MailboxX", "Savings"]);
}

/// An update that is withdrawn has no page, so nobody has to leave the form for
/// it. If that happens while somebody reads the question, they get back to
/// the entry.
#[gpui::test]
fn nobody_leaves_the_form_for_a_page_that_is_gone(cx: &mut TestAppContext) {
    let app = open(cx, family());
    offered(cx, &app);
    app.update_is(cx, UpdateStatus::Idle);
    let key = app.edit_entry(cx, "Mailbox");
    let opens = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| view.open_news(offer(), window, cx));
    };
    opens(cx);
    assert!(app.is_editing(cx));

    app.update_is(cx, UpdateStatus::Available(fake::info(NEWER)));
    app.typed(cx, "X");
    opens(cx);
    assert!(app.asks_to_save(cx));
    app.update_is(cx, UpdateStatus::Idle);
    app.answers(cx, "cmd-backspace");
    assert!(!app.is_editing(cx));
    assert_eq!(app.about_a_version(cx), None);
    assert_eq!(app.shown(cx), Some(key));
    assert!(app.list_has_focus(cx));
}

/// Return installs an update on its page. In the question on leaving it is for
/// that question, and one that comes twice there is not for the page.
#[gpui::test]
fn return_in_the_question_installs_nothing(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    offered(cx, app);
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let asks = |cx: &mut TestAppContext| {
        cx.update(|cx| news::show(offer(), cx));
        cx.run_until_parked();
        assert!(app.asks_to_save(cx));
    };
    asks(cx);
    app.tap(cx, "enter");
    app.wait(cx, QUESTION_RESTS);
    app.tap(cx, "enter");
    assert!(!app.asks_to_save(cx), "it was \"Keep editing\"");
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");

    asks(cx);
    app.answers(cx, "cmd-s");
    assert!(app.about_a_version(cx).is_some());
    app.tap(cx, "enter");
    assert_eq!(fake::installed().len(), 0);
    app.wait(cx, QUESTION_RESTS);
    app.tap(cx, "enter");
    assert_eq!(fake::installed().len(), 1);
}

/// The restart for an update ends the app, so its button on the page asks as
/// the line in the sidebar does. The form can have come up just before the
/// press.
#[gpui::test]
fn the_restart_on_the_page_asks_too(cx: &mut TestAppContext) {
    let app = open(cx, family());
    offered(cx, &app);
    app.update_is(cx, UpdateStatus::ReadyToRestart(fake::info(NEWER)));
    cx.update(|cx| news::show(offer(), cx));
    cx.run_until_parked();
    let page = app.about_a_version(cx).expect("the page");

    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let on_the_page = |cx: &mut TestAppContext| {
        app.with(cx, |_, window, cx| {
            page.update(cx, |page, cx| {
                page.press(Does::Act(Act::Restart), Some(NEWER), window, cx);
            });
        });
        cx.run_until_parked();
    };
    let in_the_sidebar = |cx: &mut TestAppContext| app.click_on(cx, "fp-hint-line");
    let by_command = |cx: &mut TestAppContext| app.dispatch(cx, &RestartToUpdate);
    let ways: [&dyn Fn(&mut TestAppContext); 3] = [&on_the_page, &in_the_sidebar, &by_command];
    for (number, way) in ways.into_iter().enumerate() {
        way(cx);
        assert!(app.is_open(cx) && app.asks_to_save(cx), "way {number}");
        app.answers(cx, "escape");
        assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
    }
}

/// A new entry has its form where the page was. The entry behind the page is
/// not edited: nobody sees which one it is.
#[gpui::test]
fn a_form_takes_the_page_away(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let key = app.pick(cx, "Mailbox");
    let ways: [&dyn gpui::Action; 2] = [&NewEntry, &GeneratePassword];
    for way in ways {
        app.dispatch(cx, &OpenWhatsNew);
        assert!(app.about_a_version(cx).is_some());
        app.with(cx, |view, window, cx| {
            view.edit_shown(Begin::Name, window, cx);
        });
        assert!(app.about_a_version(cx).is_some());
        app.dispatch(cx, way);
        assert!(app.is_editing(cx), "{}", way.name());
        assert_eq!(app.about_a_version(cx), None, "{}", way.name());
        assert!(app.at(cx, "fp-edit-bar").is_some());
        app.leave_the_editor(cx);
        assert_eq!(app.shown(cx).as_ref(), Some(&key));
    }
}
