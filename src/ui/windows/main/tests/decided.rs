//! After the last answer: the page while the file does not have it yet, what
//! it says once it does, and what somebody wanted to do before that.

use super::asked::both_changed;
use super::decide::{A_MOMENT, asks};
use super::list::Says;
use super::*;
use crate::app::actions::{MainNewFolder, MoveEntryToGroup, OpenWhatsNew};
use crate::app::differences::made_up::MadeUp;
use crate::app::differences::{Phase, Then};
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Question, Thing, What};
use crate::keepass::{EntryField, KeePassRepository, SaveTrouble};
use crate::ui::ds::components::main_window::heard;
use crate::ui::vm::main::Apart;
use crate::ui::vm::main::differences::Behind;
use crate::ui::vm::main::tests::differences as asked_about;
use crate::ui::vm::question::QUESTION_RESTS;
use crate::ui::windows::main::differences::Press;

impl App {
    /// How many buttons have this name.
    fn buttons(&self, cx: &mut TestAppContext, name: &str) -> usize {
        let heard = heard::again(&mut self.see(cx)).into_iter();
        heard
            .filter(|node| node.pressable && node.name == name)
            .count()
    }

    /// The title of the page that says that all is decided, and what leads on.
    fn is_all_decided(&self, cx: &mut TestAppContext) -> Option<[String; 2]> {
        self.view.read_with(cx, |view, _| {
            let page = view.vm.all_decided()?;
            Some([page.says.to_string(), page.goes_on.to_string()])
        })
    }

    /// The answers get into the file.
    fn made_up_is_saved(&self, cx: &mut TestAppContext) {
        let vault = self.vault_id(cx);
        self.state.update(cx, |state, cx| {
            state.made_up_is_saved(vault);
            cx.notify();
        });
        cx.run_until_parked();
    }

    fn save_fails(&self, cx: &mut TestAppContext, trouble: SaveTrouble) {
        self.state.update(cx, |state, cx| {
            state.fail_save_for_test(trouble);
            cx.notify();
        });
        cx.run_until_parked();
    }

    /// The save meets the other change.
    #[track_caller]
    pub(super) fn meets_the_other_change(&self, cx: &mut TestAppContext) {
        let vault = self.vault_id(cx);
        self.state.update(cx, |state, cx| state.save_on_request(cx));
        cx.run_until_parked();
        let asks = |state: &AppState, _: &gpui::App| state.differences(vault).is_some();
        assert!(self.state.read_with(cx, asks));
    }

    /// Puts the keyboard on the first answer, as Tab does.
    pub(super) fn focus_the_answers(&self, cx: &mut TestAppContext) {
        self.keys(cx, "tab");
        self.with(cx, |view, window, cx| {
            let first = view.page_pane.read(cx).decides.stops().first_answer.clone();
            window.focus(&first, cx);
        });
    }

    fn goes_to_the_differences(&self, cx: &mut TestAppContext) {
        self.with(cx, |view, window, cx| {
            view.open_differences(None, window, cx)
        });
        self.wait(cx, A_MOMENT);
    }

    /// Why the page asks, in all its sentences.
    fn why_it_asks(&self, cx: &mut TestAppContext) -> String {
        self.view.read_with(cx, |view, _| {
            let page = view.vm.difference().expect("a question");
            page.why.join(" ")
        })
    }
}

/// These questions with their answers, on their way to the file.
fn answered(questions: Vec<Question>) -> MadeUp {
    let things = questions.iter().map(|one| one.thing.clone());
    MadeUp {
        answers: things.map(|thing| (thing, Side::Local)).collect(),
        phase: Phase::Saving,
        ..MadeUp::new(questions)
    }
}

/// `question` about this entry of the vault.
fn about(mut question: Question, entry: &EntryKey) -> Question {
    question.thing = Thing::Entry(uuid::Uuid::parse_str(entry.as_str()).expect("an id"));
    question
}

