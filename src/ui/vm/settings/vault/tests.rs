use chrono::{TimeZone as _, Utc};

use super::*;
use crate::app::{PasswordRefused, TouchIdAfterwards};
use crate::i18n::{Language, shown_in};
use crate::keepass::SaveTrouble;
use crate::keepass::limits::Argon2Variant;

/// Tests write every time in UTC, wherever they run.
fn at(day: u32, hour: u32, minute: u32) -> DateTime<Local> {
    let time = Utc.with_ymd_and_hms(2026, 12, day, hour, minute, 0);
    time.single().expect("a time").with_timezone(&Local)
}

fn open() -> UnlockedVault {
    UnlockedVault {
        entries: 48,
        has_password: true,
        key_file: None,
        sync: None,
        icons: VaultIcons {
            missing: 4,
            ..Default::default()
        },
        save_failed: false,
    }
}

fn sync(place: SyncProvider, stage: SyncStage) -> VaultSync {
    let account = match place {
        SyncProvider::SharePoint => "anna@example.invalid",
        SyncProvider::ICloudDrive => "",
    };
    VaultSync {
        place: Some((place, account.into())),
        stage,
        exactly: None,
        last: Some(at(23, 10, 42)),
        ahead: false,
        old_password: false,
    }
}

/// An unlocked vault that is on this Mac alone and the only one in the list.
fn private() -> Facts {
    Facts {
        path: "/Users/anna/Documents/personal.kdbx".into(),
        name: "Personal".into(),
        folder: "Documents".into(),
        file_is_there: true,
        in_icloud: false,
        icloud_is_full: false,
        other_sync: None,
        sheet_is_for_icloud: false,
        open: Some(open()),
        key_file_is_there: false,
        password_change: None,
        unsaved_behind_the_lock: false,
        drafts: 0,
        decides: false,
        stored: StoredForVault::default(),
        touch_id_is_outdated: false,
        sensor: true,
        place: None,
        in_onedrive: false,
        is_being_set_up: false,
        sign_in: SignIn::Unsaid,
        often: Some(900),
        synced_vaults: Some(0),
        any_in_sharepoint: false,
        now: at(23, 10, 45),
    }
}

/// A file can be named with signs that nobody sees, and a row without a name
/// cannot be drawn.
#[test]
fn a_file_without_a_name_that_shows_still_has_a_row() {
    for file_is_there in [true, false] {
        let mut facts = private();
        facts.path = "/Users/anna/\u{202e}\u{200b}".into();
        facts.file_is_there = file_is_there;
        for row in facts.page().rows() {
            assert!(!row.name.trim().is_empty(), "is there: {file_is_there}");
        }
    }
}

fn synced(place: SyncProvider, stage: SyncStage) -> Facts {
    let mut facts = private();
    facts.open.as_mut().expect("open").sync = Some(sync(place, stage));
    facts.stored.sync = true;
    facts.place = Some(place);
    facts.synced_vaults = Some(1);
    facts.any_in_sharepoint = place == SyncProvider::SharePoint;
    facts
}

fn sync_of(facts: &mut Facts) -> &mut VaultSync {
    let open = facts.open.as_mut().expect("it is unlocked");
    open.sync.as_mut().expect("it syncs")
}

fn cost() -> SyncQuestion {
    SyncQuestion::Cost {
        here: Some(KdfCost {
            variant: Argon2Variant::Argon2id,
            memory: 64 << 20,
            iterations: 3,
            parallelism: 4,
        }),
        there: KdfCost {
            variant: Argon2Variant::Argon2id,
            memory: 256 << 20,
            iterations: 160,
            parallelism: 4,
        },
        put_off: false,
    }
}

const PLACES: [SyncProvider; 2] = [SyncProvider::SharePoint, SyncProvider::ICloudDrive];

fn stages() -> Vec<SyncStage> {
    vec![
        SyncStage::Connecting,
        SyncStage::Running,
        SyncStage::Ready,
        SyncStage::UpToDate,
        SyncStage::SignInNeeded,
        SyncStage::Conflict,
        SyncStage::Question(cost()),
        SyncStage::Question(SyncQuestion::OtherPassword),
        SyncStage::Waiting,
        SyncStage::Failed(SyncFailure::Offline),
        SyncStage::Failed(SyncFailure::FileGone),
        SyncStage::Failed(SyncFailure::NoAccess),
        SyncStage::Failed(SyncFailure::MayNotChange),
        SyncStage::Failed(SyncFailure::NoRoom),
        SyncStage::Failed(SyncFailure::Paused),
        SyncStage::Failed(SyncFailure::CopyUnreadable),
        SyncStage::Failed(SyncFailure::CannotMerge),
        SyncStage::Failed(SyncFailure::Other),
    ]
}

/// Every row there is, from the top.
fn rows(page: &Page) -> Vec<&Row> {
    page.rows().collect()
}

fn sync_row(facts: &Facts) -> Row {
    facts.page().sync.expect("a row about the sync")
}

fn about(row: &Row) -> &str {
    row.about.as_deref().unwrap_or_default()
}

#[test]
fn a_locked_vault_has_a_way_to_unlock_it_its_sheet_its_file_and_the_end() {
    let mut facts = synced(SyncProvider::SharePoint, SyncStage::UpToDate);
    facts.open = None;
    facts.stored.touch_id = true;
    let page = facts.page();
    assert_eq!(page.state, "Locked");
    let acts: Vec<&[Act]> = rows(&page).iter().map(|row| &*row.acts).collect();
    assert_eq!(
        acts,
        [
            &[Act::Unlock][..],
            &[Act::PrintSheet],
            &[Act::ShowFile],
            &[Act::Remove]
        ]
    );
    assert!(page.often.is_none());
    assert_eq!(facts.disconnect(), None);
    assert_eq!(facts.cost(), None);
    // What goes with it is known for a locked one as well, and what stays.
    let says = facts.remove().says;
    assert!(says.contains("Touch ID is turned off and sync is disconnected"));
    assert!(says.contains("here and in SharePoint"), "{says}");
}

/// A change of the master password can end behind the lock. The page says how,
/// before and after the next unlock.
#[test]
fn how_the_change_went_is_there_behind_the_lock_too() {
    let mut facts = private();
    let touch_id = TouchIdAfterwards::TurnedOff;
    facts.password_change = Some(PasswordChange::Done { touch_id });
    let result = |facts: &Facts| {
        let page = facts.page();
        let row = page.unlock.or(page.password).expect("one of them");
        row.result.map(|result| String::from(result.text))
    };
    let said = result(&facts).expect("it says how");
    assert!(said.contains("is active now. Touch ID is off now."));
    facts.open = None;
    assert_eq!(result(&facts), Some(said));
    facts.password_change = None;
    assert_eq!(result(&facts), None);
}

#[test]
fn a_private_vault_reads_like_the_design() {
    let facts = private();
    let page = shown_in::with(Language::German, || facts.page());
    assert_eq!(page.state, "48 Einträge");
    let shown: Vec<(&str, &str, &[Act])> = rows(&page)
        .into_iter()
        .map(|row| (&*row.name, about(row), &*row.acts))
        .collect();
    assert_eq!(
        shown,
        [
            (
                "Master-Passwort",
                "Nach einer Änderung lassen sich ältere Kopien der Datei weiter mit dem bisherigen Passwort öffnen.",
                &[Act::ChangePassword][..]
            ),
            (
                "Notfallblatt",
                "Vergisst du dein Master-Passwort, kann es niemand zurücksetzen. Schreib es \
                 von Hand auf das Blatt oder einen Zettel und leg das zu deinen wichtigen \
                 Papieren.",
                &[Act::PrintSheet]
            ),
            (
                "FerrisPass gleicht diesen Tresor nicht ab",
                "Beim Abgleich liegt eine verschlüsselte Kopie in der Cloud, zum Beispiel in iCloud Drive. So hast du den Tresor auch auf deinen anderen Macs.",
                &[Act::SetUpSync]
            ),
            ("personal.kdbx", "Im Ordner Documents", &[Act::ShowFile]),
            (
                "Fehlende Website-Symbole",
                "Kommen von DuckDuckGo. Dort sieht man dann, für welche Websites du Einträge hast.",
                &[Act::GetIcons]
            ),
            (
                "Diesen Tresor nicht mehr zeigen",
                "Die Datei bleibt, wo sie ist.",
                &[Act::Remove]
            ),
        ]
    );
}

