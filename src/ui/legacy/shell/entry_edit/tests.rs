//! The entry editor of the old window over an entry that changes while it is
//! open. What is compared how is tested next to `VaultDocument::save_edit`;
//! these tests go through the window: its text fields, its questions and what
//! ends up in the vault.
use super::*;
use crate::app::VaultStatus;
use crate::domain::{CustomField, VaultGroup, VaultSnapshot};
use crate::keepass::{DecodedDatabase, EntryFile, VaultDocument};
use crate::ui::screens::entry_question::value_on_screen;
use crate::ui::vm::question_text;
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

fn key_file() -> EntryFile {
    let contents = Zeroizing::new(b"-----BEGIN-----".to_vec());
    EntryFile::new("key.pem", contents).expect("it is small")
}

/// Puts another content into the open vault, as a merge does.
fn replace_database(document: &mut VaultDocument, database: ::keepass::db::Database) {
    document.replace_database(DecodedDatabase::new(database, document.known_icons()));
}

/// The main window over a vault with two folders and one entry, which is
/// selected and open in the editor.
fn bench(cx: &mut TestAppContext) -> Bench {
    crate::ui::app_shell::OLD_SHAPE.set(true);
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
        expires: Some(chrono::DateTime::UNIX_EPOCH.naive_utc()),
        custom_fields: vec![
            field("KEY_FILE", "-----BEGIN-----\nabc\n-----END-----\n", true),
            field("SAP_CLIENT", "100", false),
        ],
        files: vec![key_file()],
        standard_icon: None,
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
            let input = shell.field_input(&field).expect("a text field").clone();
            input.update(cx, |input, cx| {
                input.set_value(text.to_string(), window, cx);
            });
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
    assert_eq!(now.expires, before.expires, "the editor does not show it");
    assert_eq!(now.files, [key_file()], "nor this");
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

/// For the picture in the Dock. Nothing that was typed is lost.
#[gpui::test]
fn covering_puts_dots_over_whatever_an_eye_has_shown(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.typed(cx, EntryField::Password, "typed here");
    app.fields_elsewhere(cx, |entry| {
        entry.password = Zeroizing::new("from elsewhere".into());
    });
    app.save(cx);
    let secrets = |shell: &AppShell| {
        let rows = shell.new_entry_custom_fields.iter();
        let own = rows.filter(|row| row.protected);
        let own: Vec<_> = own.map(|row| row.value_input.clone()).collect();
        assert_eq!(own.len(), 1, "the key is protected");
        let fields = [
            &shell.password_input,
            &shell.new_entry_password_input,
            &shell.new_entry_otp_input,
        ];
        own.into_iter().chain(fields.map(Clone::clone))
    };
    app.in_shell(cx, |shell, window, cx| {
        for field in secrets(shell) {
            field.update(cx, |field, cx| field.set_masked(false, window, cx));
        }
        shell.toggle_other_value(0, cx);
        shell.toggle_password_reveal(app.entry.clone(), cx);
    });
    app.in_shell(cx, |shell, window, cx| shell.cover_secrets(window, cx));
    app.shell.read_with(cx, |shell, cx| {
        for field in secrets(shell) {
            assert!(field.read(cx).presentation().is_masked());
        }
        assert!(value_on_screen(&shell.entry_edit().asked()[0]).starts_with('•'));
        assert!(!shell.is_password_revealed(&app.entry));
        let typed = shell.new_entry_password_input.read(cx).value();
        assert_eq!(typed, "typed here");
    });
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
            Some("Saved. The entry was moved in the meantime and is in “Personal” now.")
        );
        assert_eq!(shell.saved_message(&EditDone::default(), cx), None);
        let brought_back = EditDone {
            moved_to: Some(app.work.clone()),
            brought_back: true,
            ..EditDone::default()
        };
        assert_eq!(
            shell.saved_message(&brought_back, cx).as_deref(),
            Some("Saved. The entry is out of the trash and in “Work”.")
        );
        let moved = EditDone {
            brought_back: false,
            ..brought_back
        };
        assert_eq!(
            shell.saved_message(&moved, cx).as_deref(),
            Some("Moved to Work.")
        );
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
    assert!(matches!(deleted(&app, cx), Some(Deleted::InTrash(_))));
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
        app.shell.read_with(cx, |shell, cx| {
            let name = shell.folder_name(&app.work, cx);
            name.expect("the folder")
        })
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

    // Named the same on both sides: nothing to say and nothing to save.
    let generation = |app: &Bench, cx: &mut TestAppContext| app.held(cx, VaultDocument::generation);
    let type_name = |app: &Bench, cx: &mut TestAppContext, name: &'static str| {
        app.in_shell(cx, |shell, window, cx| {
            shell
                .new_group_name_input
                .update(cx, |input, cx| input.set_value(name, window, cx));
        });
    };
    let dialog_is_open = |app: &Bench, cx: &mut TestAppContext| {
        app.state.read_with(cx, |state, _| {
            matches!(state.overlay(), Overlay::RenameGroup { .. })
        })
    };
    open(&app, cx);
    app.elsewhere(cx, |document| document.rename_group(&app.work, "Archive"));
    let before = generation(&app, cx);
    type_name(&app, cx, "Archive");
    submit(&app, cx);
    assert!(!dialog_is_open(&app, cx));
    assert_eq!(generation(&app, cx), before);
}