/// All is answered and the file has none of it. Until it does there is no
/// "Later" and nothing to press. Once that has failed, Return and the button
/// try again, and no answer can be changed.
#[gpui::test]
fn what_is_not_saved_can_be_tried_again(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked_about::two_passwords()]);
    let first = app.page_says(cx);
    app.has_to_decide(cx, answered(vec![asked_about::two_passwords()]));
    app.wait(cx, A_MOMENT);
    assert_eq!(app.buttons(cx, "Later"), 0);
    assert!(app.at(cx, "fp-main-action").is_none() && app.at(cx, "fp-notice").is_none());
    let trouble =
        |cx: &mut TestAppContext| app.state.read_with(cx, |state, _| state.save_trouble());

    let presses: [fn(&App, &mut TestAppContext); 2] = [
        |app, cx| app.keys(cx, "enter"),
        |app, cx| app.click_on(cx, "fp-main-action"),
    ];
    for tries_again in presses {
        app.save_fails(cx, SaveTrouble::NoRoom);
        assert!(app.at(cx, "fp-notice").is_some());
        let says_it_too = app.view.read_with(cx, |view, cx| {
            matches!(view.says(cx), Some(Says::NotSaved(_)))
        });
        assert!(!says_it_too, "the line above the list");
        assert_eq!(app.buttons(cx, "Later"), 1);
        assert_eq!(app.buttons(cx, "Save again"), 1);
        tries_again(&app, cx);
        assert_eq!(trouble(cx), Some(SaveTrouble::NoRoom), "too soon");
        app.wait(cx, QUESTION_RESTS);
        app.presses(cx, Press::Answer(Side::Remote));
        assert_eq!(app.answer_on_the_page(cx), Some(Side::Local));
        assert_eq!(app.page_says(cx), first);
        tries_again(&app, cx);
        assert_ne!(trouble(cx), Some(SaveTrouble::NoRoom), "it was tried");
    }

    // The same save can never work, so nothing offers it.
    app.save_fails(cx, SaveTrouble::ChangedElsewhere);
    assert!(app.at(cx, "fp-notice").is_some() && app.at(cx, "fp-main-action").is_none());
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "enter");
    assert_eq!(app.page_says(cx), first);
    assert_eq!(trouble(cx), Some(SaveTrouble::ChangedElsewhere));
}

/// With a real file: the page says that it is saved once the file has the
/// answer, and Return goes on with the entry. It does so only after a moment,
/// because the page came up by itself.
#[gpui::test]
fn the_page_says_that_the_file_has_it(cx: &mut TestAppContext) {
    let (app, folder) = both_changed(cx);
    app.lock_screen_is_gone(cx);
    app.meets_the_other_change(cx);
    let entry = app.id(cx, "Mailbox");
    app.goes_to_the_differences(cx);
    app.focus_the_answers(cx);
    app.presses(cx, Press::Answer(Side::Remote));
    let saved = || {
        let path = folder.path().join("Work.kdbx");
        let document = KeePassRepository::open_with_password(&path, "pw").expect("it opens");
        let entries = document.snapshot().live_entries();
        entries.first().expect("the entry").username.clone()
    };
    assert_eq!(saved(), "theirs");
    let says = ["Your answer is saved.", "Go to the entry"].map(str::to_string);
    assert_eq!(app.is_all_decided(cx), Some(says));
    assert!(app.is_on_the_list(cx), "the answers are gone");
    assert_eq!(
        app.state.read_with(cx, |state, _| state.save_trouble()),
        None
    );
    app.keys(cx, "enter");
    assert!(app.is_all_decided(cx).is_some(), "too soon");
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "enter");
    assert_eq!(app.shown(cx), Some(entry));
    assert_eq!(app.apart(cx), None);
    assert!(app.is_on_the_list(cx));
}

