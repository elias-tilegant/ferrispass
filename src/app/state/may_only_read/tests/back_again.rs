//! Somebody deletes the file in the cloud and takes it out of the trash again.
//! The page of the vault then says to sync once more, so that has to be enough,
//! also for a vault that never syncs by itself.
//!
//! The vault's own file on this Mac can go as well. That says nothing about the
//! one in the cloud, which stays, and the sync goes on once the file was made
//! again.

use super::*;

const GONE: SyncStage = SyncStage::Failed(SyncFailure::FileGone);

/// The file comes back with the id it had. What was saved here meanwhile goes up
/// with it.
#[gpui::test]
fn a_file_that_is_back_in_onedrive_syncs_at_once(cx: &mut TestAppContext) {
    at_home!("a_file_that_is_back_in_onedrive_syncs_at_once");
    for is_unlocked_without_it in [false, true] {
        let all = All::new(2, cx);
        let (mac, onedrive) = (&all.reader, &all.onedrive);
        onedrive.may_write.set(true);
        onedrive.is_there.set(false);
        mac.add("Boat", cx);
        if is_unlocked_without_it {
            mac.lock(cx);
            mac.unlock(cx);
        }
        mac.sync_now(cx);
        assert_eq!(mac.page(cx).stage, GONE, "{is_unlocked_without_it}");

        onedrive.is_there.set(true);
        mac.sync_now(cx);
        assert!(mac.is_up_to_date(cx), "{is_unlocked_without_it}");
        assert!(all.there(titles).contains("Boat"));
    }
}

/// A vault that syncs with a copy in iCloud Drive, both as they were yesterday.
#[cfg(target_os = "macos")]
struct ICloud {
    mac: Mac,
    copy: PathBuf,
    /// Where the copy is after somebody has thrown it away.
    thrown_away: PathBuf,
    there: Vec<u8>,
    _folder: tempfile::TempDir,
}

#[cfg(target_os = "macos")]
impl ICloud {
    fn new(cx: &mut TestAppContext) -> Self {
        use crate::sync::icloud;

        let folder = tempfile::tempdir().unwrap();
        let [drive, trash] = ["com~apple~CloudDocs", ".Trash"]
            .map(|name| folder.path().join("Mobile Documents").join(name));
        let here = folder.path().join("here");
        for folder in [&drive, &trash, &here] {
            fs::create_dir_all(folder).unwrap();
        }
        icloud::fake_drive::add(&folder.path().join("Mobile Documents"));
        let (copy, vault) = (drive.join("Haus.kdbx"), here.join("Haus.kdbx"));
        let there = made_yesterday(2);
        fs::write(&copy, &there).unwrap();
        fs::write(&vault, &there).unwrap();
        let bookmark = icloud::create_bookmark(&copy).unwrap();
        let settings = SyncConfig::new_icloud(
            vault.clone(),
            copy.clone(),
            bookmark,
            local_revision(&there),
        );
        config::save(&settings).unwrap();
        let mac = Mac {
            state: cx.new(|_| AppState::default()),
            vault,
            hurries: Cell::new(false),
        };
        mac.unlock(cx);
        mac.sync_now(cx);
        assert!(mac.is_up_to_date(cx));
        Self {
            mac,
            copy,
            thrown_away: trash.join("Haus.kdbx"),
            there,
            _folder: folder,
        }
    }
}

/// iCloud Drive goes by a bookmark. The file can come back as a new one, which
/// is what icloud.com makes of it. In the Trash it is as gone as a deleted one,
/// although the bookmark follows it there, and nothing goes there.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_file_that_is_back_in_icloud_syncs_at_once(cx: &mut TestAppContext) {
    at_home!("a_file_that_is_back_in_icloud_syncs_at_once");
    let cases = [(false, false), (false, true), (true, false), (true, true)];
    for case @ (is_unlocked_without_it, is_in_the_trash) in cases {
        let ICloud {
            mac,
            copy,
            thrown_away,
            there,
            _folder,
        } = ICloud::new(cx);
        let bookmark = || config::load(&mac.vault).unwrap().unwrap().remote_bookmark;
        let before = bookmark();

        fs::rename(&copy, &thrown_away).unwrap();
        if !is_in_the_trash {
            fs::remove_file(&thrown_away).unwrap();
        }
        mac.add("Boat", cx);
        if is_unlocked_without_it {
            mac.lock(cx);
            mac.unlock(cx);
        }
        mac.sync_now(cx);
        assert_eq!(mac.page(cx).stage, GONE, "{case:?}");
        assert!(bookmark() == before, "{case:?}: it is not for the Trash");

        if is_in_the_trash {
            assert!(fs::read(&thrown_away).unwrap() == there, "{case:?}");
            fs::rename(&thrown_away, &copy).unwrap();
        } else {
            fs::write(&copy, &there).unwrap();
        }
        mac.sync_now(cx);
        assert!(mac.is_up_to_date(cx), "{case:?}");
        let there = Database::parse(&fs::read(&copy).unwrap(), key()).expect("it opens");
        assert!(titles(&there).contains("Boat"));
    }
}