/// Another program can leave blanks around a name. Taking them away is a
/// change like any other, and a folder that is gone is said to be gone.
#[gpui::test]
fn a_folder_dialog_knows_what_was_typed_and_what_is_there(cx: &mut TestAppContext) {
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
    let changed_elsewhere = |app: &Bench, cx: &mut TestAppContext, gone: bool| {
        app.state.update(cx, |state, _| {
            let document = state.document_for_test();
            let mut database = document.database().clone();
            let work = crate::keepass::repository::find_group_id(&database, &app.work);
            let mut folder = database
                .group_mut(work.expect("the folder"))
                .expect("the folder");
            if gone {
                folder.remove();
            } else {
                folder.name = " Work ".into();
            }
            replace_database(document, database);
        });
        cx.run_until_parked();
    };
    let submit = |app: &Bench, cx: &mut TestAppContext| {
        app.in_shell(cx, |shell, window, cx| shell.submit_group_form(window, cx));
    };
    let name = |app: &Bench, cx: &mut TestAppContext| {
        app.shell
            .read_with(cx, |shell, cx| shell.folder_name(&app.work, cx))
    };
    changed_elsewhere(&app, cx, false);
    open(&app, cx);
    submit(&app, cx);
    assert_eq!(name(&app, cx).as_deref(), Some(" Work "), "nobody typed");
    open(&app, cx);
    app.in_shell(cx, |shell, window, cx| {
        shell
            .new_group_name_input
            .update(cx, |input, cx| input.set_value("Work", window, cx));
    });
    submit(&app, cx);
    assert_eq!(name(&app, cx).as_deref(), Some("Work"));

    // The name is not kept beyond the dialog, also not when a lock closes it.
    let held = |app: &Bench, cx: &mut TestAppContext| {
        app.shell.read_with(cx, |shell, cx| {
            let typed = shell.new_group_name_input.read(cx).value().to_string();
            (shell.renaming.is_some(), typed)
        })
    };
    assert_eq!(held(&app, cx), (false, String::new()));
    open(&app, cx);
    assert_eq!(held(&app, cx), (true, "Work".into()));
    changed_elsewhere(&app, cx, true);
    app.in_shell(cx, |shell, window, cx| {
        assert!(
            shell.may_rename_folder(&app.work, "Mine", window, cx),
            "nobody says that the folder is gone"
        );
    });
    cx.update(|cx| lock_service::lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    assert_eq!(held(&app, cx), (false, String::new()));
}

fn extra(key: &str) -> EntryField {
    EntryField::Extra(key.into())
}

impl Bench {
    /// Changes the row of the extra field `key`.
    fn typed_row(&self, cx: &mut TestAppContext, key: &str, new_key: &str, value: &str) {
        self.in_shell(cx, |shell, window, cx| {
            let mut rows = shell.new_entry_custom_fields.iter();
            let row = rows
                .find(|row| row.key_input.read(cx).value() == key)
                .expect("a row with this name");
            let (key_input, value_input) = (row.key_input.clone(), row.value_input.clone());
            key_input.update(cx, |input, cx| {
                input.set_value(new_key.to_string(), window, cx);
            });
            value_input.update(cx, |input, cx| {
                input.set_value(value.to_string(), window, cx);
            });
        });
    }

    /// The only extra field of the entry is one with blanks in its name, as
    /// another program can write it.
    fn only_code_with_blanks(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, _| {
            let document = state.document_for_test();
            let mut database = document.database().clone();
            let id = crate::keepass::repository::find_entry_id(&database, &self.entry);
            let mut entry = database
                .entry_mut(id.expect("the entry"))
                .expect("the entry");
            for key in ["SAP_CLIENT", "KEY_FILE", "Code"] {
                entry.fields.remove(key);
            }
            entry.set_unprotected(" Code ", "1");
            replace_database(document, database);
        });
        cx.run_until_parked();
    }

    /// A row as the plus button adds it, filled in.
    fn added_row(&self, cx: &mut TestAppContext, key: &str, value: &str) {
        self.in_shell(cx, |shell, window, cx| {
            shell.add_custom_field_row(window, cx);
            let row = shell.new_entry_custom_fields.last().expect("the new row");
            let (key_input, value_input) = (row.key_input.clone(), row.value_input.clone());
            key_input.update(cx, |input, cx| {
                input.set_value(key.to_string(), window, cx);
            });
            value_input.update(cx, |input, cx| {
                input.set_value(value.to_string(), window, cx);
            });
        });
    }

    fn error(&self, cx: &mut TestAppContext) -> Option<String> {
        self.shell.read_with(cx, |shell, _| {
            shell.entry_form_error().map(ToString::to_string)
        })
    }
}

