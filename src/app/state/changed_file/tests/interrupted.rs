//! Something comes in between while the last answer is on its way into the file
//! and into the cloud. Whatever that is, nobody is asked twice, and both end
//! with what was answered.

use super::icons::icon;
use super::in_the_window::{about, window};
use super::*;
use crate::app::differences::{Answered, Phase};
use crate::custom_icon::{decode, tests::png};
use crate::keepass::merge::question::{Setting, Thing};

/// What happens between the last answer and the end.
#[derive(Clone, Copy, Debug)]
enum Way {
    Nothing,
    /// Another change is just being saved, and has got this far.
    ASave(usize),
    /// The same with a push that goes after it.
    APush,
    /// Somebody changes something else, so many steps later.
    AnEdit(usize),
    /// The file is gone for a while, and somebody tries again.
    AFailedSave,
    /// The cloud is, and the timer tries again.
    AFailedPush,
}

/// A vault in which each kind of question is asked once.
struct Six {
    file: File,
}

impl Six {
    fn things(&self) -> [Thing; 6] {
        let file = &self.file;
        [
            about(file.bank),
            about(file.mail),
            about(file.papers),
            about(file.old_entry),
            Thing::Folder(file.old_folder.uuid()),
            Thing::Setting(Setting::Name),
        ]
    }

    /// What one copy says to each of them.
    fn says(&self, vault: &Database) -> [String; 6] {
        let file = &self.file;
        let folder_of = |id: EntryId| {
            let entry = vault.entry(id).expect("the entry");
            let folder = entry.parent();
            if vault.meta.recyclebin_uuid == Some(folder.id().uuid()) {
                "trash".to_string()
            } else {
                folder.name.clone()
            }
        };
        let stays = |id| match folder_of(id).as_str() {
            "trash" => "trash".to_string(),
            _ => "stays".to_string(),
        };
        let bank = vault.entry(file.bank).expect("the entry");
        let folder = vault.group(file.old_folder).expect("the folder");
        [
            bank.get_password().expect("a password").to_string(),
            folder_of(file.mail),
            stays(file.papers),
            stays(file.old_entry),
            folder.name.clone(),
            vault.meta.database_name.clone().expect("a name"),
        ]
    }
}

impl Bench {
    /// A password, a folder an entry is in, a deletion on each side, the name
    /// of a folder and that of the vault. The other side has a new picture as
    /// well.
    fn six_questions(&self, file: File, other: &File, cx: &mut TestAppContext) -> Six {
        let (moved, at) = self.state.update(cx, |state, _| {
            let document = state.document_for_test();
            let root = document.database().root().id().to_string();
            let ours = document.create_group(&root, "Ours").expect("a folder");
            let bank = file.bank.to_string();
            let changed = document.change_entry(&bank, |draft| {
                draft.password = "ours".to_string().into();
            });
            changed.expect("the entry");
            let old = file.old_entry.to_string();
            let changed = document.change_entry(&old, |draft| draft.username = "ours".into());
            changed.expect("the entry");
            let mail = file.mail.to_string();
            document.move_entry(&mail, &ours).expect("the folder");
            let papers = file.papers.to_string();
            document.delete_entry_permanent(&papers).expect("it goes");
            let entry = document.database().entry(file.mail).expect("the entry");
            let moved = entry.times.location_changed;

            let at = Times::now();
            let mut database = document.database().clone();
            name_both(&mut database, &file, "ours", at);
            let database = DecodedDatabase::new(database, document.known_icons());
            document.replace_database(database);
            (moved, at)
        });
        other.change(|theirs| {
            let mut bank = theirs.entry_mut(file.bank).expect("the entry");
            crate::keepass::archive(&mut bank);
            bank.set_protected(fields::PASSWORD, "theirs");
            bank.times.last_modification = Some(at);
            let mut mail = theirs.entry_mut(file.mail).expect("the entry");
            mail.move_to(file.old_folder).expect("the folder");
            mail.times.location_changed = moved;
            rename_user(theirs, file.papers, "theirs", at + Duration::seconds(5));
            theirs.entry_mut(file.old_entry).expect("it").remove();
            let gone = file.old_entry.uuid();
            theirs.deleted_objects.insert(gone, Some(an_hour_ago()));
            name_both(theirs, &file, "theirs", at);
            let drawn = add_entry(theirs, "Drawn");
            let mut drawn = theirs.entry_mut(drawn).expect("the entry");
            drawn.set_icon_custom_new(png(48, 48));
        });
        Six { file }
    }

    /// Nobody is asked anything until all is quiet.
    fn goes_on(&self, asked: OpenVaultId, what: &str, cx: &mut TestAppContext) {
        loop {
            let phase = self.state.read_with(cx, |state, _| {
                state.differences(asked).map(|asked| asked.phase())
            });
            assert_ne!(phase, Some(Phase::Asking), "{what}: asked again");
            if !cx.executor().tick() {
                break;
            }
        }
    }

    /// So many steps, if there are as many until all is quiet.
    fn steps(&self, count: usize, cx: &mut TestAppContext) -> bool {
        (0..count).all(|_| cx.executor().tick())
    }
}

fn name_both(database: &mut Database, file: &File, name: &str, at: NaiveDateTime) {
    let mut folder = database.group_mut(file.old_folder).expect("the folder");
    folder.name = name.to_string();
    folder.times.last_modification = Some(at);
    database.meta.database_name = Some(name.to_string());
    database.meta.database_name_changed = Some(at);
}

