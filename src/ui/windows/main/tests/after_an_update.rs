//! The first start after an update from 0.9.6, on the files that it leaves.
//! They are written out here as 0.9.6 writes them. Every field was compared
//! with the types at the tag v0.9.6 that write them.

use std::path::Path;
use std::sync::Arc;

use super::*;
use crate::app::RecentEntry;
use crate::app::services::settings::SettingsStore;
use crate::app::settings::ThemeChoice;
use crate::biometric::memory::InMemoryBiometricStore;
use crate::biometric::{BiometricStore as _, EnrollmentId};
use crate::news::RUNS;
use crate::platform::secure_input;
use crate::sync::config::{self, SyncProvider};
use crate::ui::vm::main::Zone;
use crate::ui::windows::start::ComesWithTheApp;
use crate::update::fake;

const TOUCH_ID: &str = "6f1c2f0e-5a53-4a39-9d0c-0e6b5a3f7d11";

/// A window lower than the smallest one there is now, somebody's own choices,
/// and nothing of what has come since.
const SETTINGS: &str = r#"{
  "auto_lock_secs": 600,
  "clipboard_clear_secs": 45,
  "auto_update_check_enabled": false,
  "launch_cleanup_secs": 30,
  "auto_type_enabled": true,
  "auto_type_hotkey": "ctrl+shift+KeyA",
  "auto_type_sequence": "{PASSWORD}{ENTER}",
  "biometric_allow_passcode_fallback": false,
  "auto_sync_secs": null,
  "theme": "dark",
  "window": {
    "x": 40.0,
    "y": 64.5,
    "width": 1120.0,
    "height": 570.0
  },
  "confirmed_kdf_costs": []
}"#;

/// A vault with a folder that is folded in, and one that is not.
fn write_vault(path: &Path) {
    let mut database = Database::with_config(::keepass::config::DatabaseConfig {
        kdf_config: ::keepass::config::KdfConfig::Aes { rounds: 1_000 },
        ..Default::default()
    });
    let mut root = database.root_mut();
    folder(&mut root, "Private", |group| {
        group.is_expanded = false;
        folder(group, "Family", |group| {
            new("Portal").login("nora", "pw-portal").add(group);
        });
    });
    folder(&mut root, "Work", |group| {
        folder(group, "Wiki", |group| {
            new("Handbook").login("nora", "pw-handbook").add(group);
        });
    });
    let mut file = std::fs::File::create(path).expect("create the vault file");
    let key = ::keepass::DatabaseKey::new().with_password("pw");
    database.save(&mut file, key).expect("write the vault file");
}

/// Writes what 0.9.6 has left, with `vault` as the last one it had open and
/// `other` as one that syncs.
fn left_behind(vault: &Path, other: &Path) {
    let folder = config::app_support_dir().expect("the folder of the app");
    let write = |name: &str, text: String| {
        std::fs::write(folder.join(name), text).expect("write a file of 0.9.6");
    };
    let opened = "2026-12-01T09:30:00+01:00";
    write("settings.json", SETTINGS.to_string());
    let recent = serde_json::json!({ "entries": [
        { "path": vault, "last_opened_at": opened },
        { "path": other, "last_opened_at": opened },
    ]});
    write("recent.json", recent.to_string());
    let path = vault.to_str().expect("a path in UTF-8");
    let touch_id = serde_json::json!({ "vaults": {
        path: { "id": TOUCH_ID, "keyfile": null, "enrolled_at": opened },
    }});
    write("biometric.json", touch_id.to_string());
    let news = serde_json::json!({
        "info": { "version": crate::app::APP_VERSION, "notes": "- Fixes", "pub_date": null },
        "auto_shown": false,
    });
    write("pending-whats-new.json", news.to_string());

    let sync = serde_json::json!({
        "schema_version": 2,
        "provider": "SharePoint",
        "account_email": "nora@example.org",
        "site_id": "example.org,site,web",
        "drive_id": "drive",
        "item_id": "item",
        "last_etag": "\"{1},2\"",
        "local_path": other,
        "remote_url": "https://example.org/other.kdbx",
        "authenticated_at": 1_764_000_000,
        "uploaded_local_revision": "sha256:00",
    });
    let file = config::config_path_for(other).expect("the place of the settings");
    std::fs::create_dir_all(file.parent().expect("a folder")).expect("make it");
    std::fs::write(file, sync.to_string()).expect("write a file of 0.9.6");
}

