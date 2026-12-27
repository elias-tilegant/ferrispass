//! Somebody deletes the file in the cloud and takes it out of the trash again.
//! The page of the vault then says to sync once more, so that has to be enough,
//! also for a vault that never syncs by itself.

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

/// iCloud Drive goes by a bookmark. The file can come back as a new one, which
/// is what icloud.com makes of it. In the Trash it is as gone as a deleted one,
/// although the bookmark follows it there, and nothing goes there.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_file_that_is_back_in_icloud_syncs_at_once(cx: &mut TestAppContext) {
    use crate::sync::icloud;

    at_home!("a_file_that_is_back_in_icloud_syncs_at_once");
    let cases = [(false, false), (false, true), (true, false), (true, true)];
    for case @ (is_unlocked_without_it, is_in_the_trash) in cases {
        let folder = tempfile::tempdir().unwrap();
        let [drive, trash] = ["com~apple~CloudDocs", ".Trash"]
            .map(|name| folder.path().join("Mobile Documents").join(name));
        let here = folder.path().join("here");
        for folder in [&drive, &trash, &here] {
            fs::create_dir_all(folder).unwrap();
        }
        icloud::fake_drive::add(&folder.path().join("Mobile Documents"));
        let (copy, vault) = (drive.join("Haus.kdbx"), here.join("Haus.kdbx"));
        let thrown_away = trash.join("Haus.kdbx");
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
        assert!(mac.is_up_to_date(cx), "{case:?}");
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