/// The file itself can be in iCloud Drive. Then macOS brings it to the other
/// Macs, and there is nothing to set up for that.
#[test]
fn a_file_in_icloud_drive_is_already_on_the_other_macs() {
    let facts = Facts {
        in_icloud: true,
        ..private()
    };
    let row = shown_in::with(Language::German, || sync_row(&facts));
    assert_eq!(row.name, "iCloud Drive gleicht diesen Tresor ab");
    assert_eq!(
        about(&row),
        "Die Datei selbst liegt dort. macOS bringt sie auf deine anderen Geräte."
    );
    assert_eq!(row.acts, [Act::HowElsewhere]);
    // One that is gone is nowhere.
    let gone = Facts {
        file_is_there: false,
        ..facts
    };
    let row = sync_row(&gone);
    assert_eq!(row.name, "FerrisPass does not sync this vault");
    assert_eq!(row.acts, []);
}

/// The file is in iCloud Drive on this Mac, and that is as far as it gets. Nothing
/// says that it is on the other Macs. What FerrisPass has not sent yet is not even
/// there, so its button stays.
#[test]
fn a_full_icloud_is_not_up_to_date() {
    let itself = Facts {
        in_icloud: true,
        ..private()
    };
    let copy = |stage| synced(SyncProvider::ICloudDrive, stage);
    let ahead = |stage| {
        let mut facts = copy(stage);
        sync_of(&mut facts).ahead = true;
        facts
    };
    let acts = &[Act::Disconnect, Act::SyncNow][..];
    let is_here = " Deine letzten Änderungen liegen nur auf diesem Mac.";
    for (mut facts, acts, more) in [
        (itself, &[][..], ""),
        (copy(SyncStage::UpToDate), acts, ""),
        (copy(SyncStage::Ready), acts, ""),
        (ahead(SyncStage::UpToDate), acts, is_here),
        (ahead(SyncStage::Ready), acts, is_here),
    ] {
        facts.icloud_is_full = true;
        let row = shown_in::with(Language::German, || sync_row(&facts));
        assert_eq!(
            (&*row.name, row.sign),
            ("Nicht abgeglichen", Sign::Attention)
        );
        let full = "In iCloud ist kein Platz mehr, darum kommt der Tresor nicht auf deine \
                    anderen Geräte. Schaff dort Platz, dann lädt macOS ihn hoch.";
        assert_eq!(about(&row), format!("{full}{more}"));
        assert_eq!(row.acts, acts);
        let often = facts.page().often.and_then(|often| often.about);
        assert!(!often.is_some_and(|about| about.contains("right away")));
    }
    // What FerrisPass has to say itself comes first.
    let mut facts = copy(SyncStage::Failed(SyncFailure::FileGone));
    let before = sync_row(&facts);
    facts.icloud_is_full = true;
    assert_eq!(sync_row(&facts), before);
}

/// macOS is asked about the file it has: the vault itself, or its copy.
#[gpui::test]
fn a_full_icloud_is_asked_about_the_file_that_is_there(cx: &mut gpui::TestAppContext) {
    use crate::sync::config::{self, SyncConfig};
    use crate::ui::windows::panel::tests::run_in_own_home;
    let name = "a_full_icloud_is_asked_about_the_file_that_is_there";
    if !run_in_own_home(module_path!(), name) {
        return;
    }
    cx.update(crate::app::services::settings::keep_in_memory);
    let folder = tempfile::tempdir().expect("a folder");
    let at = |path: &str| folder.path().join(path);
    std::fs::create_dir(at("drive")).expect("a folder");
    for file in ["drive/itself", "drive/copy", "synced", "library", "alone"] {
        std::fs::write(at(file), "").expect("a file");
    }
    icloud::fake_drive::add(&at("drive"));
    let mut settings = SyncConfig::new_icloud(
        at("synced"),
        at("drive/copy"),
        "not a bookmark".into(),
        "etag".into(),
    );
    config::save(&settings).expect("they are written");
    (settings.local_path, settings.provider) = (at("library"), SyncProvider::SharePoint);
    config::save(&settings).expect("they are written");
    let state = cx.update(|cx| gpui::AppContext::new(cx, |_| AppState::default()));
    let full = |cx: &mut gpui::TestAppContext| {
        ["drive/itself", "synced", "library", "alone"]
            .map(|vault| cx.update(|cx| Facts::read(&at(vault), &state, cx).icloud_is_full))
    };
    assert_eq!(full(cx), [false; 4]);
    icloud::fake_drive::fills_up();
    assert_eq!(full(cx), [true, true, false, false]);
}

/// The same with Dropbox and the like. FerrisPass is no second one beside it.
#[test]
fn a_file_that_another_program_syncs_has_nothing_to_set_up() {
    let row = |who| {
        let facts = Facts {
            other_sync: Some(who),
            ..private()
        };
        shown_in::with(Language::German, || sync_row(&facts))
    };
    let known = row(OtherSync::Of("Dropbox"));
    assert_eq!(known.name, "Dropbox gleicht diesen Tresor ab");
    let unknown = row(OtherSync::Unknown);
    assert_eq!(
        unknown.name,
        "Ein anderes Programm gleicht diesen Tresor ab"
    );
    for row in [known, unknown] {
        assert_eq!(row.acts, []);
        assert!(about(&row).ends_with("Hier musst du nichts einrichten."));
    }
    // FerrisPass syncs it all the same, and somebody can end that.
    let mut facts = synced(SyncProvider::SharePoint, SyncStage::UpToDate);
    facts.other_sync = Some(OtherSync::Unknown);
    assert_eq!(sync_row(&facts).acts, [Act::Disconnect, Act::SyncNow]);
}

/// The window for it can lie behind this one.
#[test]
fn a_vault_that_is_being_set_up_leads_to_its_window() {
    let facts = Facts {
        is_being_set_up: true,
        ..private()
    };
    let row = shown_in::with(Language::German, || sync_row(&facts));
    assert_eq!(row.name, "Wird gerade eingerichtet");
    assert_eq!(about(&row), "Noch gleicht FerrisPass nichts ab.");
    assert_eq!(row.acts, [Act::ShowTheWindow]);
    // Once it syncs, the row says how.
    let mut facts = synced(SyncProvider::ICloudDrive, SyncStage::UpToDate);
    facts.is_being_set_up = true;
    assert_eq!(sync_row(&facts).acts, [Act::Disconnect, Act::SyncNow]);
}

/// The steps for another Mac begin with a copy that opens with what opens the
/// vault here.
#[test]
fn another_mac_gets_to_a_vault_that_has_a_copy() {
    let row = |facts: &Facts| shown_in::with(Language::German, || facts.page().elsewhere);
    for place in PLACES {
        let shown = row(&synced(place, SyncStage::UpToDate)).expect("a row");
        assert_eq!(shown.name, "Auf einem anderen Mac öffnen");
        assert_eq!(shown.acts, [Act::HowElsewhere]);
        for stage in [
            SyncStage::Connecting,
            SyncStage::Failed(SyncFailure::FileGone),
            SyncStage::Question(SyncQuestion::OtherPassword),
        ] {
            assert_eq!(row(&synced(place, stage)), None, "{stage:?}");
        }
    }
    assert_eq!(row(&private()), None);
}

/// Whoever has it in their own OneDrive never reads of SharePoint.
#[test]
fn a_vault_in_onedrive_says_onedrive() {
    for stage in stages() {
        let mut facts = synced(SyncProvider::SharePoint, stage);
        facts.in_onedrive = true;
        for often in [Some(900), None] {
            facts.often = often;
            for language in [Language::German, Language::English] {
                let words = shown_in::with(language, || all_words(&facts, &facts.page()));
                let odd = words.iter().any(|words| words.contains("SharePoint"));
                assert!(!odd, "{stage:?} {often:?} {language:?}");
            }
        }
    }
}

#[test]
fn touch_id_is_promised_only_to_a_vault_that_uses_it() {
    let mut facts = private();
    let said = |facts: &Facts| about(&facts.page().password.expect("a row")).to_owned();
    assert!(!said(&facts).contains("Touch ID"));
    facts.stored.touch_id = true;
    assert!(said(&facts).ends_with("Touch ID keeps working after a change."));
    facts.touch_id_is_outdated = true;
    assert!(said(&facts).ends_with("Turn Touch ID off and on again."));
    // A vault that opens with its key file alone has no password to change.
    facts.open.as_mut().unwrap().has_password = false;
    assert_eq!(facts.page().password, None);
}