/// The text field shows the value without its line breaks, and an entry
/// without a title as "Untitled". A typed text that looks like that is still
/// what the person typed.
#[gpui::test]
fn keeping_mine_writes_what_is_on_screen(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.typed(cx, EntryField::Title, UNTITLED);
    app.typed(cx, EntryField::Username, "ab");
    app.typed(cx, EntryField::Notes, "ab");
    app.fields_elsewhere(cx, |entry| {
        entry.title = String::new();
        entry.username = "a\nb".into();
        entry.notes = "a\r\nb".into();
    });
    app.save(cx);
    assert_eq!(
        app.asked(cx),
        [EntryField::Title, EntryField::Username, EntryField::Notes]
    );
    for index in 0..3 {
        app.choose(cx, index, Choice::Mine);
    }
    assert!(!app.editor_is_open(cx));
    let now = app.fields(cx);
    assert_eq!(now.title, UNTITLED);
    assert_eq!(now.username, "ab");
    assert_eq!(now.notes, "ab");
}

/// The other value goes into the vault as it is, and not as the text field
/// shows it.
#[gpui::test]
fn taking_the_other_value_keeps_its_line_breaks(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.typed(cx, EntryField::Notes, "typed here");
    app.typed_row(cx, "KEY_FILE", "KEY_FILE", "typed here");
    app.fields_elsewhere(cx, |entry| {
        entry.notes = "one\r\ntwo".into();
        entry.custom_fields[0].value = "three\nfour\n".into();
    });
    app.save(cx);
    assert_eq!(app.asked(cx), [EntryField::Notes, extra("KEY_FILE")]);
    app.choose(cx, 0, Choice::Other);
    app.choose(cx, 1, Choice::Other);
    let now = app.fields(cx);
    assert_eq!(now.notes, "one\r\ntwo");
    assert_eq!(now.custom_fields[0].value, "three\nfour\n");
}

