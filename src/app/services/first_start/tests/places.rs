//! Which file one more vault gets. The place of another vault is never a free
//! one, also if its file is gone: what is open is saved there again, and what
//! is connected is looked for there.

use super::another::{beside, make_one, some_vault};
use super::*;
use crate::app::services::join::tests::joined_before;
use crate::app::start::purpose::Way;
use crate::sync::config;

impl Bench {
    /// A vault that is unlocked, and whose file somebody has deleted.
    fn has_open(&self, vault: PathBuf, cx: &mut TestAppContext) {
        assert!(!vault.exists());
        self.state.update(cx, |state, _| {
            state.park_for_test();
            state.open_for_test(vault, some_vault());
        });
    }

    fn is_unlocked(&self, vault: &Path, cx: &mut TestAppContext) -> bool {
        self.state
            .read_with(cx, |state, _| state.is_unlocked_path(vault))
    }

    /// Why the page of the place does not lead on.
    fn refused(
        &self,
        name: &str,
        folder: Option<&Path>,
        cx: &mut TestAppContext,
    ) -> Option<CreateError> {
        self.act(cx, |service, cx| {
            service.act(cx, |flow| flow.type_name(name));
            if let Some(folder) = folder {
                service.folder_chosen(folder.to_path_buf(), cx);
            }
            service.place_done(cx);
        });
        self.flow(cx, FirstStart::failure)
    }
}

/// The window comes once more, for the same vaults.
fn once_more(app: Bench, cx: &mut TestAppContext) -> Bench {
    cx.update(end);
    let service = cx.update(|cx| {
        let settings = app.settings.clone();
        begin(&app.state, Purpose::Another(Way::New), settings, cx)
    });
    Bench { service, ..app }
}

/// A folder that is in iCloud Drive for this test.
#[cfg(target_os = "macos")]
pub(super) fn drive(name: &str) -> PathBuf {
    let drive = home().join(name);
    fs::create_dir_all(&drive).unwrap();
    crate::sync::icloud::fake_drive::add(&drive);
    drive
}

/// The shared vault has a file of its own, and its connection belongs to
/// that one.
#[gpui::test]
fn a_joined_vault_keeps_away_from_an_open_one(cx: &mut TestAppContext) {
    let _keychain = crate::sync::tokens::fake::empty();
    let _microsoft = microsoft("Steuer", 200);
    let app = beside(Way::Join, cx);
    app.has_open(file("STEUER"), cx);
    let join = with_a_shared_vault(&app, cx);
    join.update(cx, |join, cx| assert!(join.act(cx, Join::take)));
    drop(join);
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Unlock, "it asks for its own password");
    let copy = file("Steuer 2");
    assert!(copy.exists() && !file("Steuer").exists());
    assert!(config::is_on_record(&copy));
    assert!(!config::is_on_record(&file("Steuer")));
}

/// It was joined before and is unlocked, only its file is gone. That is the
/// vault, and not a second copy of it.
#[gpui::test]
fn an_open_vault_is_not_joined_twice(cx: &mut TestAppContext) {
    let _keychain = crate::sync::tokens::fake::empty();
    let _microsoft = microsoft("Einmal reicht", 200);
    let copy = joined_before("Einmal reicht");
    fs::remove_file(&copy).unwrap();
    let app = beside(Way::Join, cx);
    app.has_open(copy.clone(), cx);
    let join = with_a_shared_vault(&app, cx);
    join.update(cx, |join, cx| {
        join.act(cx, Join::take);
    });
    drop(join);
    cx.run_until_parked();
    assert!(!file("Einmal reicht").exists(), "no second copy");
    assert_eq!((app.step(cx), app.to_show(cx)), (Step::Over, Some(copy)));
}

fn joins_again(app: &Bench, cx: &mut TestAppContext) {
    let join = with_a_shared_vault(app, cx);
    join.update(cx, |join, cx| assert!(join.act(cx, Join::take)));
    drop(join);
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Unlock);
}

/// Somebody deleted its copy and joins it again. The place is still its own,
/// and nothing else of the old connection is left.
#[gpui::test]
fn a_vault_that_is_joined_again_gets_its_place_back(cx: &mut TestAppContext) {
    let _keychain = crate::sync::tokens::fake::empty();
    let _microsoft = microsoft("Wieder da", 200);
    let elsewhere = joined_before("Wieder da");
    let mut old = config::load(&elsewhere).unwrap().unwrap();
    config::delete(&elsewhere).unwrap();
    fs::remove_file(&elsewhere).unwrap();
    let copy = file("Wieder da");
    old.local_path = copy.clone();
    old.account_email = "vorher@nordhafen.example".into();
    old.tenant = Some("woanders".into());
    old.last_etag = "alt".into();
    old.uploaded_local_revision = Some("alt".into());
    old.remote_bookmark = Some("alt".into());
    config::save(&old).unwrap();

    joins_again(&beside(Way::Join, cx), cx);
    assert!(copy.exists() && !file("Wieder da 2").exists());
    let new = config::load(&copy).unwrap().unwrap();
    assert_eq!(new.account_email, "n.weiss@nordhafen.example");
    assert_eq!(new.tenant.as_deref(), Some("nordhafen.onmicrosoft.com"));
    assert_ne!(new.last_etag, "alt");
    let here = config::local_revision(&fs::read(&copy).unwrap());
    assert_eq!(new.uploaded_local_revision, Some(here));
    assert_eq!(new.remote_bookmark, None);
}

