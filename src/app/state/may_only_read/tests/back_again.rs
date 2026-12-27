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
/// is what icloud.com makes of it.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_file_that_is_back_in_icloud_syncs_at_once(cx: &mut TestAppContext) {
    use crate::sync::icloud;

    at_home!("a_file_that_is_back_in_icloud_syncs_at_once");
    for is_unlocked_without_it in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let [drive, here] = ["drive", "here"].map(|name| folder.path().join(name));
        fs::create_dir(&drive).unwrap();
        fs::create_dir(&here).unwrap();
        icloud::fake_drive::add(&drive);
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
        assert!(mac.is_up_to_date(cx), "{is_unlocked_without_it}");

        fs::remove_file(&copy).unwrap();
        mac.add("Boat", cx);
        if is_unlocked_without_it {
            mac.lock(cx);
            mac.unlock(cx);
        }
        mac.sync_now(cx);
        assert_eq!(mac.page(cx).stage, GONE, "{is_unlocked_without_it}");

        fs::write(&copy, &there).unwrap();
        mac.sync_now(cx);
        assert!(mac.is_up_to_date(cx), "{is_unlocked_without_it}");
        let there = Database::parse(&fs::read(&copy).unwrap(), key()).expect("it opens");
        assert!(titles(&there).contains("Boat"));
    }
}