#[gpui::test]
fn an_answer_reaches_the_field_it_was_asked_about(cx: &mut TestAppContext) {
    let app = bench(cx);
    let fields = |app: &Bench, cx: &mut TestAppContext| -> Vec<(String, String)> {
        let fields = app.fields(cx).custom_fields.clone();
        let fields = fields.iter().map(|it| (it.key.clone(), it.value.clone()));
        fields.collect()
    };
    let pair = |key: &str, value: &str| (key.to_string(), value.to_string());

    // Two names that differ by the blanks around them.
    app.only_code_with_blanks(cx);
    app.open_editor(cx);
    app.added_row(cx, "Code", "2");
    app.fields_elsewhere(cx, |entry| {
        entry.custom_fields.push(field("Code", "3", false));
    });
    app.save(cx);
    assert_eq!(app.asked(cx), [extra("Code")]);
    app.choose(cx, 0, Choice::Other);
    assert!(!app.editor_is_open(cx));
    assert_eq!(fields(&app, cx), [pair(" Code ", "1"), pair("Code", "3")]);

    // A field that got another name here and another value there.
    app.only_code_with_blanks(cx);
    app.open_editor(cx);
    app.typed_row(cx, " Code ", "Code", "1");
    app.fields_elsewhere(cx, |entry| entry.custom_fields[0].value = "2".into());
    app.save(cx);
    assert_eq!(app.asked(cx), [extra(" Code ")]);
    app.choose(cx, 0, Choice::Other);
    assert!(!app.editor_is_open(cx));
    assert_eq!(fields(&app, cx), [pair(" Code ", "2"), pair("Code", "1")]);

    // Both names are there, one is removed here and changed there.
    app.open_editor(cx);
    app.in_shell(cx, |shell, window, cx| {
        let mut rows = shell.new_entry_custom_fields.iter();
        let row = rows.find(|row| row.key_input.read(cx).value() == "Code");
        let id = row.expect("its row").id;
        shell.remove_custom_field_row(id, window, cx);
    });
    app.fields_elsewhere(cx, |entry| {
        let mut held = entry.custom_fields.iter_mut();
        held.find(|field| field.key == "Code").expect("it").value = "3".into();
    });
    app.save(cx);
    assert_eq!(app.asked(cx), [extra("Code")]);
    app.choose(cx, 0, Choice::Other);
    assert!(!app.editor_is_open(cx));
    assert_eq!(fields(&app, cx), [pair(" Code ", "2"), pair("Code", "3")]);
}

#[gpui::test]
fn the_other_title_fills_an_empty_one(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.typed(cx, EntryField::Title, "Mine");
    app.typed(cx, EntryField::Username, "bob");
    app.fields_elsewhere(cx, |entry| {
        entry.title = "Theirs".into();
        entry.username = "carol".into();
    });
    app.save(cx);
    app.typed(cx, EntryField::Title, "");

    // Without a title nothing is saved, and the open question stays.
    app.choose(cx, 1, Choice::Mine);
    app.save(cx);
    assert!(
        app.error(cx).is_some(),
        "nothing says that a title is missing"
    );
    assert_eq!(
        app.asked(cx),
        [EntryField::Title],
        "the open question is gone"
    );
    app.choose(cx, 0, Choice::Other);
    assert!(!app.editor_is_open(cx), "the other title was not taken");
    assert_eq!(app.fields(cx).title, "Theirs");
    assert_eq!(app.fields(cx).username, "bob");
}

/// The question about a deleted entry stays until its button did something,
/// and an old error doesn't stand next to a new question.
#[gpui::test]
fn a_missing_title_does_not_answer_for_a_deleted_entry(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.typed(cx, EntryField::Title, "");
    app.elsewhere(cx, |document| document.delete_entry(&app.entry));
    app.save(cx);
    assert!(app.error(cx).is_some());
    app.typed(cx, EntryField::Title, "Mine");
    app.save(cx);
    let deleted = |app: &Bench, cx: &mut TestAppContext| {
        app.shell
            .read_with(cx, |shell, _| shell.entry_edit().deleted().is_some())
    };
    assert_eq!(app.error(cx), None, "the title is there by now");
    assert!(deleted(&app, cx));

    app.typed(cx, EntryField::Title, "");
    app.in_shell(cx, |shell, window, cx| shell.bring_entry_back(window, cx));
    assert!(app.error(cx).is_some());
    assert!(deleted(&app, cx), "the question is gone without an answer");
    app.typed(cx, EntryField::Title, "Mine");
    app.save(cx);
    assert!(app.editor_is_open(cx), "it came back without a click");
    // The same when the save is refused for another reason.
    app.added_row(cx, "Password", "1");
    app.in_shell(cx, |shell, window, cx| shell.bring_entry_back(window, cx));
    assert!(app.error(cx).is_some());
    assert!(deleted(&app, cx));
    app.typed_row(cx, "Password", "PIN", "1");
    app.save(cx);
    assert!(app.editor_is_open(cx), "it came back without a click");
    app.in_shell(cx, |shell, window, cx| shell.bring_entry_back(window, cx));
    assert!(!app.editor_is_open(cx));
    assert_eq!(app.fields(cx).title, "Mine");
}