/// The first start sends people here for it. It needs nothing out of the vault,
/// and there is none that would lead to nothing.
#[test]
fn the_emergency_sheet_is_there_for_a_locked_vault_too() {
    let mut facts = private();
    let said = |facts: &Facts| facts.page().sheet.map(|row| about(&row).to_owned());
    let why = said(&facts).expect("a row");
    assert!(
        why.ends_with("keep it with your important papers."),
        "{why}"
    );
    facts.open = None;
    assert_eq!(said(&facts), Some(why.clone()));

    // In iCloud Drive the Apple Account is on it as well.
    facts.sheet_is_for_icloud = true;
    let with_apple = said(&facts).expect("a row");
    assert!(with_apple.contains("Apple Account"), "{with_apple}");
    facts.sheet_is_for_icloud = false;

    facts.open = private().open;
    facts.open.as_mut().unwrap().key_file = Some("/keys/personal.keyx".into());
    let key_file = "The sheet says nothing about the key file.";
    assert_eq!(said(&facts), Some(format!("{why} {key_file}")));
    facts.open.as_mut().unwrap().has_password = false;
    assert_eq!(said(&facts), None, "there is no password to write on it");

    let mut gone = private();
    gone.file_is_there = false;
    assert_eq!(said(&gone), None, "it would lead to nothing");
    gone.place = Some(SyncProvider::ICloudDrive);
    assert!(said(&gone).is_some(), "it leads to the one in the cloud");
}

#[test]
fn a_key_file_is_shown_where_it_was_and_only_if_it_still_is() {
    let mut facts = private();
    assert_eq!(facts.page().key_file, None);
    facts.open.as_mut().unwrap().key_file = Some("/keys/personal.keyx".into());
    facts.key_file_is_there = true;
    let row = facts.page().key_file.expect("a row");
    assert_eq!(row.name, "Key file");
    assert_eq!(row.file, Some("personal.keyx".into()));
    assert_eq!(row.acts, [Act::ShowKeyFile]);
    assert!(about(&row).contains("not even with the password"));
    facts.open.as_mut().unwrap().has_password = false;
    let alone = facts.page().key_file.expect("a row");
    assert!(!about(&alone).contains("password"), "{alone:?}");
    facts.key_file_is_there = false;
    let gone = facts.page().key_file.expect("a row");
    assert_eq!((&*gone.acts, gone.sign), (&[][..], Sign::Attention));
    assert!(about(&gone).contains("FerrisPass also locks by itself"));
}

#[test]
fn a_file_that_is_gone_is_not_shown_in_finder() {
    let mut facts = private();
    facts.file_is_there = false;
    let row = facts.page().file;
    assert_eq!(row.acts, []);
    assert_eq!(about(&row), "The file or its folder is gone.");
}

/// Whatever the sync is doing, it can be ended, and it offers what helps in
/// that state and nothing else.
#[test]
fn each_state_of_the_sync_has_the_button_that_helps() {
    use SyncProvider::SharePoint;
    let helps = |stage| match stage {
        SyncStage::Connecting | SyncStage::Running => None,
        SyncStage::Failed(SyncFailure::Paused) => None,
        SyncStage::Waiting => None,
        SyncStage::SignInNeeded => Some(Act::SignIn),
        SyncStage::Conflict => Some(Act::LookAtVersions),
        SyncStage::Question(SyncQuestion::Cost { .. }) => Some(Act::LookAtCost),
        _ => Some(Act::SyncNow),
    };
    for stage in stages() {
        let row = sync_row(&synced(SharePoint, stage));
        let expected: Vec<Act> = [Act::Disconnect].into_iter().chain(helps(stage)).collect();
        assert_eq!(row.acts, expected, "{stage:?}");
        let sign = match stage {
            SyncStage::UpToDate => Sign::Good,
            SyncStage::Conflict | SyncStage::Question(SyncQuestion::Cost { .. }) => Sign::Decision,
            SyncStage::SignInNeeded | SyncStage::Question(SyncQuestion::OtherPassword) => {
                Sign::Attention
            }
            // Nobody has to do anything about them.
            SyncStage::Failed(SyncFailure::Offline | SyncFailure::Paused) => Sign::None,
            SyncStage::Failed(_) => Sign::Attention,
            _ => Sign::None,
        };
        assert_eq!(row.sign, sign, "{stage:?}");
    }
}

#[test]
fn the_state_of_the_sync_reads_like_the_design() {
    use SyncProvider::{ICloudDrive, SharePoint};
    let shown = |place, stage| {
        let facts = synced(place, stage);
        let row = shown_in::with(Language::German, || sync_row(&facts));
        (row.name.to_string(), about(&row).to_owned())
    };
    let cases = [
        (
            SharePoint,
            SyncStage::UpToDate,
            "Aktuell, 10:42",
            "Mit SharePoint, angemeldet als anna@example.invalid.",
        ),
        (
            ICloudDrive,
            SyncStage::UpToDate,
            "Aktuell, 10:42",
            "Mit iCloud Drive. macOS bringt ihn auf deine anderen Geräte.",
        ),
        (
            SharePoint,
            SyncStage::Running,
            "Abgleich läuft …",
            "Zuletzt abgeglichen: heute, 10:42.",
        ),
        (
            SharePoint,
            SyncStage::Failed(SyncFailure::Offline),
            "Offline",
            "Zuletzt abgeglichen: heute, 10:42.",
        ),
        (
            SharePoint,
            SyncStage::Waiting,
            "Abgleich beim Sichern",
            "Steht im Hauptfenster links „Unterschiede“, entscheide erst dort.",
        ),
        (
            SharePoint,
            SyncStage::SignInNeeded,
            "Anmeldung nötig",
            "Zuletzt abgeglichen: heute, 10:42.",
        ),
        (
            SharePoint,
            SyncStage::Question(cost()),
            "Entscheidung nötig",
            "Die Kopie in SharePoint braucht zum Entsperren jetzt länger.",
        ),
        (
            ICloudDrive,
            SyncStage::Failed(SyncFailure::FileGone),
            "Nicht abgeglichen",
            "Die Datei liegt nicht mehr in iCloud Drive. Dein Tresor ist noch auf diesem Mac. \
             Wenn die Datei wieder da ist, versuch es noch einmal. \
             Sonst trenne den Abgleich und richte ihn neu ein.",
        ),
        (
            SharePoint,
            SyncStage::Failed(SyncFailure::NoAccess),
            "Nicht abgeglichen",
            "anna@example.invalid kommt an die Datei in SharePoint nicht heran. \
             Wenn die Datei jemand anderem gehört, bitte diese Person um Zugriff. \
             Versuch es danach noch einmal.",
        ),
        (
            SharePoint,
            SyncStage::Failed(SyncFailure::MayNotChange),
            "Nicht abgeglichen",
            "anna@example.invalid darf die Datei in SharePoint nicht ändern. \
             Was andere ändern, kommt weiter an. Deine Änderungen bleiben auf diesem \
             Mac, bis du die Datei bearbeiten darfst.",
        ),
        (
            SharePoint,
            SyncStage::Failed(SyncFailure::NoRoom),
            "Nicht abgeglichen",
            "SharePoint ist voll. Schaff dort Platz, leere zum Beispiel den Papierkorb, \
             und versuch es dann noch einmal.",
        ),
        (
            SharePoint,
            SyncStage::Failed(SyncFailure::Paused),
            "Nicht abgeglichen",
            "SharePoint bittet um eine Pause. Dein Tresor ist auf diesem Mac gesichert. \
             FerrisPass versucht es von selbst wieder.",
        ),
        (
            SharePoint,
            SyncStage::Failed(SyncFailure::CopyUnreadable),
            "Nicht abgeglichen",
            "FerrisPass kann die Kopie in SharePoint nicht lesen. Dein Tresor auf diesem Mac \
             ist davon nicht betroffen. SharePoint hebt meist frühere Versionen einer Datei \
             auf. Stell dort eine wieder her, die noch ging, und starte dann den Abgleich noch einmal.",
        ),
        (
            ICloudDrive,
            SyncStage::Failed(SyncFailure::CopyUnreadable),
            "Nicht abgeglichen",
            "FerrisPass kann die Kopie in iCloud Drive nicht lesen. Dein Tresor auf diesem Mac \
             ist davon nicht betroffen. Wenn die Kopie wieder in Ordnung ist, versuch es noch \
             einmal. Sonst trenne den Abgleich und richte ihn mit einer zweiten Kopie neu ein. \
             Diese hier bleibt, wie sie ist.",
        ),
        (
            SharePoint,
            SyncStage::Failed(SyncFailure::CannotMerge),
            "Nicht abgeglichen",
            "Dein Tresor und die Kopie in SharePoint lassen sich nicht zusammenführen. \
             Vielleicht liegt dort jetzt ein anderer. Sobald dort wieder die richtige Datei \
             liegt, versuch es noch einmal. Wenn du nichts davon weißt, frag die Person, mit \
             der du den Tresor teilst. Wenn du ihn mit niemandem teilst, trenne den Abgleich.",
        ),
    ];
    for (place, stage, name, about) in cases {
        assert_eq!(shown(place, stage), (name.into(), about.into()));
    }
}

