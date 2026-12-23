//! The entry editor of the old window over an entry that changes while it is
//! open. What is compared how is tested next to `VaultDocument::save_edit`;
//! these tests go through the window: its text fields, its questions and what
//! ends up in the vault.
use super::*;
use crate::app::VaultStatus;
use crate::domain::{CustomField, VaultGroup, VaultSnapshot};
use crate::keepass::VaultDocument;
use crate::ui::screens::entry_question::value_on_screen;
use gpui::TestAppContext;
use gpui_component::Root;

struct Bench {
    state: Entity<AppState>,
    shell: Entity<AppShell>,
    window: AnyWindowHandle,
    entry: String,
    work: String,
    personal: String,
}

fn field(key: &str, value: &str, protected: bool) -> CustomField {
    CustomField {
        key: key.into(),
        value: value.into(),
        protected,
    }
}

/// The main window over a vault with two folders and one entry, which is
/// selected and open in the editor.
fn bench(cx: &mut TestAppContext) -> Bench {
    cx.update(|cx| {
        gpui_component::init(cx);
        crate::app::actions::init(cx);
    });
    let mut document = VaultDocument::new(
        ::keepass::db::Database::new(),
        VaultSnapshot::new(VaultGroup::default()),
        "pw".to_string(),
        None,
    );
    let root = document.database().root().id().to_string();
    let work = document.create_group(&root, "Work").expect("a folder");
    let personal = document.create_group(&root, "Personal").expect("a folder");
    let draft = EntryDraft {
        title: "Mail".into(),
        username: "alice".into(),
        password: Zeroizing::new("first".into()),
        url: "https://mail.example".into(),
        notes: "line one\nline two\r\nline three".into(),
        tags: vec!["team".into(), "Favorite".into()],
        otp: Zeroizing::new("JBSWY3DPEHPK3PXP".into()),
        custom_fields: vec![
            field("KEY_FILE", "-----BEGIN-----\nabc\n-----END-----\n", true),
            field("SAP_CLIENT", "100", false),
        ],
    };
    let entry = document.create_entry(&work, &draft).expect("an entry");

    let state = cx.new(|_| {
        let mut state = AppState::default();
        state.open_for_test(
            PathBuf::from("/nonexistent/ferrispass-edit-tests/Work.kdbx"),
            document,
        );
        state
    });
    let mut shell = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| AppShell::new(state.clone(), window, cx));
        shell = Some(view.clone());
        Root::new(view, window, cx)
    });
    let bench = Bench {
        state,
        shell: shell.expect("the main window's view"),
        window: window.into(),
        entry,
        work,
        personal,
    };
    cx.run_until_parked();
    bench.open_editor(cx);
    bench
}

impl Bench {
    fn in_shell<R>(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut AppShell, &mut Window, &mut Context<AppShell>) -> R,
    ) -> R {
        let result = self
            .window
            .update(cx, |_, window, cx| {
                self.shell.update(cx, |shell, cx| f(shell, window, cx))
            })
            .expect("the main window");
        cx.run_until_parked();
        result
    }

    fn open_editor(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            // Both, because choosing what is chosen already does nothing.
            state.select_group(self.work.clone(), cx);
            state.select_library(crate::app::LibrarySelection::AllItems, cx);
            state.select_entry(self.entry.clone(), cx);
        });
        self.in_shell(cx, |shell, window, cx| {
            shell.begin_edit_selected_entry(window, cx);
        });
        assert!(self.editor_is_open(cx));
    }

    fn editor_is_open(&self, cx: &mut TestAppContext) -> bool {
        self.state.read_with(cx, |state, _| {
            matches!(state.overlay(), Overlay::EditEntry { .. })
        })
    }

    fn typed(&self, cx: &mut TestAppContext, field: EntryField, text: &str) {
        self.in_shell(cx, |shell, window, cx| {
            shell.fill_field(&field, text, window, cx);
        });
    }

    fn save(&self, cx: &mut TestAppContext) {
        self.in_shell(cx, |shell, window, cx| shell.submit_entry_form(window, cx));
    }

    /// Something else changes the vault, as a sync does: past the editor.
    fn elsewhere<R>(
        &self,
        cx: &mut TestAppContext,
        change: impl FnOnce(&mut VaultDocument) -> Result<R, MutationError>,
    ) -> R {
        let result = self.state.update(cx, |state, cx| {
            let result = change(state.document_for_test()).expect("a change");
            cx.notify();
            result
        });
        cx.run_until_parked();
        result
    }

    fn fields_elsewhere(&self, cx: &mut TestAppContext, change: impl FnOnce(&mut EntryDraft)) {
        self.elsewhere(cx, |document| document.change_entry(&self.entry, change));
    }

    fn held<R>(&self, cx: &mut TestAppContext, f: impl FnOnce(&VaultDocument) -> R) -> R {
        self.state.read_with(cx, |state, _| {
            let VaultStatus::Open { document, .. } = state.vault_status() else {
                panic!("the vault is open");
            };
            f(document)
        })
    }

    fn fields(&self, cx: &mut TestAppContext) -> EntryDraft {
        self.held(cx, |document| {
            let entry = document.open_entry(&self.entry).expect("the entry");
            entry.fields().clone()
        })
    }

    fn asked(&self, cx: &mut TestAppContext) -> Vec<EntryField> {
        self.shell.read_with(cx, |shell, _| {
            let asked = shell.entry_edit().asked().iter();
            asked.map(|asked| asked.question.field.clone()).collect()
        })
    }

    fn choose(&self, cx: &mut TestAppContext, index: usize, choice: Choice) {
        self.in_shell(cx, |shell, window, cx| {
            shell.choose_for_field(index, choice, window, cx);
        });
    }
}