/// A field that is protected elsewhere by now is covered here as soon as its
/// value is taken over. The person's own choice of protection stays.
#[gpui::test]
fn a_secret_that_is_taken_over_stays_covered(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.typed(cx, EntryField::Password, "typed here");
    app.typed_row(cx, "SAP_CLIENT", "SAP_CLIENT", "300");
    app.fields_elsewhere(cx, |entry| {
        entry.password = Zeroizing::new("from elsewhere".into());
        entry.custom_fields = vec![field("SAP_CLIENT", "secret", true)];
    });
    // The key file was removed there, and nobody touched it here.
    app.save(cx);
    assert_eq!(app.asked(cx), [EntryField::Password, extra("SAP_CLIENT")]);
    app.choose(cx, 1, Choice::Other);
    app.save(cx);
    assert_eq!(app.asked(cx), [EntryField::Password], "still open");
    app.shell.read_with(cx, |shell, cx| {
        let mut rows = shell.new_entry_custom_fields.iter();
        let row = rows
            .find(|row| row.key_input.read(cx).value() == "SAP_CLIENT")
            .expect("its row");
        assert_eq!(row.value_input.read(cx).value(), "secret");
        assert!(row.protected && row.value_input.read(cx).presentation().is_masked());
    });
    // The protection is taken away again there. That is not the person's
    // change, so it goes through.
    app.fields_elsewhere(cx, |entry| {
        entry.custom_fields = vec![field("SAP_CLIENT", "secret", false)];
    });
    app.choose(cx, 0, Choice::Mine);
    assert!(!app.editor_is_open(cx));
    assert_eq!(
        app.fields(cx).custom_fields,
        [field("SAP_CLIENT", "secret", false)]
    );
}

/// The person took the protection away here, and a new protected value came
/// from elsewhere. Taking that one takes its protection as well, in the field
/// and in the vault.
#[gpui::test]
fn taking_the_other_value_takes_its_protection_back(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.typed(cx, EntryField::Password, "typed here");
    app.typed_row(cx, "KEY_FILE", "KEY_FILE", "placeholder");
    app.in_shell(cx, |shell, _, cx| {
        let mut rows = shell.new_entry_custom_fields.iter();
        let row = rows.find(|row| row.key_input.read(cx).value() == "KEY_FILE");
        let row = row.expect("its row").id;
        shell.toggle_custom_field_protected(row, cx);
    });
    app.fields_elsewhere(cx, |entry| {
        entry.password = Zeroizing::new("from elsewhere".into());
        entry.custom_fields = vec![field("KEY_FILE", "new secret", true)];
    });
    app.save(cx);
    assert_eq!(app.asked(cx), [EntryField::Password, extra("KEY_FILE")]);
    app.choose(cx, 1, Choice::Other);
    app.save(cx);
    assert_eq!(app.asked(cx), [EntryField::Password], "still open");
    app.shell.read_with(cx, |shell, cx| {
        let mut rows = shell.new_entry_custom_fields.iter();
        let row = rows.find(|row| row.key_input.read(cx).value() == "KEY_FILE");
        let row = row.expect("its row");
        assert_eq!(row.value_input.read(cx).value(), "new secret");
        assert!(row.protected && row.value_input.read(cx).presentation().is_masked());
    });
    app.choose(cx, 0, Choice::Mine);
    assert!(!app.editor_is_open(cx));
    assert_eq!(
        app.fields(cx).custom_fields,
        [field("KEY_FILE", "new secret", true)]
    );
}

/// An extra field called like a built-in one used to replace it, past every
/// question. Two extra fields of one name kept only the last.
#[gpui::test]
fn an_extra_field_needs_a_name_of_its_own(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.added_row(cx, " Password ", "typed here");
    app.fields_elsewhere(cx, |entry| entry.username = "carol".into());
    app.save(cx);
    assert!(app.editor_is_open(cx), "the typed text is still there");
    assert!(
        app.error(cx)
            .is_some_and(|error| error.contains("“Password”"))
    );
    assert_eq!(app.fields(cx).password.as_str(), "first");

    app.typed_row(cx, " Password ", "PIN", "1");
    app.added_row(cx, " PIN", "2");
    app.save(cx);
    assert!(app.editor_is_open(cx));
    assert!(app.error(cx).is_some_and(|error| error.contains("“PIN”")));
    app.typed_row(cx, " PIN", "PIN 2", "2");
    app.save(cx);
    assert!(!app.editor_is_open(cx));
    let saved = app.fields(cx);
    assert!(saved.custom_fields.contains(&field("PIN", "1", false)));
    assert!(saved.custom_fields.contains(&field("PIN 2", "2", false)));

    // The same for a new entry.
    app.state.update(cx, |state, cx| {
        state.open_overlay(Overlay::AddEntry, cx);
    });
    cx.run_until_parked();
    app.typed(cx, EntryField::Title, "New");
    app.added_row(cx, "otp", "typed here");
    app.save(cx);
    assert!(app.error(cx).is_some_and(|error| error.contains("“otp”")));
}