/// The titles in a file, as another program reads them.
fn titles_in(file: &Path) -> BTreeSet<String> {
    let bytes = fs::read(file).expect("the file");
    titles(&Database::parse(&bytes, key()).expect("it opens"))
}

/// The vault's own file is deleted. Nobody hears of that in OneDrive: nothing
/// goes there before the file was made again, and then it is a save like any
/// other, also if the file there has got something new meanwhile.
#[gpui::test]
fn a_vault_whose_own_file_is_made_again_goes_on_syncing(cx: &mut TestAppContext) {
    at_home!("a_vault_whose_own_file_is_made_again_goes_on_syncing");
    for others_go_on in [false, true] {
        let all = All::new(2, cx);
        let (mac, onedrive) = (&all.reader, &all.onedrive);
        onedrive.may_write.set(true);
        mac.sync_now(cx);
        assert!(mac.is_up_to_date(cx), "{others_go_on}");
        onedrive.done();

        fs::remove_file(&mac.vault).unwrap();
        mac.interval(cx);
        mac.sync_now(cx);
        mac.add("Boat", cx);
        if others_go_on {
            all.others_add("Plane");
        }
        mac.interval(cx);
        mac.sync_now(cx);
        assert!(!mac.vault.exists(), "nobody has asked for it");
        assert!(!onedrive.done().contains(&Done::Uploaded));
        assert!(all.there(titles).contains("Entry 00"));
        let settings = config::load(&mac.vault).unwrap().expect("its settings");
        assert_eq!(settings.item_id, "file");

        mac.act(cx, AppState::make_the_file_again);
        assert!(mac.is_up_to_date(cx), "{others_go_on}");
        let mut all_of_it = vec!["Boat", "Entry 00", "Entry 01"];
        if others_go_on {
            all_of_it.push("Plane");
        }
        let all_of_it: BTreeSet<_> = all_of_it.into_iter().map(str::to_owned).collect();
        assert_eq!(all.there(titles), all_of_it);
        assert_eq!(titles_in(&mac.vault), all_of_it);

        // The next unlock finds the vault connected as before.
        mac.lock(cx);
        mac.unlock(cx);
        mac.add("Sailing", cx);
        assert!(mac.is_up_to_date(cx), "{others_go_on}");
        assert!(all.there(titles).contains("Sailing"));
    }
}

/// The same with the copy in iCloud Drive. The vault's own file goes to the
/// Trash, and the copy stays where it is.
#[cfg(target_os = "macos")]
#[gpui::test]
fn the_copy_in_icloud_stays_while_the_own_file_is_gone(cx: &mut TestAppContext) {
    at_home!("the_copy_in_icloud_stays_while_the_own_file_is_gone");
    let ICloud {
        mac,
        copy,
        thrown_away,
        there,
        _folder,
    } = ICloud::new(cx);
    fs::rename(&mac.vault, &thrown_away).unwrap();
    mac.add("Boat", cx);
    mac.interval(cx);
    mac.sync_now(cx);
    assert!(fs::read(&copy).unwrap() == there, "nothing has reached it");
    assert!(!mac.vault.exists());

    mac.act(cx, AppState::make_the_file_again);
    assert!(mac.is_up_to_date(cx));
    for file in [&copy, &mac.vault] {
        assert!(titles_in(file).contains("Boat"));
        assert!(titles_in(file).contains("Entry 00"));
    }
    assert!(fs::read(&thrown_away).unwrap() == there, "the old one");
}