/// Whoever reads that the file is gone from the cloud hears that the vault is
/// not, and can sync again once the file is back. If the one on this Mac is gone
/// as well, there is nothing to sync.
#[test]
fn a_copy_that_is_gone_is_not_the_vault() {
    let said = |file_is_there| {
        let stage = SyncStage::Failed(SyncFailure::FileGone);
        let mut facts = synced(SyncProvider::SharePoint, stage);
        facts.file_is_there = file_is_there;
        let row = sync_row(&facts);
        (about(&row).to_owned(), row.acts)
    };
    let gone = "The file is no longer in SharePoint.";
    let then = "Your vault is still on this Mac. If the file is back, sync again. \
                Otherwise disconnect, then set sync up again.";
    let both = vec![Act::Disconnect, Act::SyncNow];
    assert_eq!(said(true), (format!("{gone} {then}"), both));
    assert_eq!(said(false), (gone.into(), vec![Act::Disconnect]));
}

/// "They then only arrive when you save or sync yourself" is no promise for a sync
/// that cannot work.
#[test]
fn nothing_arrives_by_hand_while_the_sync_is_refused() {
    let promised = |stage| {
        let mut facts = synced(SyncProvider::SharePoint, stage);
        facts.often = None;
        let often = facts.page().often.expect("a row").about;
        often.is_some_and(|about| about.contains("sync yourself"))
    };
    assert!(promised(SyncStage::UpToDate));
    // Only the way there is shut. What others change comes in after a save as well.
    let may_not_change = SyncStage::Failed(SyncFailure::MayNotChange);
    assert!(promised(may_not_change));
    for why in [
        SyncFailure::FileGone,
        SyncFailure::NoAccess,
        SyncFailure::NoRoom,
        SyncFailure::CopyUnreadable,
        SyncFailure::CannotMerge,
    ] {
        assert!(!promised(SyncStage::Failed(why)), "{why:?}");
    }
}

/// Nobody has to do anything for a sync that goes on by itself. If it does not,
/// the row says so and has the button for it. It never says that the vault is
/// saved while that is not so.
#[test]
fn a_pause_says_who_goes_on_and_what_is_saved() {
    let paused = SyncStage::Failed(SyncFailure::Paused);
    for (often, then, acts) in [
        (
            Some(900),
            "FerrisPass tries again by itself.",
            &[Act::Disconnect][..],
        ),
        (None, "Sync again later.", &[Act::Disconnect, Act::SyncNow]),
    ] {
        for (save_failed, file_is_there) in [(false, true), (true, true), (false, false)] {
            let mut facts = synced(SyncProvider::SharePoint, paused);
            facts.often = often;
            facts.file_is_there = file_is_there;
            facts.open.as_mut().expect("unlocked").save_failed = save_failed;
            let row = sync_row(&facts);
            let saved = match !save_failed && file_is_there {
                true => "Your vault is saved on this Mac. ",
                false => "",
            };
            let said = format!("SharePoint is asking for a pause. {saved}{then}");
            assert_eq!(about(&row), said);
            assert_eq!((row.sign, &*row.acts), (Sign::None, acts));
        }
    }
}

/// OneDrive and SharePoint have earlier versions of a file. iCloud Drive has none
/// to promise, and a second copy needs the file on this Mac.
#[test]
fn what_helps_an_unreadable_copy_depends_on_the_place() {
    let unreadable = SyncStage::Failed(SyncFailure::CopyUnreadable);
    let said = |place, change: fn(&mut Facts)| {
        let mut facts = synced(place, unreadable);
        change(&mut facts);
        about(&sync_row(&facts)).to_owned()
    };
    let onedrive = said(SyncProvider::SharePoint, |facts| facts.in_onedrive = true);
    assert!(onedrive.contains("OneDrive usually keeps earlier versions"));
    let icloud = said(SyncProvider::ICloudDrive, |_| ());
    assert!(!icloud.contains("versions") && icloud.contains("a second copy"));
    let nothing_here = said(SyncProvider::ICloudDrive, |facts| {
        facts.file_is_there = false
    });
    assert_eq!(
        nothing_here,
        "FerrisPass cannot read the copy in iCloud Drive."
    );
}

/// Somebody else can put the copy right, and a sync that is only started by hand
/// does not notice. The row never says that a vault is well which is not saved.
#[test]
fn a_copy_that_was_put_right_needs_another_try() {
    for why in [SyncFailure::CopyUnreadable, SyncFailure::CannotMerge] {
        for place in [SyncProvider::SharePoint, SyncProvider::ICloudDrive] {
            let facts = synced(place, SyncStage::Failed(why));
            let acts = [Act::Disconnect, Act::SyncNow];
            assert_eq!(*sync_row(&facts).acts, acts, "{why:?} {place:?}");
        }
    }
    for (save_failed, file_is_there) in [(false, true), (true, true), (false, false)] {
        let unreadable = SyncStage::Failed(SyncFailure::CopyUnreadable);
        let mut facts = synced(SyncProvider::SharePoint, unreadable);
        facts.file_is_there = file_is_there;
        facts.open.as_mut().expect("unlocked").save_failed = save_failed;
        let is_well = about(&sync_row(&facts)).contains("is not affected");
        assert_eq!(is_well, !save_failed && file_is_there);
    }
}

/// Nobody is sent to a copy that does not open or is another vault, and the next
/// sync brings no new password there.
#[test]
fn nobody_is_sent_to_a_copy_that_is_none() {
    for (why, is_one) in [
        (SyncFailure::Paused, true),
        (SyncFailure::Other, true),
        (SyncFailure::CopyUnreadable, false),
        (SyncFailure::CannotMerge, false),
    ] {
        let facts = synced(SyncProvider::SharePoint, SyncStage::Failed(why));
        assert_eq!(facts.page().elsewhere.is_some(), is_one, "{why:?}");
        assert_eq!(facts.new_password_elsewhere().is_some(), is_one, "{why:?}");
    }
}

/// The error comes last, in quotation marks, after what is said in plain words.
#[test]
fn an_error_without_a_name_is_quoted() {
    let mut facts = synced(
        SyncProvider::SharePoint,
        SyncStage::Failed(SyncFailure::Other),
    );
    let sync = sync_of(&mut facts);
    sync.exactly = Some("graph returned HTTP 500".into());
    sync.ahead = true;
    let row = sync_row(&facts);
    let (plain, quoted) = about(&row)
        .split_once("The exact error: ")
        .expect("a quote");
    assert!(plain.starts_with("The last attempt did not work."));
    assert!(
        plain.trim_end().ends_with("are on this Mac only."),
        "{plain}"
    );
    assert_eq!(quoted, "“graph returned HTTP 500”");
}

/// The question about two versions has one name everywhere. The one about the
/// cost is another.
#[test]
fn two_versions_are_chosen_and_the_cost_is_reviewed() {
    let buttons = [Act::LookAtVersions, Act::LookAtCost].map(Act::label);
    assert_eq!(buttons, ["Choose…", "Review…"]);
}

/// The time of the last sync counts from the start of the app, and before the
/// first one there is none. Yesterday's time does not pass for today's, and
/// what has been saved since is not up to date.
#[test]
fn up_to_date_is_only_what_is() {
    let shown = |last, ahead| {
        let mut facts = synced(SyncProvider::SharePoint, SyncStage::UpToDate);
        sync_of(&mut facts).last = last;
        sync_of(&mut facts).ahead = ahead;
        let row = shown_in::with(Language::German, || sync_row(&facts));
        (row.name.to_string(), row.sign)
    };
    let today = Some(at(23, 10, 42));
    assert_eq!(shown(today, false), ("Aktuell, 10:42".into(), Sign::Good));
    assert_eq!(shown(None, false), ("Aktuell".into(), Sign::Good));
    let yesterday = Some(at(22, 11, 5));
    let name = "Zuletzt gestern, 11:05";
    assert_eq!(shown(yesterday, false), (name.into(), Sign::None));
    // Tests write a date like this in every language.
    let name = "Zuletzt 2026-12-03, 11:05";
    assert_eq!(shown(Some(at(3, 11, 5)), false), (name.into(), Sign::None));
    let name = "Noch nicht alles abgeglichen";
    assert_eq!(shown(today, true), (name.into(), Sign::None));
}