/// Of several the button leads to all entries, and a row to its entry. Escape
/// goes back to where somebody was.
#[gpui::test]
fn all_decided_leads_on(cx: &mut TestAppContext) {
    let (vault, questions) = asked_about::one_of_each();
    let app = open(cx, vault);
    app.lock_screen_is_gone(cx);
    let films = app.pick(cx, "Buchladen");
    let begin = |cx: &mut TestAppContext| {
        app.has_to_decide(cx, answered(questions.clone()));
        app.goes_to_the_differences(cx);
        assert!(app.is_all_decided(cx).is_none());
        app.made_up_is_saved(cx);
        let says = ["Your 7 answers are saved.", "Go to all entries"].map(str::to_string);
        assert_eq!(app.is_all_decided(cx), Some(says));
        app.wait(cx, QUESTION_RESTS);
    };
    begin(cx);
    app.click_on(cx, "fp-main-action");
    let place = |cx: &mut TestAppContext| {
        let shown = app.view.read_with(cx, |view, _| view.vm.place().clone());
        (app.apart(cx), shown)
    };
    assert_eq!(place(cx), (None, Place::AllItems));
    assert!(app.is_on_the_list(cx));

    app.with(cx, |view, window, cx| view.show_entry(&films, window, cx));
    begin(cx);
    app.keys(cx, "escape");
    assert_eq!(app.shown(cx), Some(films.clone()));
    assert_eq!(app.apart(cx), None);

    // Neither a key nor a row without an entry asks about it again.
    begin(cx);
    app.keys(cx, "down");
    assert!(app.is_all_decided(cx).is_some());
    // The setting and what is deleted lead nowhere, and nothing can be pressed
    // there.
    let rows = app.view.read_with(cx, |view, _| {
        let rows = view.vm.list().expect("a list").keys().cloned();
        let rows = rows.map(|row| (view.vm.behind_a_decided_row(&row), row));
        rows.collect::<Vec<_>>()
    });
    let leads: Vec<_> = rows.iter().map(|(behind, _)| behind.is_some()).collect();
    assert_eq!(leads.iter().filter(|leads| !**leads).count(), 2);
    let mut heard = heard::again(&mut app.see(cx));
    heard.retain(|node| node.role == gpui::Role::ListBoxOption);
    // The list builds the first one twice, to know how wide a row is.
    heard.dedup_by_key(|node| node.place);
    let pressable: Vec<_> = heard.iter().map(|node| node.pressable).collect();
    assert_eq!(pressable, leads);

    let folder = Place::Group(app.folder_id(cx, "Haushalt").to_string());
    for goes_to in [Behind::Entry(films.clone()), Behind::Folder(folder.clone())] {
        let mut rows = rows.iter();
        let row = rows.find(|(behind, _)| behind.as_ref() == Some(&goes_to));
        let (_, row) = row.expect("its row");
        app.with(cx, |view, window, cx| view.click_row(row, window, cx));
        match goes_to {
            Behind::Entry(entry) => assert_eq!(app.shown(cx), Some(entry)),
            Behind::Folder(folder) => assert_eq!(place(cx), (None, folder)),
        }
        assert_eq!(app.apart(cx), None);
        assert!(app.is_on_the_list(cx));
        begin(cx);
    }
    // A press before the frame that has no button there any more.
    let (_, nowhere) = rows
        .iter()
        .find(|(behind, _)| behind.is_none())
        .expect("one");
    app.with(cx, |view, window, cx| view.click_row(nowhere, window, cx));
    assert!(app.is_all_decided(cx).is_some() && app.shown(cx).is_none());
}

/// The second half of a double click on the button presses nothing on the page
/// of the entry.
#[gpui::test]
fn a_double_click_on_the_way_on_goes_one_step(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    let system = app.pick(cx, "NHD 200");
    let question = about(asked_about::two_passwords(), &system);
    app.has_to_decide(cx, answered(vec![question]));
    app.goes_to_the_differences(cx);
    app.made_up_is_saved(cx);
    app.wait(cx, QUESTION_RESTS);
    app.click_on(cx, "fp-main-action");
    assert_eq!(app.shown(cx), Some(system));
    app.wait(cx, Duration::from_millis(200));
    app.click_on(cx, "fp-main-action");
    assert_eq!(launches().len(), 0);
    app.wait(cx, QUESTION_RESTS);
    app.click_on(cx, "fp-main-action");
    assert_eq!(launches().len(), 1);
}

