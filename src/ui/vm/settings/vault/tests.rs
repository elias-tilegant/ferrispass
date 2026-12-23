use chrono::{TimeZone as _, Utc};

use super::*;
use crate::app::PasswordChange;
use crate::i18n::{Language, shown_in};
use crate::keepass::limits::Argon2Variant;

/// Tests write every time in UTC, wherever they run.
fn at(day: u32, hour: u32, minute: u32) -> DateTime<Local> {
    let time = Utc.with_ymd_and_hms(2026, 12, day, hour, minute, 0);
    time.single().expect("a time").with_timezone(&Local)
}

fn open() -> OpenVault {
    OpenVault {
        has_password: true,
        key_file: None,
        password_change: None,
        sync: None,
        icons: Some(FaviconDownloadStatus::Idle),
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
        last: Some(at(23, 10, 42)),
        ahead: true,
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
        open: Some(open()),
        key_file_is_there: false,
        stored: StoredForVault::default(),
        sign_in: SignIn::Unsaid,
        often: Some(900),
        synced_vaults: 0,
        any_in_sharepoint: false,
        now: at(23, 10, 45),
    }
}

fn synced(place: SyncProvider, stage: SyncStage) -> Facts {
    let mut facts = private();
    facts.open.as_mut().expect("open").sync = Some(sync(place, stage));
    facts.stored.sync = true;
    facts.synced_vaults = 1;
    facts.any_in_sharepoint = place == SyncProvider::SharePoint;
    facts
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
        SyncStage::Failed(SyncFailure::Offline),
        SyncStage::Failed(SyncFailure::FileGone),
        SyncStage::Failed(SyncFailure::Other),
    ]
}