/// What the copy did not open with depends on what opens the vault here, and
/// there is something to do for everybody.
#[test]
fn a_copy_that_does_not_open_says_what_helps() {
    let said = |has_password, key_file: Option<&str>| {
        let stage = SyncStage::Question(SyncQuestion::OtherPassword);
        let mut facts = synced(SyncProvider::SharePoint, stage);
        let open = facts.open.as_mut().unwrap();
        open.has_password = has_password;
        open.key_file = key_file.map(PathBuf::from);
        shown_in::with(Language::German, || about(&sync_row(&facts)).to_owned())
    };
    assert_eq!(
        said(true, None),
        "Dein Master-Passwort passt nicht zur Kopie in SharePoint. \
         Hast du das Passwort auf einem anderen Gerät geändert, ändere es hier auf dasselbe. \
         Wenn du nichts davon weißt, frag die Person, mit der du den Tresor teilst. \
         Wenn du ihn mit niemandem teilst, trenne den Abgleich."
    );
    assert!(said(true, Some("/keys/a.keyx")).contains("Passwort und deiner Schlüsseldatei geht"));
    assert_eq!(
        said(false, Some("/keys/a.keyx")),
        "Mit deiner Schlüsseldatei geht die Kopie in SharePoint nicht auf. \
         Wenn du auf einem anderen Gerät geändert hast, womit der Tresor entsperrt wird, \
         mach das dort rückgängig und starte den Abgleich noch einmal. \
         Sonst frag die Person, mit der du den Tresor teilst. \
         Wenn du ihn mit niemandem teilst, trenne den Abgleich."
    );
}

/// Settings of a sync that cannot be read name no place, no page falls over
/// that, and nothing but a new sync helps.
#[test]
fn a_sync_nobody_can_read_can_still_be_ended() {
    for stage in stages() {
        let mut facts = synced(SyncProvider::SharePoint, stage);
        sync_of(&mut facts).place = None;
        facts.place = None;
        let row = sync_row(&facts);
        assert_eq!(row.acts, [Act::Disconnect]);
        // Somebody else may only have them right now.
        let is_said = about(&row).contains("cannot be read");
        assert_eq!(is_said, stage != SyncStage::Connecting, "{row:?}");
        assert_eq!(facts.page().often, None);
        assert_eq!(facts.cost(), None);
        let question = facts.disconnect().expect("it asks");
        assert_eq!(
            question.says,
            "The file stays where it is. FerrisPass no longer syncs this vault."
        );
    }
}

#[test]
fn how_often_says_what_follows_from_it() {
    use SyncProvider::{ICloudDrive, SharePoint};
    let shown = |facts: &Facts| shown_in::with(Language::German, || facts.page().often.unwrap());
    let about = |facts: &Facts| shown(facts).about.unwrap_or_default().to_string();
    let mut facts = synced(ICloudDrive, SyncStage::UpToDate);
    let often = shown(&facts);
    assert_eq!(often.name, "Änderungen anderer Geräte holen");
    assert_eq!(
        about(&facts),
        "Was du hier sicherst, geht sofort zu iCloud Drive."
    );
    let names: Vec<&str> = often.choices.iter().map(|it| &*it.name).collect();
    assert_eq!(
        names,
        [
            "alle 5 Minuten",
            "alle 15 Minuten",
            "alle 30 Minuten",
            "nie"
        ]
    );
    let current = |often: &Often| -> Vec<Option<u64>> {
        let current = often.choices.iter().filter(|it| it.current);
        current.map(|it| it.seconds).collect()
    };
    assert_eq!(current(&often), [Some(900)]);

    // Never: they come only by hand, and where Microsoft is in it, its
    // sign-in runs out sooner.
    facts.often = None;
    assert_eq!(current(&shown(&facts)), [None]);
    let by_hand = "Dann kommen sie erst, wenn du sicherst oder selbst abgleichst.";
    let microsoft = "Bei Microsoft musst du dich dann öfter neu anmelden.";
    assert_eq!(about(&facts), by_hand);
    let mut facts = synced(SharePoint, SyncStage::UpToDate);
    facts.often = None;
    assert_eq!(about(&facts), format!("{by_hand} {microsoft}"));

    // It is one setting for all of them, which a single one need not know. If
    // nobody can count them, it says so rather than hiding it, and SharePoint
    // is still in it.
    let all = "Gilt für alle Tresore.";
    for (synced_vaults, any_in_sharepoint) in [(Some(2), true), (None, false)] {
        facts.synced_vaults = synced_vaults;
        facts.any_in_sharepoint = any_in_sharepoint;
        assert_eq!(about(&facts), format!("{by_hand} {all} {microsoft}"));
    }

    // One set by hand stays a choice, in its place and under its own name.
    for (seconds, name) in [(600, "alle 10 Minuten"), (330, "alle 330 Sekunden")] {
        facts.often = Some(seconds);
        let often = shown(&facts);
        assert_eq!(often.choices[1].name, name);
        assert_eq!(current(&often), [Some(seconds)]);
    }
    // Without a sync there is nothing to get.
    assert_eq!(private().page().often, None);
}

#[test]
fn disconnecting_says_what_stays_and_what_becomes_of_the_sign_in() {
    use SyncProvider::{ICloudDrive, SharePoint};
    let asks = |facts: &Facts| {
        shown_in::with(Language::German, || {
            facts.disconnect().unwrap().says.to_string()
        })
    };
    let ends = "Danach gleicht FerrisPass diesen Tresor nicht mehr ab.";
    let mut facts = synced(ICloudDrive, SyncStage::UpToDate);
    let stays = "Die Datei bleibt, hier und in iCloud Drive.";
    assert_eq!(asks(&facts), format!("{stays} {ends}"));
    facts.file_is_there = false;
    let stays = "Die Kopie bleibt in iCloud Drive.";
    assert_eq!(asks(&facts), format!("{stays} {ends}"));
    let gone = SyncStage::Failed(SyncFailure::FileGone);
    sync_of(&mut facts).stage = gone;
    assert_eq!(asks(&facts), ends);
    facts.file_is_there = true;
    let stays = "Die Datei bleibt, wo sie ist.";
    assert_eq!(asks(&facts), format!("{stays} {ends}"));

    let mut facts = synced(SharePoint, SyncStage::UpToDate);
    let before = format!("Die Datei bleibt, hier und in SharePoint. {ends}");
    assert_eq!(asks(&facts), before);
    let three = vec!["Hafen".into(), "Lager".into(), "Werft".into()];
    for (sign_in, says) in [
        (
            SignIn::Deleted,
            "Die Anmeldung bei Microsoft wird auf diesem Mac gelöscht.",
        ),
        (
            SignIn::NeededBy(vec!["Hafen".into()]),
            "Weil Hafen sie noch braucht, bleibt die Anmeldung bei Microsoft.",
        ),
        (
            SignIn::NeededBy(three),
            "Weil Hafen, Lager und Werft sie noch brauchen, bleibt die Anmeldung bei Microsoft.",
        ),
    ] {
        facts.sign_in = sign_in;
        assert_eq!(asks(&facts), format!("{before} {says}"));
    }
    assert_eq!(private().disconnect(), None);
}

#[test]
fn removing_names_what_goes_and_what_stays() {
    let asks = |touch_id, sync| {
        let facts = Facts {
            stored: StoredForVault {
                touch_id,
                sync,
                hidden_notices: false,
            },
            ..private()
        };
        facts.remove().says
    };
    let stays = "The file stays where it is.";
    assert_eq!(asks(false, false), stays);
    assert_eq!(
        asks(true, false),
        format!("{stays} Touch ID is turned off for this vault.")
    );
    assert_eq!(
        asks(false, true),
        format!("{stays} Sync for this vault is disconnected.")
    );
    assert_eq!(
        asks(true, true),
        format!("{stays} Touch ID is turned off and sync is disconnected for this vault.")
    );
    let hides = Facts {
        stored: StoredForVault {
            hidden_notices: true,
            ..StoredForVault::default()
        },
        ..private()
    };
    let forgets = "FerrisPass also forgets which security notices you have hidden on this Mac.";
    assert_eq!(hides.remove().says, format!("{stays} {forgets}"));

    // A synced one, locked: the copy stays, and the sign-in goes along.
    let mut facts = synced(SyncProvider::SharePoint, SyncStage::UpToDate);
    facts.open = None;
    facts.sign_in = SignIn::Deleted;
    assert_eq!(
        facts.remove().says,
        "The file stays, here and in SharePoint. Sync for this vault is disconnected. \
         The sign-in to Microsoft is deleted on this Mac."
    );
    let nothing = Facts {
        file_is_there: false,
        ..private()
    };
    assert_eq!(nothing.remove().says, "It is only removed from the list.");
    assert_eq!(nothing.page().end.about, None);
}

