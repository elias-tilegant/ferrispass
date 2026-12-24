//! The page of an entry says many things at once: a date that has passed, a
//! save that failed, what to do about the password. Whatever it asks is on
//! the screen all the same, with both answers.

use chrono::{TimeDelta, Utc};

use super::folders::folders_without_a_trash;
use super::menu::MenuKind;
use super::security::click;
use super::*;
use crate::app::OpenVaultId;
use crate::app::registry::CommandId;
use crate::ui::ds::components::main_window::heard;
use crate::ui::vm::main::{Apart, EndDoes, SidebarItem};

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
    fn hears(&self, cx: &mut TestAppContext, text: &str) -> (usize, usize) {
        let heard = heard::again(&mut self.see(cx));
        let has = |node: &&heard::Heard| node.name.contains(text) || node.value.contains(text);
        let said = heard.iter().filter(has).count();
        let pressable = heard
            .iter()
            .filter(|node| node.pressable && node.name == text);
        (said, pressable.count())
    }

    fn go_to_someone_leaves(&self, cx: &mut TestAppContext) {
        self.with(cx, |view, window, cx| {
            let vault = view.session.expect("an open vault").session();
            let vault = OpenVaultId::of(vault).expect("an open vault");
            view.state.update(cx, |state, cx| {
                let today = chrono::Local::now().date_naive();
                state.set_last_day(vault, Some(today), cx).expect("kept");
            });
            view.press_end(EndDoes::SomeoneLeaves, &click(), window, cx);
        });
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
                    app.click_on(cx, "fp-main-action");
                    match asks {
                        Asks::ToDelete => assert_eq!(app.in_trash(cx, &key), None, "{says}"),
                        Asks::ToSignIn => {
                            assert_eq!(launches().len(), signed_in + 1, "{says}");
                            let told = app.view.read_with(cx, |view, _| match &view.told {
                                Some((_, Told::HandedOver(words))) => words.clone(),
                                _ => panic!("nothing was said: {says}"),
                            });
                            assert_eq!(app.hears(cx, &told).0, 1, "{told}: {says}");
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