/// "Go to the entry" leads there also when the answer has given it another folder
/// or name, and the list somebody came from does not have it any more.
#[gpui::test]
fn the_button_leads_to_the_entry_wherever_it_is(cx: &mut TestAppContext) {
    type Comes = fn(&App, &mut TestAppContext);
    let ways: [(&str, Comes); 4] = [
        ("from all entries", |app, cx| {
            app.pick(cx, "Buchladen");
        }),
        ("from its folder", |app, cx| {
            app.go_to_folder(cx, "Haushalt");
            app.pick(cx, "Buchladen");
        }),
        ("from a search", |app, cx| {
            app.keys(cx, "cmd-f");
            app.see(cx).simulate_input("buchl");
            cx.run_until_parked();
            app.pick(cx, "Buchladen");
        }),
        ("from another entry", |app, cx| {
            app.pick(cx, "Mail");
        }),
    ];
    for (way, comes) in ways {
        let mut cx = cx.new_app();
        let cx = &mut cx;
        let (vault, _) = asked_about::one_of_each();
        let app = open(cx, vault);
        app.lock_screen_is_gone(cx);
        let entry = app.id(cx, "Buchladen");
        let question = about(asked_about::two_passwords(), &entry);
        app.has_to_decide(cx, answered(vec![question]));
        comes(&app, cx);
        // Whoever comes back finds the keyboard there.
        app.keys(cx, "cmd-f");
        app.goes_to_the_differences(cx);
        app.the_sync_does(cx, |database| {
            let mut groups = database.iter_all_groups();
            let to = groups
                .find(|group| group.name == "Urlaub")
                .map(|group| group.id());
            drop(groups);
            change_entry(database, "Buchladen", |mut entry| {
                entry.set_unprotected("Title", "Laden");
                entry.move_to(to.expect("a folder")).expect("moved");
            });
        });
        app.made_up_is_saved(cx);
        app.wait(cx, QUESTION_RESTS);
        let [_, goes_on] = app.is_all_decided(cx).expect("it says so");
        assert_eq!(goes_on, "Go to the entry", "{way}");
        app.click_on(cx, "fp-main-action");
        assert_eq!(app.shown(cx), Some(entry), "{way}");
        assert_eq!(app.apart(cx), None, "{way}");
        assert!(app.is_on_the_list(cx), "{way}");
    }
}

/// Mostly the answer changes neither. Then the list is the one somebody came
/// from, and a search in it goes on.
#[gpui::test]
fn the_button_leads_back_to_the_list_the_entry_was_in(cx: &mut TestAppContext) {
    for is_searching in [false, true] {
        let mut cx = cx.new_app();
        let cx = &mut cx;
        let (vault, _) = asked_about::one_of_each();
        let app = open(cx, vault);
        app.lock_screen_is_gone(cx);
        let entry = app.id(cx, "Buchladen");
        let question = about(asked_about::two_passwords(), &entry);
        app.has_to_decide(cx, answered(vec![question]));
        app.go_to_folder(cx, "Haushalt");
        if is_searching {
            app.keys(cx, "cmd-f");
            app.see(cx).simulate_input("buchl");
            cx.run_until_parked();
        }
        app.pick(cx, "Buchladen");
        let list = |cx: &mut TestAppContext| {
            app.view.read_with(cx, |view, _| {
                (view.vm.place().clone(), view.vm.is_searching())
            })
        };
        let before = list(cx);
        assert_eq!(before.1, is_searching);
        app.goes_to_the_differences(cx);
        app.made_up_is_saved(cx);
        app.wait(cx, QUESTION_RESTS);
        app.click_on(cx, "fp-main-action");
        assert_eq!(app.shown(cx), Some(entry), "{is_searching}");
        assert!(list(cx) == before, "{is_searching}");
        assert!(app.is_on_the_list(cx), "{is_searching}");
    }
}