#[gpui::test]
fn saving_writes_what_was_typed_and_keeps_the_rest(cx: &mut TestAppContext) {
    let app = bench(cx);
    let before = app.fields(cx);
    app.typed(cx, EntryField::Username, "bob");
    // A sync brings a new password, another field and a tag.
    app.fields_elsewhere(cx, |entry| {
        entry.password = Zeroizing::new("from elsewhere".into());
        entry.custom_fields.push(field("SAP_SYSNR", "00", false));
        entry.tags.push("new tag".into());
    });

    app.save(cx);

    assert!(!app.editor_is_open(cx), "there is nothing to ask");
    let now = app.fields(cx);
    assert_eq!(now.username, "bob");
    assert_eq!(now.password.as_str(), "from elsewhere");
    assert_eq!(now.tags, ["team", "Favorite", "new tag"]);
    // One line on screen, three in the vault: untouched, so they stay.
    assert_eq!(now.notes, before.notes);
    assert!(now.custom_fields.contains(&before.custom_fields[0]));
    assert!(
        now.custom_fields
            .iter()
            .any(|field| field.key == "SAP_SYSNR")
    );
}

#[gpui::test]
fn an_entry_without_a_title_does_not_get_one(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.fields_elsewhere(cx, |entry| entry.title = String::new());
    app.open_editor(cx);
    app.shell.read_with(cx, |shell, cx| {
        assert_eq!(shell.new_entry_title_input.read(cx).value(), UNTITLED);
    });
    app.typed(cx, EntryField::Username, "bob");
    app.save(cx);
    assert_eq!(app.fields(cx).title, "");
    assert_eq!(app.fields(cx).username, "bob");
}

#[gpui::test]
fn a_password_changed_on_both_sides_stays_as_typed_on_request(cx: &mut TestAppContext) {
    answer_about_the_password(cx, Choice::Mine, "typed here");
}

#[gpui::test]
fn a_password_changed_on_both_sides_becomes_the_other_on_request(cx: &mut TestAppContext) {
    answer_about_the_password(cx, Choice::Other, "from elsewhere");
}

fn answer_about_the_password(cx: &mut TestAppContext, choice: Choice, expected: &str) {
    let app = bench(cx);
    app.typed(cx, EntryField::Password, "typed here");
    app.fields_elsewhere(cx, |entry| {
        entry.password = Zeroizing::new("from elsewhere".into());
    });
    app.save(cx);

    assert!(app.editor_is_open(cx));
    assert_eq!(app.asked(cx), [EntryField::Password]);
    assert_eq!(app.fields(cx).password.as_str(), "from elsewhere");
    app.shell.read_with(cx, |shell, cx| {
        let typed = shell.new_entry_password_input.read(cx).value();
        assert_eq!(typed, "typed here", "what was typed is still there");
    });

    // Saving again without a choice asks again and writes nothing.
    app.save(cx);
    assert_eq!(app.asked(cx), [EntryField::Password]);
    assert_eq!(app.fields(cx).password.as_str(), "from elsewhere");

    app.choose(cx, 0, choice);
    assert!(!app.editor_is_open(cx), "the save went on by itself");
    assert_eq!(app.fields(cx).password.as_str(), expected);
}