#[gpui::test]
fn the_folder_in_the_editor_is_the_one_it_opened_with(cx: &mut TestAppContext) {
    let app = bench(cx);
    let shown = |app: &Bench, cx: &mut TestAppContext| {
        app.shell
            .read_with(cx, |shell, cx| shell.entry_editor_folder(cx))
    };
    assert_eq!(shown(&app, cx), Some(app.work.clone()));
    app.elsewhere(cx, |document| {
        document.move_entry(&app.entry, &app.personal)
    });
    assert_eq!(shown(&app, cx), Some(app.work.clone()), "moved elsewhere");
    // Its folder is gone for good, as a sync from another device can leave it.
    app.state.update(cx, |state, _| {
        let document = state.document_for_test();
        let mut database = document.database().clone();
        let work = crate::keepass::repository::find_group_id(&database, &app.work);
        let folder = database.group_mut(work.expect("the folder"));
        folder.expect("the folder").remove();
        replace_database(document, database);
    });
    cx.run_until_parked();
    assert_eq!(shown(&app, cx), Some(app.personal.clone()), "it is gone");
}

/// The value of the other side is drawn in every frame.
#[gpui::test]
fn a_question_shows_the_start_of_a_long_value(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.typed(cx, EntryField::Notes, "typed here");
    app.fields_elsewhere(cx, |entry| entry.notes = "from elsewhere ".repeat(100_000));
    app.save(cx);
    let shown = app.shell.read_with(cx, |shell, _| {
        let asked = shell.entry_edit().asked();
        asked.iter().map(value_on_screen).collect::<Vec<_>>()
    });
    assert!(shown[0].starts_with("from elsewhere"));
    assert!(shown[0].len() < 1_100, "{} bytes", shown[0].len());

    let question = question_text(&FieldQuestion {
        field: EntryField::Extra("a long name ".repeat(100_000)),
        theirs: None,
        removed_here: false,
        secret: false,
    });
    assert!(question.contains("a long name"));
    assert!(question.len() < 1_200, "{} bytes", question.len());
}

/// The editor has two text fields for every extra field, and draws all of
/// them. An entry with a hundred thousand would never open in it, and nothing
/// else in the window would answer. It reads all tags with every key.
#[gpui::test]
fn an_entry_with_too_much_in_it_stays_out_of_the_editor(cx: &mut TestAppContext) {
    let app = bench(cx);
    for (fields, tags, files, letters, opens) in [
        (1_000, 1_000, 1_000, 1, true),
        (1_001, 1, 1, 1, false),
        (1, 1_001, 1, 1, false),
        (1, 1, 1_001, 1, false),
        (1, 1, 1, 2_000_000, false),
    ] {
        app.state.update(cx, |state, cx| {
            let _ = state.close_overlay(cx);
        });
        assert!(!app.editor_is_open(cx));
        app.fields_elsewhere(cx, |entry| {
            entry.notes = "a".repeat(letters);
            entry.tags = (0..tags).map(|number| format!("tag{number}")).collect();
            entry.custom_fields = (0..fields)
                .map(|number| field(&format!("Field {number}"), "", false))
                .collect();
            let file = |number| EntryFile::new(&format!("{number}.txt"), Zeroizing::default());
            entry.files = (0..files)
                .map(|number| file(number).expect("it is small"))
                .collect();
        });
        app.in_shell(cx, |shell, window, cx| {
            shell.begin_edit_selected_entry(window, cx);
        });
        assert_eq!(
            app.editor_is_open(cx),
            opens,
            "{fields}, {tags}, {files}, {letters}"
        );
        assert_eq!(
            app.fields(cx).custom_fields.len(),
            fields,
            "nothing is lost"
        );
    }
}