/// The entry of the vault is in question, and somebody wants to begin with its
/// form. Without a field it is the key that edits.
#[track_caller]
fn wants_to_edit(cx: &mut TestAppContext, field: Option<EntryField>) -> (App, tempfile::TempDir) {
    let (app, folder) = both_changed(cx);
    app.lock_screen_is_gone(cx);
    app.meets_the_other_change(cx);
    app.pick(cx, "Mailbox");
    app.wait(cx, A_MOMENT);
    match field {
        None => app.keys(cx, "cmd-e"),
        Some(field) => app.with(cx, |view, window, cx| {
            view.edit_shown(edit::Begin::In(field), window, cx);
        }),
    }
    assert!(!app.is_editing(cx));
    assert!(matches!(app.apart(cx), Some(Apart::Differences(_))));
    app.wait(cx, A_MOMENT);
    (app, folder)
}

/// Whoever wants to edit an entry in question decides first. Then the form
/// opens by itself, where they wanted to begin.
#[track_caller]
fn opens_after_the_answer(cx: &mut TestAppContext, field: Option<EntryField>, why: &str) {
    let (app, _folder) = wants_to_edit(cx, field.clone());
    let entry = app.id(cx, "Mailbox");
    assert!(app.why_it_asks(cx).starts_with(why));
    app.presses(cx, Press::Answer(Side::Remote));
    assert_eq!(app.is_all_decided(cx), None);
    assert_eq!(app.edited(cx), Some(entry));
    assert_eq!(app.apart(cx), None);
    let begins = field.unwrap_or(EntryField::Title);
    assert!(app.field_with_the_cursor(cx) == Some(begins));
}

#[gpui::test]
fn the_form_opens_after_the_answer(cx: &mut TestAppContext) {
    let why = "Decide this first. Editing opens right after.";
    opens_after_the_answer(cx, None, why);
}

#[gpui::test]
fn the_password_can_be_changed_after_the_answer(cx: &mut TestAppContext) {
    let why = "Decide this first. Then you can change the password.";
    opens_after_the_answer(cx, Some(EntryField::Password), why);
}

/// Whoever leaves the page has other things to do: a later answer opens no
/// form.
#[track_caller]
fn takes_the_wish_back(cx: &mut TestAppContext, leaves: impl FnOnce(&App, &mut TestAppContext)) {
    let (app, _folder) = wants_to_edit(cx, None);
    leaves(&app, cx);
    assert_eq!(app.apart(cx), None);
    app.goes_to_the_differences(cx);
    assert!(!app.why_it_asks(cx).contains("Decide this first"));
    app.presses(cx, Press::Answer(Side::Remote));
    assert!(app.is_all_decided(cx).is_some() && !app.is_editing(cx));
}

#[gpui::test]
fn later_takes_the_wish_back(cx: &mut TestAppContext) {
    takes_the_wish_back(cx, |app, cx| app.presses(cx, Press::Later));
}

#[gpui::test]
fn escape_takes_the_wish_back(cx: &mut TestAppContext) {
    takes_the_wish_back(cx, |app, cx| app.keys(cx, "escape"));
}

#[gpui::test]
fn another_place_takes_the_wish_back(cx: &mut TestAppContext) {
    takes_the_wish_back(cx, |app, cx| {
        app.with(cx, |view, window, cx| {
            view.go_to(Place::Favorites, window, cx);
        });
    });
}

/// A search is over the page and not another place: the wish is still there.
#[gpui::test]
fn a_search_keeps_the_wish(cx: &mut TestAppContext) {
    let (app, _folder) = wants_to_edit(cx, None);
    app.keys(cx, "cmd-f");
    app.see(cx).simulate_input("mail");
    cx.run_until_parked();
    assert_eq!(app.apart(cx), None);
    app.keys(cx, "escape");
    assert!(app.why_it_asks(cx).starts_with("Decide this first."));
}