#[gpui::test]
fn the_other_secret_is_covered_until_its_eye_is_clicked(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.typed(cx, EntryField::Password, "typed here");
    app.typed(cx, EntryField::Username, "bob");
    app.fields_elsewhere(cx, |entry| {
        entry.password = Zeroizing::new("from elsewhere".into());
        entry.username = "carol".into();
    });
    app.save(cx);

    let on_screen = |app: &Bench, cx: &mut TestAppContext| -> Vec<SharedString> {
        app.shell.read_with(cx, |shell, _| {
            shell
                .entry_edit()
                .asked()
                .iter()
                .map(value_on_screen)
                .collect()
        })
    };
    assert_eq!(app.asked(cx), [EntryField::Username, EntryField::Password]);
    let shown = on_screen(&app, cx);
    assert_eq!(shown[0], "carol");
    assert!(
        shown[1].chars().all(|character| character == '•'),
        "{shown:?}"
    );

    app.in_shell(cx, |shell, _, cx| shell.toggle_other_value(1, cx));
    assert_eq!(on_screen(&app, cx)[1], "from elsewhere");
    app.in_shell(cx, |shell, _, cx| shell.toggle_other_value(1, cx));
    assert!(on_screen(&app, cx)[1].starts_with('•'));
}

#[gpui::test]
fn each_question_waits_for_its_own_answer(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.typed(cx, EntryField::Username, "bob");
    app.typed(cx, EntryField::Password, "typed here");
    app.fields_elsewhere(cx, |entry| {
        entry.username = "carol".into();
        entry.password = Zeroizing::new("from elsewhere".into());
    });
    app.save(cx);

    // The same button twice, as a double click does: one answer.
    app.choose(cx, 0, Choice::Mine);
    app.choose(cx, 0, Choice::Mine);
    assert_eq!(app.asked(cx).len(), 2);
    assert_eq!(app.fields(cx).username, "carol", "nothing is written yet");

    // The password changes once more before the last answer. The answer was
    // about another one, so it is asked about again; the user name is settled.
    app.fields_elsewhere(cx, |entry| entry.password = Zeroizing::new("third".into()));
    app.choose(cx, 1, Choice::Mine);
    assert_eq!(app.asked(cx), [EntryField::Password]);
    assert_eq!(app.fields(cx).password.as_str(), "third");
    app.choose(cx, 0, Choice::Mine);

    assert!(!app.editor_is_open(cx));
    let now = app.fields(cx);
    assert_eq!(now.username, "bob");
    assert_eq!(now.password.as_str(), "typed here");
}

#[gpui::test]
fn the_other_extra_field_is_taken_with_its_protection(cx: &mut TestAppContext) {
    let app = bench(cx);
    // Changed here and removed there, removed here and changed there, and
    // added on both sides.
    app.in_shell(cx, |shell, window, cx| {
        let rows: Vec<usize> = shell
            .new_entry_custom_fields
            .iter()
            .map(|row| row.id)
            .collect();
        shell.remove_custom_field_row(rows[0], window, cx);
        let client = shell.new_entry_custom_fields[0].value_input.clone();
        client.update(cx, |input, cx| input.set_value("300", window, cx));
        shell.push_filled_row("PIN", "1111", false, window, cx);
    });
    app.fields_elsewhere(cx, |entry| {
        entry.custom_fields = vec![field("KEY_FILE", "new", true), field("PIN", "2222", true)];
    });
    app.save(cx);
    let extra = |key: &str| EntryField::Extra(key.into());
    assert_eq!(
        app.asked(cx),
        [extra("KEY_FILE"), extra("PIN"), extra("SAP_CLIENT")]
    );
    for index in 0..3 {
        app.choose(cx, index, Choice::Other);
    }
    assert!(!app.editor_is_open(cx));
    assert_eq!(
        app.fields(cx).custom_fields,
        [field("KEY_FILE", "new", true), field("PIN", "2222", true)]
    );
}

#[gpui::test]
fn a_folder_changed_on_both_sides_is_a_question(cx: &mut TestAppContext) {
    let app = bench(cx);
    let third = app.elsewhere(cx, |document| {
        let root = document.database().root().id().to_string();
        document.create_group(&root, "Third")
    });
    app.in_shell(cx, |shell, window, cx| {
        shell.set_new_entry_target_group(third.clone(), window, cx);
    });
    app.elsewhere(cx, |document| {
        document.move_entry(&app.entry, &app.personal)
    });
    app.save(cx);
    assert_eq!(app.asked(cx), [EntryField::Folder]);

    app.choose(cx, 0, Choice::Other);
    assert!(!app.editor_is_open(cx));
    let folder = app.held(cx, |document| {
        document.snapshot().find_entry_group_id(&app.entry)
    });
    assert_eq!(folder, Some(app.personal.clone()));
    assert_ne!(app.work, app.personal);
}