/// Every row there is, from the top.
fn rows(page: &Page) -> Vec<&Row> {
    [
        page.unlock.as_ref(),
        page.password.as_ref(),
        page.key_file.as_ref(),
        page.sync.as_ref(),
        Some(&page.file),
        page.icons.as_ref(),
        Some(&page.end),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn sync_row(facts: &Facts) -> Row {
    facts.page().sync.expect("a row about the sync")
}

fn about(row: &Row) -> &str {
    row.about.as_deref().unwrap_or_default()
}

#[test]
fn a_locked_vault_has_a_way_to_unlock_it_its_file_and_the_end() {
    let mut facts = synced(SyncProvider::SharePoint, SyncStage::UpToDate);
    facts.open = None;
    facts.stored.touch_id = true;
    let page = facts.page();
    assert_eq!(page.state, Some("Locked".into()));
    let acts: Vec<&[Act]> = rows(&page).iter().map(|row| &*row.acts).collect();
    assert_eq!(acts, [&[Act::Unlock][..], &[Act::ShowFile], &[Act::Remove]]);
    assert!(page.often.is_none());
    assert_eq!(facts.disconnect(), None);
    assert_eq!(facts.cost(), None);
    // What goes with it is known for a locked one as well.
    assert!(facts.remove().says.contains("Touch ID and sync"));
}

#[test]
fn a_private_vault_reads_like_the_design() {
    let facts = private();
    let page = shown_in::with(Language::German, || facts.page());
    assert_eq!(page.state, None);
    let shown: Vec<(&str, &str, &[Act])> = rows(&page)
        .into_iter()
        .map(|row| (&*row.name, about(row), &*row.acts))
        .collect();
    assert_eq!(
        shown,
        [
            (
                "Master-Passwort",
                "Ältere Kopien der Datei lassen sich weiter mit dem alten öffnen.",
                &[Act::ChangePassword][..]
            ),
            (
                "FerrisPass gleicht diesen Tresor nicht ab",
                "Mit einem Abgleich hast du ihn auch auf deinen anderen Macs.",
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
    let row = sync_row(&facts);
    assert!(row.acts.is_empty());
    assert!(about(&row).contains("in iCloud Drive"), "{row:?}");
}

#[test]
fn touch_id_is_promised_only_to_a_vault_that_uses_it() {
    let mut facts = private();
    let said = |facts: &Facts| about(&facts.page().password.expect("a row")).to_owned();
    assert!(!said(&facts).contains("Touch ID"));
    facts.stored.touch_id = true;
    assert!(said(&facts).ends_with("Touch ID keeps working."));
    // A vault that opens with its key file alone has no password to change.
    facts.open.as_mut().unwrap().has_password = false;
    assert_eq!(facts.page().password, None);
}

#[test]
fn a_key_file_is_shown_where_it_was_and_only_if_it_still_is() {
    let mut facts = private();
    assert_eq!(facts.page().key_file, None);
    facts.open.as_mut().unwrap().key_file = Some("/keys/personal.keyx".into());
    facts.key_file_is_there = true;
    let row = facts.page().key_file.expect("a row");
    assert_eq!(row.name, "Key file personal.keyx");
    assert_eq!(row.acts, [Act::ShowKeyFile]);
    facts.key_file_is_there = false;
    assert_eq!(facts.page().key_file.expect("a row").acts, []);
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
        SyncStage::Failed(SyncFailure::FileGone) => None,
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
            SyncStage::SignInNeeded
            | SyncStage::Question(SyncQuestion::OtherPassword)
            | SyncStage::Failed(SyncFailure::FileGone | SyncFailure::Other) => Sign::Attention,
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
            "Gleicht ab ...",
            "Zuletzt abgeglichen heute, 10:42.",
        ),
        (
            SharePoint,
            SyncStage::Failed(SyncFailure::Offline),
            "Offline",
            "Zuletzt abgeglichen heute, 10:42. \
             Deine letzten Änderungen liegen nur auf diesem Mac.",
        ),
        (
            SharePoint,
            SyncStage::SignInNeeded,
            "Anmelden nötig",
            "Bitte melde dich erneut bei Microsoft an. Deine Daten auf diesem Mac sind sicher.",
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
            "Die Datei liegt nicht mehr in iCloud Drive. \
             Trenne sie und richte den Abgleich neu ein.",
        ),
    ];
    for (place, stage, name, about) in cases {
        assert_eq!(shown(place, stage), (name.into(), about.into()));
    }
}

/// The time of the last sync counts from the start of the app, and before the
/// first one there is none. Yesterday's time does not pass for today's.
#[test]
fn a_time_is_shown_only_if_there_is_one_and_with_its_day() {
    let mut facts = synced(SyncProvider::SharePoint, SyncStage::UpToDate);
    let last = |facts: &mut Facts, last| {
        facts.open.as_mut().unwrap().sync.as_mut().unwrap().last = last;
    };
    last(&mut facts, Some(at(22, 11, 5)));
    let name = shown_in::with(Language::German, || sync_row(&facts).name);
    assert_eq!(name, "Aktuell, gestern, 11:05");
    last(&mut facts, Some(at(3, 11, 5)));
    let name = shown_in::with(Language::German, || sync_row(&facts).name);
    // Tests write a date like this in every language.
    assert_eq!(name, "Aktuell, 2026-12-03, 11:05");
    for stage in stages() {
        let mut facts = synced(SyncProvider::SharePoint, stage);
        last(&mut facts, None);
        let row = sync_row(&facts);
        let shown = format!("{} {}", row.name, about(&row));
        assert!(!shown.contains("Last synced"), "{shown}");
        assert!(!shown.contains("Up to date,"), "{shown}");
    }
}

/// What changed only here is said where the copy cannot have it, and only
/// then.
#[test]
fn changes_on_this_mac_only_are_said_where_nothing_was_sent() {
    let tells = |stage, ahead| {
        let mut facts = synced(SyncProvider::SharePoint, stage);
        facts.open.as_mut().unwrap().sync.as_mut().unwrap().ahead = ahead;
        about(&sync_row(&facts)).contains("on this Mac only")
    };
    for stage in stages() {
        assert!(!tells(stage, false), "{stage:?}");
    }
    assert!(tells(SyncStage::Failed(SyncFailure::Offline), true));
    assert!(tells(SyncStage::Failed(SyncFailure::Other), true));
}

/// Settings of a sync that cannot be read name no place, no page falls over
/// that, and the sync can still be ended.
#[test]
fn a_sync_nobody_can_read_can_still_be_ended() {
    for stage in stages() {
        let mut facts = synced(SyncProvider::SharePoint, stage);
        facts.open.as_mut().unwrap().sync.as_mut().unwrap().place = None;
        let row = sync_row(&facts);
        assert_eq!(row.acts[0], Act::Disconnect);
        assert!(!about(&row).contains("SharePoint"), "{row:?}");
        assert_eq!(facts.page().often, None);
        assert_eq!(facts.cost(), None);
        let question = facts.disconnect().expect("it asks");
        assert_eq!(
            question.says,
            "The file on this Mac stays. It is no longer synced."
        );
    }
}

#[test]
fn how_often_says_what_follows_from_it() {
    use SyncProvider::{ICloudDrive, SharePoint};
    let shown = |facts: &Facts| shown_in::with(Language::German, || facts.page().often.unwrap());
    let mut facts = synced(ICloudDrive, SyncStage::UpToDate);
    let often = shown(&facts);
    assert_eq!(often.name, "Änderungen anderer Geräte holen");
    assert_eq!(
        often.about,
        "Was du hier sicherst, liegt gleich in iCloud Drive."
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
    let often = shown(&facts);
    assert_eq!(current(&often), [None]);
    assert_eq!(
        often.about,
        "Dann kommen sie erst, wenn du sicherst oder selbst abgleichst."
    );
    let mut facts = synced(SharePoint, SyncStage::UpToDate);
    facts.often = None;
    assert!(shown(&facts).about.ends_with("öfter neu anmelden."));

    // It is one setting for all of them, which a single one need not know.
    facts.synced_vaults = 2;
    assert!(shown(&facts).about.ends_with("Gilt für alle Tresore."));

    // One set by hand stays a choice, in its place.
    facts.often = Some(600);
    let often = shown(&facts);
    assert_eq!(often.choices[1].name, "alle 10 Minuten");
    assert_eq!(current(&often), [Some(600)]);
    // Without a sync there is nothing to get.
    assert_eq!(private().page().often, None);
}

#[test]
fn disconnecting_says_what_becomes_of_the_sign_in() {
    use SyncProvider::{ICloudDrive, SharePoint};
    let asks = |place, sign_in| {
        let facts = Facts {
            sign_in,
            ..synced(place, SyncStage::UpToDate)
        };
        shown_in::with(Language::German, || facts.disconnect().unwrap().says)
    };
    assert_eq!(
        asks(ICloudDrive, SignIn::Unsaid),
        "Die Datei bleibt, hier und in iCloud Drive. Abgeglichen wird sie nicht mehr."
    );
    assert_eq!(
        asks(SharePoint, SignIn::Deleted),
        "Die Datei bleibt, hier und in SharePoint. \
         Die Anmeldung bei Microsoft wird auf diesem Mac gelöscht."
    );
    assert_eq!(
        asks(SharePoint, SignIn::Unsaid),
        "Die Datei bleibt, hier und in SharePoint."
    );
    assert_eq!(
        asks(SharePoint, SignIn::NeededBy(vec!["Hafen".into()])),
        "Die Datei bleibt, hier und in SharePoint. \
         Die Anmeldung bleibt auch, weil Hafen sie noch braucht."
    );
    let three = vec!["Hafen".into(), "Lager".into(), "Werft".into()];
    assert!(
        asks(SharePoint, SignIn::NeededBy(three))
            .ends_with("weil Hafen, Lager und Werft sie noch brauchen.")
    );
    assert_eq!(private().disconnect(), None);
}

#[test]
fn removing_names_what_goes_and_only_that() {
    let asks = |touch_id, sync| {
        let facts = Facts {
            stored: StoredForVault { touch_id, sync },
            ..private()
        };
        facts.remove().says
    };
    let stays = "The file stays where it is.";
    assert_eq!(asks(false, false), stays);
    assert_eq!(
        asks(true, false),
        format!("{stays} Touch ID for this vault is deleted.")
    );
    assert_eq!(
        asks(false, true),
        format!("{stays} Sync for this vault is deleted.")
    );
    assert_eq!(
        asks(true, true),
        format!("{stays} Touch ID and sync for this vault are deleted.")
    );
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
    assert!(question.advice.ends_with("Der Abgleich ruht so lange."));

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

#[test]
fn the_icons_say_how_far_they_are_and_what_came() {
    let row = |status| {
        let mut facts = private();
        facts.open.as_mut().unwrap().icons = status;
        facts.page().icons.expect("a row")
    };
    let running = row(Some(FaviconDownloadStatus::Running {
        done: 3,
        total: 12,
        succeeded: 1,
    }));
    assert_eq!(about(&running), "3 of 12 looked up");
    assert!(running.acts.is_empty(), "there is one at a time");
    let finished = |succeeded, total| {
        let row = row(Some(FaviconDownloadStatus::Finished { succeeded, total }));
        assert_eq!(row.acts, [Act::GetIcons]);
        about(&row).to_owned()
    };
    assert_eq!(finished(0, 0), "None is missing.");
    assert_eq!(finished(0, 4), "DuckDuckGo has none for the missing ones.");
    assert_eq!(finished(1, 4), "1 icon came in.");
    assert_eq!(finished(3, 4), "3 icons came in.");
    // Of a vault behind another one nobody knows anything yet.
    assert!(about(&row(None)).contains("DuckDuckGo, which then sees"));
}

/// Names come from file names, and whoever named the file is not trusted.
#[test]
fn a_name_cannot_turn_the_writing_direction() {
    let mut facts = private();
    facts.path = "/Users/anna/a\u{202e}b.kdbx".into();
    assert_eq!(facts.page().file.name, "ab.kdbx");
}

/// No page of any state in either language has a hole in a sentence, two
/// sentences without a space, or the same button twice.
#[test]
fn every_page_is_whole() {
    for language in [Language::English, Language::German] {
        shown_in::with(language, || {
            for place in PLACES {
                for stage in stages() {
                    let mut facts = synced(place, stage);
                    let open = facts.open.as_mut().unwrap();
                    open.password_change = Some(PasswordChange::Running);
                    open.key_file = Some("/keys/personal.keyx".into());
                    for row in rows(&facts.page()) {
                        let shown = format!("{} {}", row.name, about(row));
                        assert!(!shown.contains("%{") && !shown.contains("  "), "{shown}");
                        let mut labels: Vec<_> = row.acts.iter().map(|it| it.label()).collect();
                        let count = labels.len();
                        labels.dedup();
                        assert_eq!(labels.len(), count, "{row:?}");
                    }
                }
            }
        });
    }
}