/// "Later" stands where "Edit" was. The second half of a double click on that
/// takes nothing back. Escape does not wait.
#[gpui::test]
fn a_double_click_on_edit_goes_one_step(cx: &mut TestAppContext) {
    let (app, _folder) = both_changed(cx);
    app.lock_screen_is_gone(cx);
    app.meets_the_other_change(cx);
    let entry = app.pick(cx, "Mailbox");
    app.wait(cx, A_MOMENT);
    app.keys(cx, "cmd-e");
    assert!(app.why_it_asks(cx).starts_with("Decide this first."));
    app.keys(cx, "escape");
    assert_eq!((app.apart(cx), app.shown(cx)), (None, Some(entry.clone())));

    app.wait(cx, A_MOMENT);
    app.with(cx, |view, window, cx| {
        view.edit_focus.clone().focus(window, cx)
    });
    app.tap(cx, "space");
    assert!(app.why_it_asks(cx).starts_with("Decide this first."));
    let later = app.at(cx, "fp-quiet-verb").expect("“Later”").center();
    app.wait(cx, Duration::from_millis(200));
    app.click(cx, later);
    assert!(app.why_it_asks(cx).starts_with("Decide this first."));
    app.wait(cx, QUESTION_RESTS);
    app.click(cx, later);
    assert_eq!((app.apart(cx), app.shown(cx)), (None, Some(entry)));
    // The buttons of the entry are there now, and the second half of one on
    // "Later" does not press them.
    let now = |cx: &mut TestAppContext| {
        let page = |view: &MainView| view.vm.page()?.entry().map(|page| page.starred);
        let starred = app.view.read_with(cx, |view, _| page(view));
        (starred, app.menu_is_open(cx), app.apart(cx))
    };
    let before = now(cx);
    app.wait(cx, Duration::from_millis(200));
    app.click(cx, later);
    assert!(now(cx) == before);
    app.wait(cx, QUESTION_RESTS);
    app.click(cx, later);
    assert!(now(cx) != before, "nothing is there");
}

/// Somebody has decided about this entry and wants to edit it once that is
/// saved.
fn waits_for_the_form(cx: &mut TestAppContext) -> (App, EntryKey) {
    let (vault, _) = asked_about::one_of_each();
    let app = open(cx, vault);
    app.lock_screen_is_gone(cx);
    let entry = app.pick(cx, "Buchladen");
    let question = about(asked_about::two_passwords(), &entry);
    let thing = question.thing.clone();
    let all = MadeUp {
        then: Some((thing, Then::Edit)),
        ..answered(vec![question])
    };
    app.has_to_decide(cx, all);
    app.goes_to_the_differences(cx);
    (app, entry)
}

/// The entry is in the trash by now. There is nothing to edit, and the page does
/// not lead to it either.
#[gpui::test]
fn no_form_opens_for_what_is_in_the_trash(cx: &mut TestAppContext) {
    let (app, entry) = waits_for_the_form(cx);
    app.state.update(cx, |state, _| {
        let deleted = state.document_for_test().delete_entry(entry.as_str());
        deleted.expect("the entry is there");
    });
    app.made_up_is_saved(cx);
    assert!(!app.is_editing(cx));
    let says = ["Your answer is saved.", "Go to all entries"].map(str::to_string);
    assert_eq!(app.is_all_decided(cx), Some(says));
}

/// The dialog comes just after the window has heard that all is saved. The
/// form does not open under it, and the page leads to the entry.
#[gpui::test]
fn the_form_does_not_open_under_a_dialog(cx: &mut TestAppContext) {
    let (app, _) = waits_for_the_form(cx);
    let vault = app.vault_id(cx);
    app.with(cx, |view, _, cx| {
        let saved = |state: &mut AppState, _: &mut Context<AppState>| state.made_up_is_saved(vault);
        app.state.update(cx, saved);
        view.hear_what_is_settled(cx);
    });
    app.open_dialog(cx);
    app.close_dialog(cx);
    assert!(!app.is_editing(cx));
    let says = ["Your answer is saved.", "Go to the entry"].map(str::to_string);
    assert_eq!(app.is_all_decided(cx), Some(says));
}