/// An entry that waits behind the lock with what somebody typed goes with the
/// vault. That is the first thing they read.
#[test]
fn removing_says_that_an_entry_is_lost() {
    for (drafts, english, german) in [
        (
            1,
            "The unsaved changes to an entry in this vault are lost. The file stays",
            "Die ungesicherten Änderungen an einem Eintrag in diesem Tresor gehen verloren. Die Datei",
        ),
        (
            2,
            "The unsaved changes to 2 entries in this vault are lost. The file stays",
            "Die ungesicherten Änderungen an 2 Einträgen in diesem Tresor gehen verloren. Die Datei",
        ),
    ] {
        let facts = Facts {
            drafts,
            ..private()
        };
        assert!(facts.remove().says.starts_with(english));
        shown_in::with(Language::German, || {
            assert!(facts.remove().says.starts_with(german));
        });
        // Also where nothing else goes with it.
        let gone = Facts {
            file_is_there: false,
            ..facts
        };
        assert!(gone.remove().says.ends_with("vault are lost."));
    }
}

/// Whoever gives the vault a new password reads beside the fields who else
/// needs it.
#[test]
fn the_step_for_a_new_password_says_who_else_needs_it() {
    assert_eq!(private().new_password_elsewhere(), None);
    let devices = "You then need it on your other devices too.";
    let in_icloud = Facts {
        in_icloud: true,
        ..private()
    };
    assert_eq!(in_icloud.new_password_elsewhere(), Some(devices.into()));
    let in_another = Facts {
        other_sync: Some(OtherSync::Unknown),
        ..private()
    };
    assert_eq!(in_another.new_password_elsewhere(), Some(devices.into()));
    let facts = synced(SyncProvider::SharePoint, SyncStage::UpToDate);
    let copy = "With the next sync the copy in SharePoint gets it too.";
    assert_eq!(
        facts.new_password_elsewhere(),
        Some(format!("{copy} {devices}").into())
    );
    let gone = SyncStage::Failed(SyncFailure::FileGone);
    let own = SyncStage::Question(SyncQuestion::OtherPassword);
    for stage in [gone, own] {
        let mut facts = synced(SyncProvider::SharePoint, stage);
        assert_eq!(facts.new_password_elsewhere(), None);
        // The file is in a cloud as well, and that one takes it along.
        facts.in_icloud = true;
        assert_eq!(facts.new_password_elsewhere(), Some(devices.into()));
    }
}

#[test]
fn the_question_about_the_cost_shows_both_settings() {
    let facts = synced(SyncProvider::SharePoint, SyncStage::Question(cost()));
    let question = shown_in::with(Language::German, || facts.cost()).expect("it asks");
    let SyncQuestion::Cost { there, .. } = cost() else {
        unreachable!()
    };
    let seconds = there.estimated_seconds();
    assert_eq!(
        question.says,
        format!("Die Kopie in SharePoint braucht zum Entsperren jetzt etwa {seconds} Sekunden.")
    );
    let [here, there] = question.compare;
    assert_eq!(here.0, "Hier");
    assert_eq!(here.1, "Argon2id, 64 MiB, 3 Durchläufe, 4 Threads");
    assert_eq!(there.0, "Dort");
    assert_eq!(there.1, "Argon2id, 256 MiB, 160 Durchläufe, 4 Threads");
    assert_eq!(
        question.advice,
        "Hast du den Schutz selbst verstärkt, übernimm es. \
         Das Entsperren dauert dann auch hier so lange. \
         Wenn nicht, übernimm es nicht. \
         Der Abgleich ruht dann, bis du es übernimmst oder ihn trennst."
    );

    // The work of a second is 6 GiB.
    let long = |seconds: u64| {
        let there = KdfCost {
            variant: Argon2Variant::Argon2id,
            memory: 1 << 30,
            iterations: 6 * seconds,
            parallelism: 1,
        };
        assert_eq!(there.estimated_seconds(), seconds);
        let question = SyncQuestion::Cost {
            here: None,
            there,
            put_off: false,
        };
        let facts = synced(SyncProvider::SharePoint, SyncStage::Question(question));
        facts.cost().expect("it asks").says.to_string()
    };
    assert!(long(1).contains("takes about 1 second to"));
    assert!(long(59).contains("takes about 59 seconds to"));
    assert!(long(60).contains("takes about a minute to"));
    assert!(long(61).contains("takes more than a minute to"));

    // A vault with the older settings has no such numbers.
    let SyncQuestion::Cost { there, .. } = cost() else {
        unreachable!()
    };
    let older = SyncQuestion::Cost {
        here: None,
        there,
        put_off: true,
    };
    let facts = synced(SyncProvider::ICloudDrive, SyncStage::Question(older));
    let question = facts.cost().expect("also after it was left");
    assert_eq!(question.compare[0].1, "AES, the older settings");
    for other in stages()
        .into_iter()
        .filter(|it| *it != SyncStage::Question(cost()))
    {
        assert_eq!(synced(SyncProvider::SharePoint, other).cost(), None);
    }
}

/// Where they come from stands wherever they can be fetched, also after the
/// first time, and there is nothing to press for none.
#[test]
fn the_icons_say_where_they_come_from_and_what_came() {
    let row = |missing, download, others_run| {
        let mut facts = private();
        facts.open.as_mut().unwrap().icons = VaultIcons {
            missing,
            download,
            others_run,
        };
        facts.page().icons.expect("a row")
    };
    let finished = |succeeded, total, unanswered| FaviconDownloadStatus::Finished {
        succeeded,
        total,
        unanswered,
    };
    let running = FaviconDownloadStatus::Running {
        done: 3,
        total: 12,
        succeeded: 1,
    };
    let from = "They come from DuckDuckGo, which then sees which websites you have entries for.";
    let get = &[Act::GetIcons][..];
    let none_missing = "No icons are missing.";
    let has_none = "DuckDuckGo has none for the missing ones.";
    let no_answer = "DuckDuckGo did not always answer. Try again later.";
    let others = "The icons of another vault are being looked up right now.";
    for (row, expected) in [
        (row(4, FaviconDownloadStatus::Idle, false), (from, "", get)),
        (row(4, running, false), ("3 of 12 looked up", "", &[][..])),
        (row(4, finished(0, 4, 0), false), (from, has_none, get)),
        (row(4, finished(0, 4, 1), false), (from, no_answer, get)),
        (
            row(3, finished(1, 4, 3), false),
            (from, "1 icon added.", get),
        ),
        (
            row(0, finished(4, 4, 0), false),
            (none_missing, "4 icons added.", &[]),
        ),
        // New entries since the last time, or none left.
        (row(1, finished(0, 0, 0), false), (from, "", get)),
        (row(0, finished(0, 4, 0), false), (none_missing, "", &[])),
        (row(4, FaviconDownloadStatus::Idle, true), (others, "", &[])),
        (
            row(0, FaviconDownloadStatus::Idle, true),
            (none_missing, "", &[]),
        ),
    ] {
        let result = row.result.as_ref().map_or("", |result| &result.text);
        assert_eq!((about(&row), result, &*row.acts), expected);
    }
}

/// Names come from file names, and whoever named the file is not trusted.
#[test]
fn a_name_cannot_turn_the_writing_direction() {
    let mut facts = private();
    facts.path = "/Users/anna/a\u{202e}b.kdbx".into();
    assert_eq!(facts.page().file.name, "ab.kdbx");
}

/// One of `choices`, another one for every `number`.
fn pick<T: Clone>(number: &mut u64, choices: &[T]) -> T {
    *number = number
        .wrapping_mul(0x5851_f42d_4c95_7f2d)
        .wrapping_add(0x1405_7b7e_f767_814f);
    choices[(*number >> 33) as usize % choices.len()].clone()
}

/// The place, if the settings of the sync can be read, and how it stands.
type Sync = (Option<SyncProvider>, SyncStage);

/// Every sync there can be: unlocked with none, with one whose settings nobody
/// can read, and with one in each place at each stage. Without the outer
/// `Some` the vault is locked.
fn syncs() -> Vec<Option<Option<Sync>>> {
    let mut syncs = vec![None, Some(None)];
    for stage in stages() {
        for place in [None, Some(PLACES[0]), Some(PLACES[1])] {
            // Only Microsoft wants somebody to sign in.
            if (place, stage) != (Some(SyncProvider::ICloudDrive), SyncStage::SignInNeeded) {
                syncs.push(Some(Some((place, stage))));
            }
        }
    }
    syncs
}