/// Gives back whether something was still going on when it came.
fn answers_get_through(is_cloud: bool, side: Side, way: Way, cx: &mut TestAppContext) -> bool {
    let what = format!("cloud: {is_cloud}, {side:?}, {way:?}");
    let app = window(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let extra = {
        let mut added = None;
        app.state.update(cx, |state, cx| {
            let document = state.document_for_test();
            let root = document.database().root().id().to_string();
            let draft = crate::keepass::EntryDraft {
                title: "Extra".into(),
                ..Default::default()
            };
            added = document.create_entry(&root, &draft).ok();
            state.save_async(cx);
        });
        cx.run_until_parked();
        added.expect("an entry")
    };
    let other = match is_cloud {
        true => app.connect(&file, drive.path(), cx),
        false => File {
            path: file.path.clone(),
            ..file
        },
    };
    let vault = app.vault(cx);
    let edit = |username: &str, cx: &mut TestAppContext| {
        app.state.update(cx, |state, cx| {
            let document = state.document_for_test();
            let changed = document.change_entry(&extra, |draft| draft.username = username.into());
            changed.expect("the entry");
            state.save_async(cx);
        });
    };
    let six = app.six_questions(file, &other, cx);
    let file = &six.file;
    app.save(cx);
    let things = six.things();
    app.state.read_with(cx, |state, _| {
        let asked = state.differences(vault).expect("questions").questions();
        let asked: HashSet<Thing> = asked.iter().map(|one| one.thing.clone()).collect();
        assert_eq!(asked, HashSet::from(things.clone()), "{what}");
    });

    for thing in &things[1..] {
        app.decide(thing, side, cx);
    }
    let away = |file: &File| file.path.with_extension("away");
    let mut expected = "";
    let mut is_in_between = true;
    match way {
        Way::ASave(steps) => {
            expected = "before";
            edit(expected, cx);
            is_in_between = app.steps(steps, cx);
        }
        Way::APush => {
            expected = "before";
            edit(expected, cx);
            let is_sent = |state: &AppState| state.syncs_in_flight.contains_key(&file.path);
            while !app.state.read_with(cx, |state, _| is_sent(state)) {
                assert!(cx.executor().tick(), "{what}: nothing is sent");
            }
        }
        Way::AFailedSave => fs::rename(&file.path, away(file)).expect("the file moves"),
        Way::AFailedPush => fs::rename(&other.path, away(&other)).expect("the copy moves"),
        Way::Nothing | Way::AnEdit(_) => {}
    }
    let last = app.decide(&things[0], side, cx);
    assert_eq!(last, Answered::Saves, "{what}");
    if let Way::AnEdit(steps) = way {
        is_in_between = app.steps(steps, cx);
        expected = "after";
        edit(expected, cx);
    }
    app.goes_on(vault, &what, cx);
    match way {
        Way::AFailedSave => {
            assert!(app.trouble(cx).is_some(), "{what}");
            fs::rename(away(file), &file.path).expect("the file comes back");
            let state = &app.state;
            state.update(cx, |state, cx| state.retry_differences(vault, cx));
        }
        Way::AFailedPush => {
            let status = app.sync_status(cx);
            assert!(
                matches!(status, SyncStatus::Failed(_)),
                "{what}: {status:?}"
            );
            fs::rename(away(&other), &other.path).expect("the copy comes back");
            app.state.update(cx, |state, cx| state.auto_sync_all(cx));
        }
        _ => {}
    }
    app.goes_on(vault, &what, cx);

    assert!(app.page(cx).is_none(), "{what}");
    app.is_saved(file, cx);
    let says = match side {
        Side::Local => ["ours", "Ours", "trash", "stays", "ours", "ours"],
        Side::Remote => ["theirs", "theirs", "stays", "trash", "theirs", "theirs"],
    };
    for copy in [file, &other] {
        let saved = copy.saved();
        assert_eq!(six.says(&saved), says, "{what}");
        assert!(titles(&saved).contains("Drawn"), "{what}");
        let extra = saved
            .iter_all_entries()
            .find(|it| it.get_title() == Some("Extra"));
        let user = extra.and_then(|it| it.get_username().map(str::to_string));
        assert_eq!(user.unwrap_or_default(), expected, "{what}");
    }
    if is_cloud {
        let status = app.sync_status(cx);
        assert!(
            matches!(status, SyncStatus::Synced { .. }),
            "{what}: {status:?}"
        );
    }
    let shown = app
        .state
        .update(cx, |state, _| icon(state.document_for_test(), "Drawn"));
    assert_eq!(shown, decode(&png(48, 48)), "{what}");
    app.lock(cx);
    is_in_between
}

#[gpui::test]
fn answers_get_through_whatever_happens(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "answers_get_through_whatever_happens") {
        return;
    }
    for side in [Side::Local, Side::Remote] {
        for is_cloud in [false, true] {
            let mut through = |way| answers_get_through(is_cloud, side, way, cx);
            through(Way::Nothing);
            through(Way::AFailedSave);
            if is_cloud {
                through(Way::APush);
                through(Way::AFailedPush);
            }
            for way in [Way::ASave, Way::AnEdit] {
                let steps = (0..100).take_while(|steps| through(way(*steps))).count();
                assert!((3..100).contains(&steps), "{steps} steps");
            }
        }
    }
}