/// The form does not open under a dialog. It is there once that closes.
#[gpui::test]
fn the_form_waits_for_the_dialog(cx: &mut TestAppContext) {
    let (app, entry) = waits_for_the_form(cx);
    app.open_dialog(cx);
    app.made_up_is_saved(cx);
    assert!(!app.is_editing(cx));
    app.close_dialog(cx);
    assert_eq!(app.edited(cx), Some(entry));
}

/// Whoever searches while the answers are saved, writes the name of a folder or
/// reads what is new, is somewhere else. No form opens over that, and the page
/// says it once somebody is back.
#[gpui::test]
fn nothing_opens_somewhere_else(cx: &mut TestAppContext) {
    type Goes = fn(&App, &mut TestAppContext);
    let ways: [(&str, Goes); 5] = [
        ("the empty search field", |app, cx| app.keys(cx, "cmd-f")),
        ("the name of a folder", |app, cx| {
            app.dispatch(cx, &MainNewFolder);
            assert!(app.view.read_with(cx, |view, _| view.naming.is_some()));
        }),
        ("a search", |app, cx| {
            app.keys(cx, "cmd-f");
            app.see(cx).simulate_input("mail");
            cx.run_until_parked();
            assert!(app.shown(cx).is_some());
        }),
        ("what a search has found", |app, cx| {
            app.keys(cx, "cmd-f");
            app.see(cx).simulate_input("mail");
            cx.run_until_parked();
            app.with(cx, |view, window, cx| {
                view.focus_list(window, cx);
                assert!(!view.search_has_focus(window, cx));
            });
            assert!(app.shown(cx).is_some());
        }),
        ("the page about a version", |app, cx| {
            app.dispatch(cx, &OpenWhatsNew);
        }),
    ];
    for (way, goes) in ways {
        for then in [None, Some(Then::Edit)] {
            let mut cx = cx.new_app();
            let cx = &mut cx;
            let (vault, _) = asked_about::one_of_each();
            let app = open(cx, vault);
            app.lock_screen_is_gone(cx);
            let entry = app.id(cx, "Buchladen");
            let question = about(asked_about::two_passwords(), &entry);
            let thing = question.thing.clone();
            let all = MadeUp {
                then: then.map(|then| (thing, then)),
                ..answered(vec![question])
            };
            app.has_to_decide(cx, all);
            app.goes_to_the_differences(cx);
            goes(&app, cx);
            let there = |cx: &mut TestAppContext| {
                app.with(cx, |view, window, cx| {
                    let (names, news) = (view.naming.is_some(), view.shows_news());
                    let found = view.shown().filter(|_| view.vm.is_searching());
                    let query = view.vm.query().to_string();
                    (names, news, found.cloned(), query, window.focused(cx))
                })
            };
            let before = there(cx);
            app.made_up_is_saved(cx);
            assert!(!app.is_editing(cx), "{way}");
            assert!(there(cx) == before, "{way}: nothing moves");
            app.keys(cx, "escape");
            assert!(app.is_all_decided(cx).is_some(), "{way}");
            assert!(!app.is_editing(cx) && app.shown(cx).is_none(), "{way}");
        }
    }
}