#[gpui::test]
fn the_files_of_0_9_6_open_the_window_as_somebody_left_it(cx: &mut TestAppContext) {
    let test = "the_files_of_0_9_6_open_the_window_as_somebody_left_it";
    if !crate::ui::windows::panel::tests::run_in_own_home(module_path!(), test) {
        return;
    }
    let folder = tempfile::tempdir().expect("a folder for the vaults");
    // macOS leads to this folder through a link.
    let folder = folder.path().canonicalize().expect("the folder");
    let (vault, other) = (folder.join("Family.kdbx"), folder.join("Work.kdbx"));
    write_vault(&vault);
    write_vault(&other);
    left_behind(&vault, &other);
    let touch_id = InMemoryBiometricStore::available();
    let id: EnrollmentId = serde_json::from_value(TOUCH_ID.into()).expect("an id");
    touch_id.enroll(&id, "pw").expect("a password behind it");

    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    crate::autotype::hotkey::fake::reset();
    crate::platform::activation::fake::reset();
    crate::platform::status_item::fake::reset();
    let pasteboard = FakePasteboard::new(AccessBehavior::Default);
    cx.update(|cx| {
        gpui_component::init(cx);
        actions::init(cx);
        ClipboardService::install_for_test(cx, Box::new(pasteboard.clone()));
        secure_input::fake::install(cx, secure_input::fake::FakeApi::new());
    });

    // As the start of the app does it.
    let state = cx.new(|_| AppState::resumed(Arc::new(touch_id)));
    cx.update(|cx| {
        cx.set_global(ComesWithTheApp);
        crate::app::share_state_for_test(cx, state.clone());
        crate::app::show_main_window(cx);
    });
    cx.run_until_parked();

    // Not the window of the first start, and not one that is too small.
    let window = cx.update(|cx| actions::main_window(cx));
    let window = window.expect("the main window");
    // Touch ID asks by itself only in the window that is in front.
    let front = window.update(cx, |_, window, _| window.activate_window());
    front.expect("the window");
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows()), [window]);
    let bounds = window.update(cx, |_, window, _| window.bounds());
    let bounds = bounds.expect("the window");
    assert_eq!(bounds.origin, point(gpui::px(40.), gpui::px(64.5)));
    assert_eq!(bounds.size, gpui::size(gpui::px(1120.), gpui::px(600.)));

    // The choices of 0.9.6 count.
    let settings = cx.update(|cx| SettingsStore::handle(cx).read(cx).get().clone());
    assert_eq!(settings.auto_lock_secs, Some(600));
    assert_eq!(settings.clipboard_clear_secs, Some(45));
    assert_eq!(settings.auto_sync_secs, None);
    assert_eq!(settings.theme, ThemeChoice::Dark);
    assert_eq!(settings.auto_type_hotkey, "ctrl+shift+KeyA");
    assert!(settings.auto_type_enabled);
    assert!(!settings.auto_update_check_enabled);
    assert!(!settings.biometric_allow_passcode_fallback);

    // Touch ID opened the last vault, and its folders are as they were.
    let view = window
        .update(cx, |_, _, cx| {
            crate::app::with_shared_shell(cx, |shell, _| shell.main_view_for_test())
        })
        .expect("the window")
        .flatten()
        .expect("its view");
    let app = App {
        state,
        view,
        window,
        pasteboard,
    };
    assert!(app.is_open(cx), "Touch ID did not open it");
    let has_row = |cx: &mut TestAppContext, name: &str| {
        let id = app.folder_id(cx, name);
        app.view.read_with(cx, |view, _| {
            view.rows_of(Zone::Middle)
                .any(|row| row.folder() == Some(&id))
        })
    };
    assert!(has_row(cx, "Private"));
    assert!(!has_row(cx, "Family"), "it was folded in");
    assert!(has_row(cx, "Work"));
    assert!(has_row(cx, "Wiki"));

    // The news wait in the sidebar. Nothing of the old window comes up.
    assert_eq!(app.overlay(cx), Overlay::None);
    assert_eq!(app.line(cx).as_deref(), Some("New in version 1.0"));

    // The other vault is one click away and still knows its copy.
    app.state.read_with(cx, |state, _| {
        let paths = |entry: &RecentEntry| entry.path.clone();
        let recent: Vec<_> = state.recents().iter().map(paths).collect();
        assert_eq!(recent, [vault, other.clone()]);
    });
    let sync = config::load(&other).expect("the settings of the sync");
    let sync = sync.expect("they are there");
    assert_eq!(sync.provider, SyncProvider::SharePoint);
    assert_eq!(sync.last_etag, "\"{1},2\"");
    assert_eq!((sync.account_id, sync.tenant), (None, None));
}
