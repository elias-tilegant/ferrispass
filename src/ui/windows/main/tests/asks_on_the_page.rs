//! The page of an entry says many things at once: a date that has passed, a
//! save that failed, what to do about the password. Whatever it asks is on
//! the screen all the same, with both answers.

use chrono::{TimeDelta, Utc};
use gpui::size;

use super::folders::folders_without_a_trash;
use super::menu::MenuKind;
use super::security::click;
use super::*;
use crate::app::registry::CommandId;
use crate::app::settings::{TextSize, ThemeChoice};
use crate::i18n::{Language, shown_in};
use crate::keepass::SaveTrouble;
use crate::ui::ds::components::main_window::{FOLD, heard};
use crate::ui::ds::typography::u;
use crate::ui::ds::{self, A11yPrefs, Appearance};
use crate::ui::vm::main::{Apart, PressedBy, SidebarItem};

/// Where the entry is looked at.
#[derive(Clone, Copy, Debug, PartialEq)]
enum From {
    AllItems,
    Security,
    SomeoneLeaves,
}

/// What of the entry is in the file.
#[derive(Clone, Copy, Debug, PartialEq)]
enum File {
    HasIt,
    /// Another field was changed, and the save failed.
    LacksAField,
    /// It got a new password, and the save failed.
    LacksThePassword,
    /// It got a new password on this visit.
    HasANewPassword,
    /// The same, and no other entry needs one.
    HasTheLastNewPassword,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Asks {
    ToDelete,
    ToSignIn,
}

/// A production system with a bad password, in a vault without a trash.
fn a_vault(expired: bool, file: File) -> VaultDocument {
    let document = if file == File::HasTheLastNewPassword {
        vault(|root| {
            new("NHP 100")
                .login("N.WEISS", "pw-nhp")
                .system("nhp.nordhafen.example", "100")
                .add(root);
        })
    } else {
        consultant()
    };
    let mut database = document.database().clone();
    database.meta.recyclebin_enabled = Some(false);
    if expired {
        change_entry(&mut database, "NHP 100", |mut entry| {
            entry.times.expires = Some(true);
            entry.times.expiry = Some((Utc::now() - TimeDelta::days(3)).naive_utc());
        });
    }
    let snapshot = snapshot_from_database(&database);
    VaultDocument::new(database, snapshot, "pw".to_string(), None)
}

impl App {
    /// How often a text reaches VoiceOver, and in how many controls that can
    /// be pressed.
    pub(super) fn hears(&self, cx: &mut TestAppContext, text: &str) -> (usize, usize) {
        let heard = heard::again(&mut self.see(cx));
        let has = |node: &&heard::Heard| node.name.contains(text) || node.value.contains(text);
        let said = heard.iter().filter(has).count();
        let pressable = heard
            .iter()
            .filter(|node| node.pressable && node.name == text);
        (said, pressable.count())
    }

    fn go_to_someone_leaves(&self, cx: &mut TestAppContext) {
        let vault = self.vault_id(cx);
        self.state.update(cx, |state, cx| {
            let today = chrono::Local::now().date_naive();
            state.set_last_day(vault, Some(today), cx).expect("kept");
        });
        self.open_leaving(cx);
        assert!(matches!(self.apart(cx), Some(Apart::Leaving(_))));
    }

    /// Shows the entry with everything the page is to say about it.
    fn look_at_it(&self, cx: &mut TestAppContext, from: From, file: File) -> EntryKey {
        match from {
            From::AllItems => {}
            From::Security => self.go_to_security(cx),
            From::SomeoneLeaves => self.go_to_someone_leaves(cx),
        }
        let key = self.pick(cx, "NHP 100");
        match file {
            File::HasIt => {}
            File::LacksAField => self.edit(cx, &key, |draft| draft.notes = "changed".into()),
            File::LacksThePassword | File::HasANewPassword | File::HasTheLastNewPassword => {
                self.view
                    .update(cx, |view, cx| view.password_saved(key.as_str(), cx));
                self.edit(cx, &key, |draft| {
                    draft.password = zeroize::Zeroizing::new("kGx7pQv2Lm9RtWz4tB8n".into());
                });
            }
        }
        if matches!(file, File::HasANewPassword | File::HasTheLastNewPassword) {
            self.it_is_saved(cx, &key);
        }
        assert_eq!(self.shown(cx).as_ref(), Some(&key));
        self.wait(cx, Duration::from_secs(2));
        key
    }