/// Both sides of a secret show while somebody gives the last answer. Once the
/// file has it nothing of them is left, wherever the window is by then, and
/// nothing of them is back once somebody is. No row is selected on the page
/// then, since a row that is selected is a question.
#[gpui::test]
fn no_secret_shows_once_all_is_decided(cx: &mut TestAppContext) {
    type Goes = fn(&App, &mut TestAppContext);
    let ways: [(&str, Goes); 6] = [
        ("the page", |_, _| {}),
        ("the empty search field", |app, cx| app.keys(cx, "cmd-f")),
        ("a search", |app, cx| {
            app.keys(cx, "cmd-f");
            app.see(cx).simulate_input("mail");
            cx.run_until_parked();
            assert_eq!(app.apart(cx), None);
        }),
        ("a new entry", |app, cx| {
            app.keys(cx, "cmd-n");
            assert!(app.is_editing(cx));
        }),
        ("the page about a version", |app, cx| {
            app.dispatch(cx, &OpenWhatsNew);
        }),
        ("another page", |app, cx| {
            app.with(cx, |view, window, cx| view.open_security(window, cx));
        }),
    ];
    let kinds = [
        ("a password", asked_about::two_passwords(), What::Password),
        (
            "an own field",
            asked_about::two_secrets(),
            What::Own("PIN".into()),
        ),
    ];
    let all = ways
        .into_iter()
        .flat_map(|way| kinds.clone().map(|kind| (way, kind)));
    for ((way, goes), (kind, question, what)) in all {
        let case = format!("{way}, {kind}");
        let mut cx = cx.new_app();
        let cx = &mut cx;
        let app = asks(cx, vec![question.clone()]);
        let shows = |cx: &mut TestAppContext| {
            app.view.read_with(cx, |view, cx| {
                let now = cx.background_executor().now();
                let sides = [Side::Local, Side::Remote];
                sides.map(|side| view.vm.shows_side(&what, side, now))
            })
        };
        // Whether the page is there, with nothing of them and no row selected.
        let is_there = |cx: &mut TestAppContext| {
            assert_eq!(shows(cx), [false; 2], "{case}");
            assert!(app.at(cx, "fp-field-secret").is_none(), "{case}");
            assert_eq!(app.page_says(cx), None, "{case}");
            app.view.read_with(cx, |view, _| {
                let is_apart = matches!(view.vm.apart(), Some(Apart::Differences(_)));
                assert!(!is_apart || view.vm.selected().is_none(), "{case}");
                is_apart
            })
        };
        for side in [Side::Local, Side::Remote] {
            app.presses(cx, Press::Show(what.clone(), side));
        }
        app.has_to_decide(cx, answered(vec![question]));
        assert_eq!(shows(cx), [true; 2], "{case}");
        goes(&app, cx);
        app.made_up_is_saved(cx);
        is_there(cx);
        app.keys(cx, "escape");
        // It leads away from the page, and back to what it was open under. From
        // another page nothing leads back to one that is over.
        let leads_back = !["the page", "another page"].contains(&way);
        assert_eq!(is_there(cx), leads_back, "{case}");
    }
}

/// The answer took the entry away. There is nothing to edit, and the page says
/// what has become of the answers.
#[gpui::test]
fn no_form_opens_for_what_is_gone(cx: &mut TestAppContext) {
    let gone = asked_about::deleted(false);
    let thing = gone.thing.clone();
    let app = asks(cx, vec![gone.clone()]);
    let all = MadeUp {
        then: Some((thing, Then::Edit)),
        ..answered(vec![gone])
    };
    app.has_to_decide(cx, all);
    app.made_up_is_saved(cx);
    assert!(!app.is_editing(cx) && app.is_all_decided(cx).is_some());
}

/// Which folder an entry is in has nothing to do with the question.
#[gpui::test]
fn moving_an_entry_asks_nothing(cx: &mut TestAppContext) {
    let (vault, _) = asked_about::one_of_each();
    let app = open(cx, vault);
    app.lock_screen_is_gone(cx);
    let entry = app.pick(cx, "Buchladen");
    let question = about(asked_about::two_passwords(), &entry);
    app.has_to_decide(cx, MadeUp::new(vec![question]));
    app.wait(cx, A_MOMENT);
    app.dispatch(cx, &MoveEntryToGroup);
    assert_eq!(app.apart(cx), None);
    assert_eq!(app.edited(cx), Some(entry));
}