/// Hands every combination of the facts that decide about each other to
/// `look`. What stands for itself gets another value each time.
fn every_vault(mut look: impl FnMut(&Facts)) {
    const BOTH: [bool; 2] = [true, false];
    let done = |touch_id| Some(PasswordChange::Done { touch_id });
    let changes = [
        None,
        Some(PasswordChange::Running),
        Some(PasswordChange::Failed(SaveTrouble::NoRoom)),
        done(TouchIdAfterwards::NotUsed),
        done(TouchIdAfterwards::GoesOn),
        done(TouchIdAfterwards::TurnedOff),
        done(TouchIdAfterwards::KeepsTheOld),
    ];
    // A password, and a key file that is there or not.
    let keys = [
        (true, None),
        (true, Some(true)),
        (true, Some(false)),
        (false, Some(true)),
        (false, Some(false)),
    ];
    let finished = |succeeded, total, unanswered| FaviconDownloadStatus::Finished {
        succeeded,
        total,
        unanswered,
    };
    let downloads = [
        FaviconDownloadStatus::Idle,
        FaviconDownloadStatus::Running {
            done: 1,
            total: 4,
            succeeded: 1,
        },
        finished(0, 0, 0),
        finished(0, 4, 0),
        finished(0, 4, 4),
        finished(2, 4, 1),
    ];
    let names = |count| (0..count).map(|it| format!("Vault {it}").into()).collect();
    let mut number = 1;
    for sync in syncs() {
        for file_is_there in BOTH {
            for (has_password, key_file) in keys {
                for (touch_id, touch_id_is_outdated) in
                    [(false, false), (true, false), (true, true)]
                {
                    for password_change in changes {
                        for often in [Some(900), None] {
                            for ahead in BOTH {
                                let number = &mut number;
                                // A locked vault does not say where, only its
                                // settings do.
                                let place = match sync {
                                    None => pick(number, &[None, Some(PLACES[0]), Some(PLACES[1])]),
                                    Some(sync) => sync.and_then(|(place, _)| place),
                                };
                                let in_sharepoint = place == Some(SyncProvider::SharePoint);
                                let download = pick(number, &downloads);
                                let others_run = pick(number, &BOTH) && !download.is_running();
                                let open = sync.map(|sync| UnlockedVault {
                                    entries: 48,
                                    has_password,
                                    key_file: key_file.map(|_| "/keys/personal.keyx".into()),
                                    sync: sync.map(|(place, stage)| VaultSync {
                                        place: place.map(|place| (place, "anna".into())),
                                        stage,
                                        exactly: None,
                                        last: pick(
                                            number,
                                            &[None, Some(at(23, 10, 42)), Some(at(22, 11, 5))],
                                        ),
                                        ahead,
                                        old_password: pick(number, &BOTH),
                                    }),
                                    icons: VaultIcons {
                                        missing: pick(number, &[0, 4]),
                                        download,
                                        others_run,
                                    },
                                    save_failed: pick(number, &BOTH),
                                });
                                let is_synced = place.is_some() || matches!(sync, Some(Some(_)));
                                let sign_ins = [
                                    SignIn::Unsaid,
                                    SignIn::Deleted,
                                    SignIn::NeededBy(names(1)),
                                    SignIn::NeededBy(names(3)),
                                ];
                                let in_icloud = pick(number, &BOTH);
                                look(&Facts {
                                    file_is_there,
                                    in_icloud,
                                    icloud_is_full: match place {
                                        Some(SyncProvider::SharePoint) => false,
                                        Some(SyncProvider::ICloudDrive) => pick(number, &BOTH),
                                        None => in_icloud && file_is_there && pick(number, &BOTH),
                                    },
                                    // Nobody can see whose folder it was.
                                    other_sync: (file_is_there && pick(number, &BOTH))
                                        .then_some(OtherSync::Of("Dropbox")),
                                    sheet_is_for_icloud: pick(number, &BOTH),
                                    open,
                                    key_file_is_there: key_file == Some(true),
                                    password_change,
                                    drafts: pick(number, &[0, 1, 2]),
                                    stored: StoredForVault {
                                        touch_id,
                                        sync: is_synced,
                                        hidden_notices: pick(number, &BOTH),
                                    },
                                    touch_id_is_outdated,
                                    sensor: pick(number, &BOTH),
                                    place,
                                    in_onedrive: in_sharepoint && pick(number, &BOTH),
                                    is_being_set_up: pick(number, &BOTH),
                                    sign_in: pick(
                                        number,
                                        &sign_ins[..if in_sharepoint { 4 } else { 1 }],
                                    ),
                                    often,
                                    synced_vaults: pick(number, &[Some(1), Some(2), None]),
                                    any_in_sharepoint: in_sharepoint || pick(number, &BOTH),
                                    ..private()
                                });
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Everything that is on the page and unfolds on it, sentence by sentence.
fn all_words(facts: &Facts, page: &Page) -> Vec<String> {
    let mut words: Vec<Option<SharedString>> = Vec::new();
    for row in rows(page) {
        words.extend([
            Some(row.name.clone()),
            row.about.clone(),
            row.result.clone().map(|result| result.text),
        ]);
    }
    words.push(page.often.as_ref().and_then(|often| often.about.clone()));
    words.push(facts.new_password_elsewhere());
    words.extend([facts.disconnect(), Some(facts.remove())].map(|asks| Some(asks?.says)));
    if let Some(cost) = facts.cost() {
        words.extend([Some(cost.says), Some(cost.advice)]);
    }
    words.into_iter().flatten().map(String::from).collect()
}

/// Whether there is something behind the button.
fn leads_somewhere(act: Act, facts: &Facts) -> bool {
    let open = facts.open.as_ref();
    let sync = open.and_then(|open| open.sync.as_ref());
    let stage = sync.map(|sync| sync.stage);
    let gone = SyncStage::Failed(SyncFailure::FileGone);
    match act {
        Act::Unlock => open.is_none(),
        Act::ChangePassword => {
            open.is_some_and(|open| open.has_password)
                && facts.password_change != Some(PasswordChange::Running)
        }
        Act::PrintSheet => open.is_none_or(|open| open.has_password),
        Act::ShowKeyFile => facts.key_file_is_there,
        Act::ShowFile => facts.file_is_there,
        Act::SetUpSync => {
            let is_free = sync.is_none() && !facts.in_icloud && !facts.is_being_set_up;
            is_free && facts.other_sync.is_none() && facts.file_is_there
        }
        // Also if the file is gone by now: the window says so.
        Act::ShowTheWindow => {
            let by_others = facts.in_icloud || facts.other_sync.is_some();
            sync.is_none() && !by_others && facts.is_being_set_up
        }
        Act::HowElsewhere => {
            let is_there = facts.in_icloud && facts.file_is_there && !facts.icloud_is_full;
            facts.place.is_some() || (sync.is_none() && is_there)
        }
        // A copy that is gone can be back by now, and the vault goes there.
        Act::SyncNow => facts.place.is_some() && (stage != Some(gone) || facts.file_is_there),
        Act::SignIn => stage == Some(SyncStage::SignInNeeded),
        Act::LookAtVersions => stage == Some(SyncStage::Conflict),
        Act::LookAtCost => facts.cost().is_some(),
        Act::Disconnect => facts.disconnect().is_some(),
        Act::GetIcons => {
            let icons = &open.expect("it is unlocked").icons;
            icons.missing > 0 && !icons.others_run && !icons.download.is_running()
        }
        Act::Remove => true,
    }
}

/// Holds the words of one page against what is true of the vault.
fn check(facts: &Facts) {
    let page = facts.page();
    let words = all_words(facts, &page);
    let has = |what: &str| words.iter().any(|words| words.contains(what));
    let must = |holds: bool, rule: &str| assert!(holds, "{rule}\n{facts:#?}\n{words:#?}");
    let same = |said: bool, fact: bool, rule: &str| must(said == fact, rule);

    let open = facts.open.as_ref();
    let sync = open.and_then(|open| open.sync.as_ref());
    let stage = sync.map(|sync| sync.stage);
    let file = facts.file_is_there;
    let gone = SyncStage::Failed(SyncFailure::FileGone);
    let copy = facts.place.is_some() && stage != Some(gone);
    let moving = matches!(stage, Some(SyncStage::Connecting | SyncStage::Running));
    let may_only_read = stage == Some(SyncStage::Failed(SyncFailure::MayNotChange));

    // What stays, and only that.
    same(has("The file stays"), file, "the file stays if it is there");
    same(
        has("here and in"),
        file && copy,
        "both stay if both are there",
    );
    same(
        has("The copy stays in "),
        copy && !file,
        "the copy stays if it is there",
    );
    must(!has("Only the copy"), "other things can stay as well");

    // What goes out, and what is still here.
    let goes_out = matches!(
        stage,
        Some(SyncStage::UpToDate | SyncStage::Ready | SyncStage::Running)
    );
    let is_known = sync.is_some_and(|sync| sync.place.is_some());
    same(
        has("right away"),
        goes_out && is_known && file && facts.often.is_some() && !facts.icloud_is_full,
        "it goes out right away as long as the sync does not rest",
    );
    let ahead = sync.is_some_and(|sync| sync.ahead);
    same(
        has("on this Mac only"),
        ahead && is_known && file && !moving && !may_only_read,
        "changes that were not sent are said",
    );
    same(
        has("Your changes stay on this Mac"),
        is_known && may_only_read,
        "who may only read hears where the changes stay",
    );
    let is_good = page.sync.as_ref().is_some_and(|row| row.sign == Sign::Good);
    let is_from_today = sync.is_some_and(|sync| {
        sync.last
            .is_none_or(|last| last.date_naive() == facts.now.date_naive())
    });
    same(
        is_good,
        stage == Some(SyncStage::UpToDate)
            && is_known
            && !ahead
            && is_from_today
            && !facts.icloud_is_full,
        "good is only what was synced today, with everything in it",
    );
    same(has("Up to date"), is_good, "and only that is up to date");

    // A copy that is gone can come back, and the row has what it speaks of.
    let sync_words = page.sync.as_ref().map(about).unwrap_or_default();
    let can_sync = (page.sync.iter()).any(|row| row.acts.contains(&Act::SyncNow));
    same(
        has("Your vault is still on this Mac."),
        stage == Some(gone) && is_known && file,
        "the vault is not gone with its copy",
    );
    must(
        !sync_words.to_lowercase().contains("sync again") || can_sync,
        "whoever is told to sync again can",
    );

    // The password, Touch ID and the key file.
    let has_password = open.is_some_and(|open| open.has_password);
    let (on, outdated) = (facts.stored.touch_id, facts.touch_id_is_outdated);
    same(
        has("Touch ID keeps working"),
        has_password && on && !outdated,
        "Touch ID goes on with a password that fits",
    );
    let old = [
        "still has the old master password",
        "old master password is still in",
    ];
    let tells = |words: &&String| old.iter().any(|old| words.contains(old));
    let told = words.iter().filter(tells).count();
    if open.is_some() {
        must(told == usize::from(has_password && outdated), "said once");
    }
    must(told == 0 || outdated, "it has the old one");
    must(!has("Touch ID is off") || !on, "Touch ID is off");
    must(
        facts.sensor || !(has("on again")),
        "nobody can turn it on without a sensor",
    );
    must(
        !has("Touch ID works") || (on && !outdated),
        "Touch ID works",
    );
    // The emergency sheet says where the vault is and has room for its
    // password.
    let may_have_a_password = open.is_none_or(|open| open.has_password);
    let is_where_it_says = match facts.place {
        Some(SyncProvider::ICloudDrive) => copy,
        _ => file,
    };
    let sheet = may_have_a_password && is_where_it_says;
    same(has("any piece of paper"), sheet, "why there is a sheet");
    same(
        has("Apple Account"),
        sheet && facts.sheet_is_for_icloud,
        "the sheet has room for the Apple Account",
    );
    let with_a_key_file = open.is_some_and(|open| open.key_file.is_some());
    same(
        has("nothing about the key file"),
        sheet && with_a_key_file,
        "the sheet alone is not enough",
    );
    same(
        has("not even with the password"),
        has_password && facts.key_file_is_there && with_a_key_file,
        "no word of a password there is not",
    );
    must(
        !sync_words.contains("password") || has_password,
        "no password",
    );
    must(
        !sync_words.contains("key file") || with_a_key_file,
        "no key file",
    );
    let is_done = matches!(facts.password_change, Some(PasswordChange::Done { .. }));
    let old_password = sync.is_some_and(|sync| sync.old_password);
    // It has a password of its own, does not open at all, or is another vault.
    let goes_its_way = matches!(
        stage,
        Some(
            SyncStage::Question(SyncQuestion::OtherPassword)
                | SyncStage::Failed(SyncFailure::CopyUnreadable | SyncFailure::CannotMerge)
        )
    );
    let shows_result = open.is_none() || has_password;
    same(
        has("still has the old one."),
        is_done && old_password && copy && !goes_its_way && shows_result,
        "the copy has the old password until it is synced",
    );
    same(
        has("An emergency sheet with the old password"),
        is_done && shows_result,
        "a sheet has the password from before",
    );
    same(
        has("With the next sync the copy"),
        copy && !goes_its_way,
        "the copy gets it",
    );

    // Nobody hears of a cloud that no vault is in.
    let microsoft = facts.any_in_sharepoint;
    must(!has("SharePoint") || microsoft, "no vault is in SharePoint");
    let in_sharepoint = facts.place == Some(SyncProvider::SharePoint) && !facts.in_onedrive;
    must(!has("SharePoint") || in_sharepoint, "this one is not there");
    must(!has("OneDrive") || facts.in_onedrive, "not in OneDrive");
    must(!has("Microsoft") || microsoft, "no vault needs Microsoft");
    let icloud = facts.place == Some(SyncProvider::ICloudDrive) || (facts.in_icloud && file);
    // It is an example where sync is offered, and only there.
    let offer = tr!("vault_settings.sync.why_sync");
    let speaks = |words: &String| words.contains("iCloud") && offer != words.as_str();
    must(
        !words.iter().any(speaks) || icloud,
        "nothing is in iCloud Drive",
    );

    // Every button leads somewhere, and what it gives away stands beside it.
    let acts: Vec<Act> = rows(&page)
        .iter()
        .flat_map(|row| row.acts.clone())
        .collect();
    for act in &acts {
        must(
            leads_somewhere(*act, facts),
            &format!("{act:?} does nothing"),
        );
    }
    same(
        acts.contains(&Act::PrintSheet),
        sheet,
        "a sheet is a click away",
    );
    same(
        acts.contains(&Act::Disconnect),
        sync.is_some(),
        "it can be ended",
    );
    let look = acts.contains(&Act::LookAtCost);
    same(
        look,
        facts.cost().is_some(),
        "what is asked can be looked at",
    );
    same(
        has("DuckDuckGo, which then sees"),
        acts.contains(&Act::GetIcons),
        "who sees the websites stands beside the button",
    );

    // Nothing is said twice in the rows.
    let texts = rows(&page).into_iter().flat_map(|row| {
        let result = row.result.as_ref().map(|result| &result.text);
        [row.about.as_ref(), result]
    });
    let often = page.often.iter().map(|often| often.about.as_ref());
    let mut said: Vec<&str> = Vec::new();
    for sentence in texts.chain(often).flatten().flat_map(|it| it.split(". ")) {
        let sentence = sentence.trim_end_matches('.');
        must(!said.contains(&sentence), "said twice");
        said.push(sentence);
    }
}

/// A sentence that is right in the usual case must not stay when it no longer
/// is. So this goes through all combinations of the facts.
#[test]
fn no_page_says_what_is_not_so() {
    let mut count = 0;
    every_vault(|facts| {
        check(facts);
        count += 1;
    });
    assert!(count > 20_000, "{count}");
}

/// No page in either language has a hole in a sentence, two sentences without
/// a space, or the same button twice.
#[test]
fn every_page_is_whole() {
    for language in [Language::English, Language::German] {
        shown_in::with(language, || {
            let mut count = 0;
            every_vault(|facts| {
                count += 1;
                if count % 13 != 0 {
                    return;
                }
                let page = facts.page();
                for words in all_words(facts, &page) {
                    let whole = !words.is_empty()
                        && !words.contains("%{")
                        && !words.contains("  ")
                        && words.trim() == words;
                    assert!(whole, "{words:?}");
                }
                for row in rows(&page) {
                    let mut labels: Vec<_> = row.acts.iter().map(|it| it.label()).collect();
                    let count = labels.len();
                    labels.dedup();
                    assert_eq!(labels.len(), count, "{row:?}");
                }
            });
        });
    }
}

/// The step for a new password that was refused because of the lock says that
/// nothing has changed, and what to do.
#[test]
fn a_refusal_behind_the_lock_says_what_still_opens_the_vault() {
    let (field, said) = new_password::refused(PasswordRefused::Locked);
    assert_eq!(field, None);
    assert_eq!(
        said,
        "This vault is locked now. The password has not changed. Unlock it and try again."
    );
}