/// It was somewhere else, maybe on a disk that is only unplugged. That copy
/// keeps its connection.
#[gpui::test]
fn a_copy_that_was_somewhere_else_keeps_its_place(cx: &mut TestAppContext) {
    let _keychain = crate::sync::tokens::fake::empty();
    let _microsoft = microsoft("Auf der Platte", 200);
    let elsewhere = joined_before("Auf der Platte");
    fs::remove_file(&elsewhere).unwrap();
    joins_again(&beside(Way::Join, cx), cx);
    assert!(file("Auf der Platte").exists() && !elsewhere.exists());
    assert!(config::is_on_record(&elsewhere));
}

/// The file on this Mac of a vault in iCloud Drive.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_copy_keeps_away_from_an_open_vault(cx: &mut TestAppContext) {
    let drive = drive("Drive der Kopien");
    let app = beside(Way::New, cx);
    app.has_open(file("Haus am See"), cx);
    make_one(&app, "Haus am See", Some(&drive), cx);
    let copy = file("Haus am See 2");
    assert!(copy.exists() && !file("Haus am See").exists());
    assert!(app.is_unlocked(&copy, cx));
    app.act(cx, FirstStartService::sheet_done);
    assert_eq!(app.to_show(cx), Some(copy));
}

/// FerrisPass works with the copy, and what is saved there goes to iCloud
/// Drive again.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_vault_from_icloud_drive_keeps_its_place_there(cx: &mut TestAppContext) {
    let drive = drive("Drive mit Platz");
    let app = beside(Way::New, cx);
    make_one(&app, "Wolke drei", Some(&drive), cx);
    fs::remove_file(drive.join("Wolke drei.kdbx")).unwrap();
    let app = once_more(app, cx);
    let missing = Some(CreateError::FileMissing);
    assert!(app.is_unlocked(&file("Wolke drei"), cx));
    assert_eq!(app.refused("wolke DREI", Some(&drive), cx), missing);

    cx.update(|cx| lock_all(LockReason::Session, cx));
    assert!(!app.is_unlocked(&file("Wolke drei"), cx));
    let app = once_more(app, cx);
    assert_eq!(app.refused("Wolke drei", Some(&drive), cx), missing);
    // One that was moved there still holds its old place: macOS would take a
    // new file there for the one it looks for.
    make_one(&app, "Wolke vier", Some(&drive), cx);
    let moved = drive.join("Umgezogen.kdbx");
    fs::rename(drive.join("Wolke vier.kdbx"), &moved).unwrap();
    let app = once_more(app, cx);
    assert_eq!(app.refused("Wolke vier", Some(&drive), cx), missing);
    assert_eq!(app.refused("Wolke fünf", Some(&drive), cx), None);
}

/// macOS takes capital and small letters for the same, and an "ü" for a "u"
/// with two dots after it. A folder can have two names as well.
#[gpui::test]
fn a_name_is_taken_in_every_spelling(cx: &mut TestAppContext) {
    let app = beside(Way::New, cx);
    app.has_open(file("Gru\u{308}ne Akte"), cx);
    let taken = Some(CreateError::IsOpen);
    for name in ["Gr\u{fc}ne Akte", "GRU\u{308}NE AKTE", "gr\u{fc}ne akte"] {
        assert_eq!(app.refused(name, None, cx), taken, "{name}");
    }
    #[cfg(unix)]
    {
        let folder = home().join("Zweiter Name");
        std::os::unix::fs::symlink(home().join("FerrisPass"), &folder).unwrap();
        fs::create_dir_all(home().join("FerrisPass")).unwrap();
        assert_eq!(app.refused("Grüne Akte", Some(&folder), cx), taken);
    }
    assert_eq!(app.refused("Graue Akte", None, cx), None);
}

/// Another vault came to the place while somebody read the words. Its file can
/// be gone again before the new one is written, and the place is still not
/// free then.
#[gpui::test]
fn a_place_that_was_taken_meanwhile_is_not_used(cx: &mut TestAppContext) {
    let mut app = beside(Way::New, cx);
    for (name, is_open) in [("Kurz da", false), ("Kurz offen", true)] {
        app = once_more(app, cx);
        app.up_to_the_button(name, cx);
        let why = if is_open {
            app.has_open(file(name), cx);
            CreateError::IsOpen
        } else {
            CreateError::NameTaken
        };
        fs::create_dir_all(home().join("FerrisPass")).unwrap();
        fs::write(file(name), "another one").unwrap();
        app.act(cx, FirstStartService::check);
        fs::remove_file(file(name)).unwrap();
        cx.run_until_parked();
        assert_eq!(app.flow(cx, FirstStart::failure), Some(why), "{name}");
        assert_eq!(app.step(cx), Step::Place);
        assert!(!file(name).exists());
    }
}

/// It is locked, and its file is not there at the moment. A new vault in its
/// place would be brought together with what it is connected to.
#[gpui::test]
fn a_connected_vault_keeps_its_place(cx: &mut TestAppContext) {
    let copy = joined_before("Verbunden");
    fs::remove_file(&copy).unwrap();
    let app = beside(Way::New, cx);
    let missing = Some(CreateError::FileMissing);
    assert_eq!(app.refused("Verbunden", Some(&home()), cx), missing);
    assert_eq!(app.refused("verbunden", Some(&home()), cx), missing);
    assert_eq!(app.step(cx), Step::Place);
}