    /// Whether yes and no are on the page, over the fade at its lower edge.
    fn has_both_answers_in_view(&self, cx: &mut TestAppContext) -> bool {
        let page = self.at(cx, "fp-entry-column").expect("the page");
        let fade = self.with(cx, |_, window, _| u(FOLD).to_pixels(window.rem_size()));
        // The second answer is beside the first or in the room under it. The
        // page has other quiet verbs further down.
        ["fp-main-action", "fp-action-room"].iter().all(|answer| {
            let answer = self.at(cx, answer).expect("an answer");
            answer.top() >= page.top() && answer.bottom() <= page.bottom() - fade
        })
    }

    fn it_is_saved(&self, cx: &mut TestAppContext, key: &EntryKey) {
        let vault = key.in_vault().expect("a vault").vault;
        self.state.update(cx, |state, cx| {
            state.save_for_test(vault);
            cx.notify();
        });
        cx.run_until_parked();
    }
}

/// Every place an entry is looked at from, with everything that can be wrong
/// with its file, a date and no date, and both questions: when the view waits
/// for an answer, the question and both answers are on the page, once. The
/// answer is taken there, and what became of it is said there as well.
#[gpui::test]
fn whatever_is_asked_is_on_the_page(cx: &mut TestAppContext) {
    AppState::share_for_test(&path("Asked"));
    let app = open_locked(cx);
    for from in [From::AllItems, From::Security, From::SomeoneLeaves] {
        for file in [
            File::HasIt,
            File::LacksAField,
            File::LacksThePassword,
            File::HasANewPassword,
            File::HasTheLastNewPassword,
        ] {
            for expired in [false, true] {
                app.unlock(cx, "Asked", a_vault(expired, file));
                app.lock_screen_is_gone(cx);
                let key = app.look_at_it(cx, from, file);
                for asks in [Asks::ToSignIn, Asks::ToDelete] {
                    let says = format!("{from:?} {file:?} {expired} {asks:?}");
                    let signed_in = launches().len();

                    match asks {
                        Asks::ToDelete => app.keys(cx, "cmd-backspace"),
                        Asks::ToSignIn => {
                            app.open_menu(cx, MenuKind::Row);
                            app.choose(cx, CommandId::ENTRY_PRIMARY);
                        }
                    }
                    let (question, yes, no) = app.view.read_with(cx, |view, _| {
                        let page = view.vm.page().and_then(Page::entry).expect("the entry");
                        match asks {
                            Asks::ToDelete => {
                                assert!(view.asks_to_delete(&key), "{says}");
                                (
                                    tr!("msg.delete_permanently", entry = page.title),
                                    tr!("main.action.delete_forever_confirmed"),
                                    tr!("common.cancel"),
                                )
                            }
                            Asks::ToSignIn => {
                                assert!(view.vm.asks(), "{says}");
                                (
                                    page.question.as_ref().expect("a question").says.clone(),
                                    page.action.as_ref().expect("a yes").label.clone(),
                                    page.second.as_ref().expect("a no").label.clone(),
                                )
                            }
                        }
                    });
                    assert_eq!(app.hears(cx, &question).0, 1, "the question: {says}");
                    assert_eq!(app.hears(cx, &yes).1, 1, "yes: {says}");
                    assert_eq!(app.hears(cx, &no).1, 1, "no: {says}");

                    app.wait(cx, Duration::from_secs(2));
                    app.click_on(
                        cx,
                        match asks {
                            Asks::ToDelete => "fp-for-good",
                            Asks::ToSignIn => "fp-main-action",
                        },
                    );
                    match asks {
                        Asks::ToDelete => assert_eq!(app.in_trash(cx, &key), None, "{says}"),
                        Asks::ToSignIn => {
                            assert_eq!(launches().len(), signed_in + 1, "{says}");
                            let told = app.view.read_with(cx, |view, _| match &view.told {
                                Some((_, Told::HandedOver(words))) => words.clone(),
                                _ => panic!("nothing was said: {says}"),
                            });
                            assert_eq!(app.hears(cx, &told).0, 1, "handed over: {says}");
                        }
                    }
                }
                app.it_is_saved(cx, &key);
                app.lock(cx);
                assert!(!app.is_open(cx));
            }
        }
    }
}

/// The question whether to delete an entry for good comes first. The button of
/// a step stands over it, and signs in nowhere until it is answered.
#[gpui::test]
fn nothing_signs_in_while_an_entry_may_be_deleted(cx: &mut TestAppContext) {
    let app = open(cx, a_vault(false, File::HasIt));
    app.go_to_security(cx);
    for title in ["NHQ 100", "NHP 100"] {
        let key = app.pick(cx, title);
        app.wait(cx, Duration::from_secs(2));
        // The last quiet verb of the page is that of the step.
        let step = app.at(cx, "fp-quiet-verb").expect("the button").center();
        app.keys(cx, "cmd-backspace");
        app.wait(cx, Duration::from_secs(2));
        app.click(cx, step);
        assert!(launches().is_empty(), "{title}");
        app.view.read_with(cx, |view, _| {
            assert!(!view.vm.asks(), "one question at a time: {title}");
            assert!(view.asks_to_delete(&key), "{title}");
        });
        app.open_menu(cx, MenuKind::Row);
        app.choose(cx, CommandId::ENTRY_PRIMARY);
        assert!(launches().is_empty(), "{title}");
        assert!(!app.asks(cx), "{title}");
        app.keys(cx, "escape");
        assert!(!app.view.read_with(cx, |view, _| view.asks_to_delete(&key)));
        assert_eq!(app.shown(cx).as_ref(), Some(&key), "{title}");
    }
}

/// A folder that is to go for good is asked about on a page of its own, also
/// when "Security" is there.
#[gpui::test]
fn a_folder_is_asked_about_from_security_too(cx: &mut TestAppContext) {
    let app = open(cx, folders_without_a_trash());
    let work = app.folder_id(cx, "Work");
    for by_key in [true, false] {
        app.with(cx, |view, window, cx| {
            view.open_row(&SidebarItem::Security, &click(), window, cx);
        });
        assert_eq!(app.apart(cx), Some(Apart::Security));
        if by_key {
            app.keys_to_folder(cx, "Work");
            app.keys(cx, "cmd-backspace");
        } else {
            app.with(cx, |view, window, cx| {
                let about = Subject::Folder(work.clone());
                view.open_row_menu(about, point(px(20.), px(20.)), None, window, cx);
            });
            app.choose(cx, CommandId::FOLDER_TO_TRASH);
        }
        let question = app.view.read_with(cx, |view, _| {
            assert!(view.deleting.is_some());
            let page = view.vm.page().and_then(Page::folder);
            page.expect("the page of the folder").question()
        });
        assert_eq!(app.hears(cx, &question).0, 1);
        let yes = tr!("main.action.delete_forever_confirmed");
        assert_eq!(app.hears(cx, &yes).1, 1);
        assert_eq!(app.hears(cx, &tr!("common.cancel")).1, 1);
        app.keys(cx, "escape");
        assert!(app.view.read_with(cx, |view, _| view.deleting.is_none()));
        assert!(app.folder(cx, "Work").is_some());
    }
}

/// The reason of a failed save stands over the question, and it can be long.
/// In the smallest window the page goes down to the question then, with both
/// answers.
#[gpui::test]
fn a_question_under_a_long_reason_comes_into_view(cx: &mut TestAppContext) {
    let app = open_locked(cx);
    let window = size(px(LEAST_SIZE.0), px(LEAST_SIZE.1));
    app.see(cx).simulate_resize(window);
    for (text, language) in [
        (TextSize::Large, Language::German),
        (TextSize::Large, Language::English),
        (TextSize::Standard, Language::German),
    ] {
        let look = Appearance {
            choice: ThemeChoice::Light,
            prefs: A11yPrefs::default(),
            text_size: ds::text_size_points(text),
        };
        cx.update(|cx| ds::apply(cx, look));
        shown_in::with(language, || {
            for (from, asks) in [
                (From::AllItems, Asks::ToSignIn),
                (From::AllItems, Asks::ToDelete),
                (From::Security, Asks::ToSignIn),
                (From::Security, Asks::ToDelete),
            ] {
                let says = format!("{from:?}, {asks:?}, {text:?}, {language:?}");
                app.unlock(cx, "Work", a_vault(true, File::HasIt));
                app.lock_screen_is_gone(cx);
                let key = app.look_at_it(cx, from, File::LacksAField);
                app.state.update(cx, |state, cx| {
                    state.pretend_the_reason_is(SaveTrouble::OtherKey, cx);
                    cx.notify();
                });
                // It has moved the buttons.
                app.wait(cx, QUESTION_RESTS);
                let signed_in = launches().len();
                match asks {
                    Asks::ToDelete => app.keys(cx, "cmd-backspace"),
                    // As the menu of the entry does.
                    Asks::ToSignIn => app.with(cx, |view, window, cx| {
                        let now = cx.background_executor().now();
                        view.press(PressedBy::Click, now, window, cx);
                    }),
                }
                assert_eq!(app.asks(cx), asks == Asks::ToSignIn, "{says}");
                assert!(app.has_both_answers_in_view(cx), "{says}");
                app.wait(cx, Duration::from_secs(2));
                match asks {
                    Asks::ToSignIn => {
                        app.click_on(cx, "fp-main-action");
                        assert_eq!(launches().len(), signed_in + 1, "{says}");
                    }
                    Asks::ToDelete => {
                        // Whoever scrolls back up stays there, until it is
                        // asked again.
                        app.scroll_page(cx, -2000.);
                        if text == TextSize::Large {
                            assert!(!app.has_both_answers_in_view(cx), "{says}");
                        }
                        app.keys(cx, "cmd-backspace");
                        assert!(app.has_both_answers_in_view(cx), "again: {says}");
                        app.wait(cx, Duration::from_secs(2));
                        app.click_on(cx, "fp-for-good");
                        assert_eq!(app.in_trash(cx, &key), None, "{says}");
                    }
                }
                app.it_is_saved(cx, &key);
                app.lock(cx);
            }
        });
    }
}

/// The question before a production system is a sentence, and all of it
/// stands in the column of the page: in the smallest window it goes on in a
/// second line where it has to, over the system and the way out.
#[gpui::test]
fn the_question_about_production_ends_where_the_page_does(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let window = size(px(LEAST_SIZE.0), px(LEAST_SIZE.1));
    app.see(cx).simulate_resize(window);
    let mut lines = Vec::new();
    for text in [TextSize::Large, TextSize::Standard] {
        let look = Appearance {
            choice: ThemeChoice::Light,
            prefs: A11yPrefs::default(),
            text_size: ds::text_size_points(text),
        };
        cx.update(|cx| ds::apply(cx, look));
        for language in [Language::German, Language::English] {
            for by in [PressedBy::Click, PressedBy::Return] {
                shown_in::with(language, || {
                    let says = format!("{text:?}, {language:?}, {by:?}");
                    app.pick(cx, "Ticket portal");
                    app.pick(cx, "NHP 100");
                    app.with(cx, |view, window, cx| {
                        let now = cx.background_executor().now();
                        view.press(by, now, window, cx);
                        view.draw_all(cx);
                    });
                    assert!(app.asks(cx), "{says}");
                    let mut at = |part| app.at(cx, part).unwrap_or_else(|| panic!("{part}"));
                    // The button goes to the end of the column in this window.
                    let page = at("fp-entry-column");
                    let end = at("fp-main-action").right();
                    let (word, asks) = (at("fp-question-word"), at("fp-state-line"));
                    let (about, no) = (at("fp-question-about"), at("fp-quiet-verb"));
                    assert!(word.left() >= page.left(), "{says}: {word:?}");
                    assert!(asks.left() > word.right(), "{says}: {asks:?}");
                    assert!(asks.right() <= end, "{says}: {asks:?}");
                    assert!((asks.top() - word.top()).abs() < px(0.5), "{says}");
                    assert!(about.top() >= asks.bottom(), "{says}: {about:?}");
                    assert!(about.right() <= no.left(), "{says}: {about:?} {no:?}");
                    assert!(no.bottom() > asks.bottom(), "{says}: {no:?}");
                    assert!(app.has_both_answers_in_view(cx), "{says}");
                    lines.push((asks.size.height / word.size.height).round());
                });
            }
        }
    }
    // The letters of a test are wider than those of a window.
    assert_eq!(lines[0], 2., "the long one with large text: {lines:?}");
    assert!(lines.contains(&1.), "{lines:?}");
}