#[gpui::test]
fn a_move_elsewhere_is_said_after_the_save(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.elsewhere(cx, |document| {
        document.move_entry(&app.entry, &app.personal)
    });
    app.shell.read_with(cx, |shell, cx| {
        let done = EditDone {
            fields_changed: true,
            found_in: Some(app.personal.clone()),
            ..EditDone::default()
        };
        assert_eq!(
            shell.saved_message(&done, cx).as_deref(),
            Some("Saved. The entry was moved elsewhere and is in 'Personal' now.")
        );
        assert_eq!(shell.saved_message(&EditDone::default(), cx), None);
    });
    app.typed(cx, EntryField::Username, "bob");
    app.save(cx);
    assert!(!app.editor_is_open(cx));
    assert_eq!(app.fields(cx).username, "bob");
}

#[gpui::test]
fn an_entry_deleted_elsewhere_keeps_the_draft_and_asks(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.typed(cx, EntryField::Password, "typed here");
    app.elsewhere(cx, |document| document.delete_entry(&app.entry));
    let deleted = |app: &Bench, cx: &mut TestAppContext| {
        app.shell
            .read_with(cx, |shell, _| shell.entry_edit().deleted())
    };
    app.save(cx);
    app.save(cx);
    assert!(app.editor_is_open(cx), "the draft is still there");
    assert_eq!(deleted(&app, cx), Some(Deleted::InTrash));
    assert_eq!(app.fields(cx).password.as_str(), "first", "untouched");

    // Deleted for good before the answer: that is another question.
    app.elsewhere(cx, |document| document.delete_entry_permanent(&app.entry));
    app.in_shell(cx, |shell, window, cx| shell.bring_entry_back(window, cx));
    assert_eq!(deleted(&app, cx), Some(Deleted::ForGood));
    assert!(app.held(cx, |document| {
        document.snapshot().live_entries().is_empty()
    }));

    app.in_shell(cx, |shell, window, cx| shell.bring_entry_back(window, cx));
    assert!(!app.editor_is_open(cx));
    let saved = app.held(cx, |document| {
        let id = document.snapshot().live_entries()[0].id.clone();
        let entry = document.open_entry(&id).expect("the new entry");
        entry.fields().clone()
    });
    assert_eq!(saved.password.as_str(), "typed here");
    assert_eq!(saved.notes, "line one\nline two\r\nline three");
    assert_eq!(saved.tags, ["team", "Favorite"]);
}

#[gpui::test]
fn a_lock_takes_the_held_entry_and_the_questions(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.typed(cx, EntryField::Password, "typed here");
    app.fields_elsewhere(cx, |entry| entry.password = Zeroizing::new("other".into()));
    app.save(cx);
    app.shell.read_with(cx, |shell, _| {
        assert!(shell.entry_edit.opened.is_some());
        assert_eq!(shell.entry_edit.asked.len(), 1);
    });

    cx.update(|cx| lock_service::lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    app.shell.read_with(cx, |shell, _| {
        assert!(shell.entry_edit.opened.is_none());
        assert!(shell.entry_edit.asked.is_empty());
    });
}

#[gpui::test]
fn a_folder_renamed_elsewhere_keeps_that_name_or_says_it_once(cx: &mut TestAppContext) {
    let app = bench(cx);
    let open = |app: &Bench, cx: &mut TestAppContext| {
        app.in_shell(cx, |shell, window, cx| {
            let state = shell.state.clone();
            state.update(cx, |state, cx| {
                let _ = state.close_overlay(cx);
            });
            let group_id = app.work.clone();
            shell.on_action_rename_group_op(&RenameGroupOp { group_id }, window, cx);
        });
    };
    let name = |app: &Bench, cx: &mut TestAppContext| {
        app.shell
            .read_with(cx, |shell, cx| shell.folder_name(&app.work, cx))
    };
    let submit = |app: &Bench, cx: &mut TestAppContext| {
        app.in_shell(cx, |shell, window, cx| shell.submit_group_form(window, cx));
    };

    // Renamed elsewhere, and nothing typed here.
    open(&app, cx);
    app.elsewhere(cx, |document| document.rename_group(&app.work, "Customers"));
    submit(&app, cx);
    assert_eq!(name(&app, cx), "Customers");

    // Renamed on both sides: said once, and the next save goes through.
    open(&app, cx);
    app.elsewhere(cx, |document| document.rename_group(&app.work, "Clients"));
    app.in_shell(cx, |shell, window, cx| {
        shell
            .new_group_name_input
            .update(cx, |input, cx| input.set_value("Projects", window, cx));
    });
    submit(&app, cx);
    assert_eq!(name(&app, cx), "Clients");
    submit(&app, cx);
    assert_eq!(name(&app, cx), "Projects");
}
