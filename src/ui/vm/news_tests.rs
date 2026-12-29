use semver::Version;

use super::*;
use crate::i18n::{Language, shown_in};
use crate::news::{Before, Found, Reader, Release, VaultFacts, from_manifest, inside, page};
use crate::update::{UpdateError, fake};

/// The versions the pictures of the page show. They are made up.
const TO_COME: &str = include_str!("../../../examples/design_gallery/news_to_come.json");

fn to_come() -> Vec<Release> {
    from_manifest(serde_json::from_str(TO_COME).expect("the versions of the gallery"))
}

/// The versions up to 1.0.0 and the made-up ones after it. The real ones after
/// 1.0.0 have the same numbers and stay out.
fn all() -> Vec<Release> {
    let last = version("1.0.0");
    inside()
        .into_iter()
        .filter(|release| release.version <= last)
        .chain(to_come())
        .collect()
}

fn version(text: &str) -> Version {
    Version::parse(text).expect("a version")
}

const USUAL: VaultFacts = VaultFacts {
    trash: true,
    earlier_versions: true,
    master_password: true,
    sap: false,
    sharepoint: false,
};

fn read(language: Language, running: &str, before: Before, vaults: &[VaultFacts]) -> NewsPage {
    shown_in::with(language, || {
        let reader = Reader { language, vaults };
        NewsPage::of(page(&version(running), &before, &all(), reader))
    })
}

fn german(running: &str, before: Before) -> NewsPage {
    read(Language::German, running, before, &[USUAL])
}

fn labels(page: &NewsPage) -> Vec<&str> {
    page.rows.iter().map(|row| row.label.as_ref()).collect()
}

fn versions(page: &NewsPage) -> Vec<&str> {
    page.earlier
        .iter()
        .map(|update| update.version.as_ref())
        .collect()
}

fn had(text: &str) -> Before {
    Before::Version(version(text))
}

#[test]
fn who_comes_from_0_9_reads_what_is_true_for_everybody() {
    let page = german("1.0.0", Before::V0_9);
    assert_eq!(page.title, "Neu in Version 1.0");
    let sentence = "Jetzt auf Deutsch. Deine Einträge sind, wie sie waren.";
    assert_eq!(page.sentence.as_deref(), Some(sentence));
    assert_eq!(page.ferris, None);
    let [notice] = &page.notices[..] else {
        panic!("{:?}", page.notices);
    };
    assert!(!notice.is_open);
    assert_eq!(notice.title, "Eine Sicherheitslücke ist geschlossen");
    assert!(notice.texts[0].starts_with("Bis Version 0.9.4 "));
    let to_do = "Nutzt du den Tresor auf mehreren Macs, aktualisiere FerrisPass auf allen. \
                 Versionen vor 0.9.6 können noch Dateien aus Einträgen verlieren.";
    assert_eq!(notice.to_do.as_deref(), Some(to_do));
    assert_eq!(page.to_do, None, "it stands there once");
    let (label, changed) = page.changed.as_ref().expect("three keys");
    assert_eq!(label, "Jetzt anders");
    let keys: Vec<_> = changed.iter().map(|it| it.keys.concat()).collect();
    assert_eq!(keys, ["⌘C", "⇧⌘C", "⌘D"]);
    assert_eq!(changed[1].keys.len(), 3, "each on a cap of its own");
    assert_eq!(changed[1].says, "Umschalt Command C kopiert das Passwort.");
    assert_eq!(changed.len(), 3, "nobody has read of groups in German");
    let names: Vec<_> = page
        .things
        .iter()
        .map(|thing| thing.name.as_ref())
        .collect();
    assert_eq!(names, ["Schnellzugriff", "Sicherheit"]);
    let button = page.things[1].button.as_ref().expect("a button");
    assert_eq!(
        (button.words.as_ref(), button.name.as_ref()),
        ("Öffnen", "Sicherheit öffnen")
    );
    let rows = [
        "Zwei Macs",
        "Löschen",
        "Versionen",
        "Notfallblatt",
        "Textgröße",
        "Neuer Tresor",
    ];
    assert_eq!(labels(&page), rows);
    assert_eq!(versions(&page), ["0.9.6", "0.9.5", "0.9.4"]);
    let update = &page.earlier[0];
    assert_eq!(update.headline, "Löschen entfernt nichts anderes mehr");
    assert_eq!(
        (update.date.as_deref(), update.texts.len()),
        (Some("2026-12-24"), 3)
    );

    let english = read(Language::English, "1.0.0", Before::V0_9, &[USUAL]);
    assert_eq!(english.title, "New in version 1.0");
    let (_, changed) = english.changed.as_ref().expect("four lines");
    let last = changed.last().expect("the last one");
    assert_eq!(
        (last.keys.len(), last.says.as_ref()),
        (0, "Groups are called folders now.")
    );
}

#[test]
fn each_history_has_its_head() {
    let head = |page: NewsPage| {
        let notices = page.notices.len();
        let has_to_do = page.to_do.is_some();
        (
            page.sentence.expect("a sentence").to_string(),
            page.ferris,
            notices,
            has_to_do,
        )
    };
    for (running, before, sentence, ferris, notices, has_to_do) in [
        (
            "1.0.0",
            had("0.9.6"),
            "Ferris hat umgeräumt und Deutsch gelernt. Deine Einträge sind alle da.",
            Some(Ferris::CarriesTheChest),
            0,
            false,
        ),
        (
            "1.0.0",
            Before::None,
            "Mit dieser Version hast du angefangen.",
            Some(Ferris::OnTheChest),
            0,
            false,
        ),
        (
            "1.0.1",
            had("1.0.0"),
            "Drei Fehler sind behoben, bei denen etwas verloren gehen konnte.",
            None,
            0,
            true,
        ),
        (
            "1.0.2",
            had("1.0.1"),
            "Das Wichtigste zuerst.",
            None,
            1,
            false,
        ),
        (
            "1.0.3",
            had("1.0.2"),
            "Ferris hat gefegt. Du musst nichts tun.",
            Some(Ferris::Sweeps),
            0,
            false,
        ),
        (
            "1.0.3",
            had("1.0.0"),
            "Du hattest 1.0. Hier steht alles, was seitdem dazukam.",
            None,
            1,
            false,
        ),
        (
            "1.0.3",
            Before::V0_9,
            "Jetzt auf Deutsch. Deine Einträge sind, wie sie waren.",
            None,
            2,
            false,
        ),
    ] {
        let expected = (sentence.to_owned(), ferris, notices, has_to_do);
        assert_eq!(
            head(german(running, before.clone())),
            expected,
            "{running} {before:?}"
        );
    }
}

/// From 1.0 to 1.0.3 in one step: all of it, and nothing twice.
#[test]
fn who_skipped_versions_reads_all_of_them() {
    let page = german("1.0.3", had("1.0.0"));
    let to_do = "Nutzt du den Tresor auf mehreren Macs, aktualisiere FerrisPass auf allen. \
                 Versionen vor 1.0.1 können darin noch Dateien verlieren.";
    assert_eq!(page.notices[0].to_do.as_deref(), Some(to_do));
    let rows = [
        "Dateien",
        "Ordner",
        "Passwort",
        "Technik",
        "Einmalcode",
        "Abgleich",
        "Eintippen",
        "Bearbeiten",
    ];
    assert_eq!(labels(&page), rows);
    assert_eq!(versions(&page), ["1.0", "0.9.6", "0.9.5", "0.9.4"]);
    let texts = &page.earlier[0].texts;
    assert!(texts[0].starts_with("Schnellzugriff: Hol dir ein Passwort"));
    assert!(texts[2].starts_with("Änderst du denselben Tresor"));

    // Who starts with it reads what FerrisPass can do instead.
    let first = german("1.0.3", Before::None);
    assert_eq!(first.changed, None);
    assert_eq!(first.things.len(), 2);
    assert_eq!(
        versions(&first),
        ["1.0.2", "1.0.1", "0.9.6", "0.9.5", "0.9.4"]
    );
}

#[test]
fn while_everything_is_locked_nothing_is_known_and_nothing_opens() {
    let page = read(Language::German, "1.0.0", Before::V0_9, &[]);
    assert_eq!(
        labels(&page),
        ["Zwei Macs", "Notfallblatt", "Textgröße", "Neuer Tresor"]
    );
    assert!(page.rows.iter().all(|row| row.open.is_none()));
    assert!(page.things.iter().all(|thing| thing.button.is_none()));

    let key_file_alone = VaultFacts {
        master_password: false,
        ..USUAL
    };
    let page = read(Language::German, "1.0.0", Before::V0_9, &[key_file_alone]);
    assert!(!labels(&page).contains(&"Notfallblatt"));
    let page = read(
        Language::German,
        "1.0.0",
        Before::V0_9,
        &[key_file_alone, USUAL],
    );
    assert!(labels(&page).contains(&"Notfallblatt"));
}

/// An update that is one for the version of this test build, with the words
/// of 1.0.2.
fn offered() -> UpdateInfo {
    let running = news::running();
    let next = Version::new(running.major, running.minor, running.patch + 1);
    let mut words: serde_json::Value = serde_json::from_str(TO_COME).expect("words");
    words[1]["version"] = next.to_string().into();
    UpdateInfo {
        news: from_manifest(serde_json::json!([words[1]])),
        ..fake::info(&next.to_string())
    }
}

fn offer(status: &UpdateStatus, info: &UpdateInfo) -> Option<NewsPage> {
    let language = Language::German;
    let reader = Reader {
        language,
        vaults: &[USUAL],
    };
    shown_in::with(language, || {
        NewsPage::about_an_update(status, info, |_| true, |info| info.brings(reader))
    })
}

fn failed(info: &UpdateInfo, trouble: Trouble) -> UpdateStatus {
    UpdateStatus::InstallFailed {
        info: info.clone(),
        trouble,
        reason: "in English".into(),
        release_changed: false,
    }
}

#[test]
fn the_head_of_an_update_says_how_it_stands() {
    let info = offered();
    let (new, now) = (shown_text(&info.version), shown(&news::running()));
    let loads = |progress| UpdateStatus::Downloading {
        info: info.clone(),
        progress,
    };
    let kept = Trouble::Unresolved {
        kept: "/Applications/.old/FerrisPass.app".into(),
    };
    let look_failed = UpdateStatus::LookFailed {
        trouble: Trouble::NotReached,
        reason: "in English".into(),
    };
    let is_there = format!("Version {new} ist da");
    let is_not = format!("Version {new} ließ sich nicht installieren");
    let not_reached = format!("GitHub war nicht erreichbar. Du hast weiter {now}.");
    for (status, title, sentence, act) in [
        (
            UpdateStatus::Available(info.clone()),
            is_there.clone(),
            format!("Du hast {now}. FerrisPass startet erst neu, wenn du es sagst."),
            Some((Act::Install, "Installieren")),
        ),
        (
            UpdateStatus::Checking,
            is_there.clone(),
            "FerrisPass fragt bei GitHub nach.".into(),
            None,
        ),
        (
            look_failed,
            is_there,
            not_reached.clone(),
            Some((Act::Again, "Erneut versuchen")),
        ),
        (
            loads(0.42),
            format!("Version {new} wird geladen"),
            "Du kannst weiterarbeiten.".into(),
            None,
        ),
        (
            UpdateStatus::ReadyToRestart(info.clone()),
            format!("Version {new} ist bereit"),
            "Deine Tresore sind danach gesperrt.".into(),
            Some((Act::Restart, "Neu starten")),
        ),
        (
            failed(&info, Trouble::NotReached),
            is_not.clone(),
            not_reached,
            Some((Act::Again, "Erneut versuchen")),
        ),
        (
            failed(&info, Trouble::WrongPlace),
            is_not.clone(),
            format!("Leg FerrisPass zuerst in den Ordner Programme. Du hast weiter {now}."),
            Some((Act::Again, "Erneut versuchen")),
        ),
        (
            failed(&info, kept),
            is_not,
            "Eine Kopie des bisherigen FerrisPass liegt unter /Applications/.old/FerrisPass.app. \
             Startet FerrisPass nicht mehr, zieh diese Kopie an den alten Platz."
                .into(),
            Some((Act::ShowCopy, "Im Finder zeigen")),
        ),
    ] {
        let page = offer(&status, &info).expect("a page");
        assert_eq!(page.title, title);
        assert_eq!(page.sentence.as_deref(), Some(sentence.as_str()), "{title}");
        let is = page.act.as_ref().map(|(act, words)| (*act, words.as_ref()));
        assert_eq!(is, act, "{title}");
        assert_eq!(page.ferris, None);
        assert_eq!(page.path.is_some(), status.is_unresolved());
        // The words of the version stay below, whatever happens to it.
        let [notice] = &page.notices[..] else {
            panic!("{:?}", page.notices);
        };
        assert!(notice.is_open);
        assert_eq!(notice.title, "Schließt eine Sicherheitslücke");
        assert!(notice.texts[0].contains("kann FerrisPass beenden"));
        assert!(
            notice.to_do.is_some() && page.to_do.is_none(),
            "it stands there once"
        );
        assert_eq!(labels(&page), ["Technik"]);
        assert!(page.changed.is_none() && page.things.is_empty() && page.earlier.is_empty());
    }
    let words = |progress| {
        let page = offer(&loads(progress), &info).expect("a page");
        page.loads.expect("a meter")
    };
    assert_eq!(words(0.42).words, "42 %");
    assert_eq!(
        (words(0.).percent, words(0.).words.as_ref()),
        (None, "Wird geladen …")
    );
    assert_eq!(offer(&UpdateStatus::Idle, &info), None, "withdrawn");
}

/// Ferris stands beside an update that did not go through for a harmless
/// reason. A signature that does not fit and an app that may be either version
/// are without him, and so is all of a release that closes a hole or says that
/// something is left to do, that has changed, or that may be gone.
#[test]
fn ferris_stands_beside_a_harmless_reason_alone() {
    let kept = || Trouble::Unresolved {
        kept: "/Applications/.old/FerrisPass.app".into(),
    };
    let plain = fake::info("99.0.0");
    for (trouble, ferris) in [
        (Trouble::NotReached, Some(Ferris::TriesThePlug)),
        (Trouble::WrongPlace, Some(Ferris::CarriesTheChest)),
        (Trouble::NotReplaced, Some(Ferris::Sweeps)),
        (Trouble::NotVerified, None),
        (kept(), None),
    ] {
        let page = offer(&failed(&plain, trouble.clone()), &plain).expect("a page");
        assert_eq!(page.ferris, ferris, "{trouble:?}");
        let secure = offered();
        let page = offer(&failed(&secure, trouble.clone()), &secure).expect("a page");
        assert!(!page.notices.is_empty());
        assert_eq!(page.ferris, None, "{trouble:?} of one that closes a hole");
        let to_do = Brings {
            to_do: vec!["Update all your Macs.".into()],
            ..Brings::default()
        };
        let status = failed(&plain, trouble.clone());
        let page = NewsPage::about_an_update(&status, &plain, |_| true, |_| to_do);
        assert_eq!(page.expect("a page").ferris, None);
        let nobody_is_sure = [
            UpdateStatus::InstallFailed {
                info: plain.clone(),
                trouble: trouble.clone(),
                reason: String::new(),
                release_changed: true,
            },
            UpdateStatus::LookFailed {
                trouble,
                reason: String::new(),
            },
        ];
        for status in nobody_is_sure {
            let page = offer(&status, &plain).expect("a page");
            assert_eq!(page.ferris, None, "{status:?}");
        }
    }
    for error in [
        UpdateError::SignatureInvalid,
        UpdateError::ManifestMismatch,
        UpdateError::PlaceholderKey,
    ] {
        assert_eq!(Ferris::beside(&error.trouble()), None, "{error:?}");
    }
    for status in [
        UpdateStatus::Available(plain.clone()),
        UpdateStatus::ReadyToRestart(plain.clone()),
    ] {
        assert_eq!(offer(&status, &plain).expect("a page").ferris, None);
    }
}

/// Nothing of the English notes, and no hole nobody has signed.
#[test]
fn an_update_without_words_is_only_a_head() {
    let info = UpdateInfo {
        notes: "## What's new\n- a security fix".into(),
        ..fake::info("99.0.0")
    };
    let page = offer(&UpdateStatus::Available(info.clone()), &info).expect("a page");
    let head = NewsPage {
        title: "Version 99.0 ist da".into(),
        sentence: page.sentence.clone(),
        act: page.act.clone(),
        ..NewsPage::empty(SharedString::default())
    };
    assert_eq!(page, head);
    assert!(!info.closes_a_hole());
}

#[test]
fn there_is_one_line_at_a_time() {
    let mut greeting =
        Greeting::start(Found::Nothing { used_before: true }, &news::running(), true);
    greeting.unlocked(0);
    greeting.written();
    let info = offered();
    let there = UpdateStatus::Available(info.clone());
    let nothing = UpdateStatus::Idle;
    let line = |status: &UpdateStatus, greeting: &Greeting, offered: Option<&UpdateInfo>| {
        shown_in::with(Language::German, || {
            NewsLine::of(status, greeting, greeting.is_there(0), offered)
        })
    };
    let title: SharedString = format!("Neu in Version {}", shown(&news::running())).into();
    let greets = |is_open| {
        Some(NewsLine::Greeting {
            words: title.clone(),
            is_open,
        })
    };
    let new: SharedString = shown_text(&info.version).into();
    let update = Some(NewsLine::Update(UpdateHint::Secure(new.clone())));
    assert_eq!(line(&nothing, &greeting, None), greets(false));
    assert_eq!(
        line(&there, &greeting, None),
        update,
        "the update is more urgent"
    );
    let mut read = greeting.clone();
    read.page_opened(0);
    assert_eq!(line(&nothing, &read, None), greets(true));
    assert_eq!(
        line(&there, &read, None),
        greets(true),
        "nothing moves under the pointer"
    );
    read.page_left();
    assert_eq!(line(&nothing, &read, None), None);
    assert_eq!(line(&there, &read, None), update);

    let opened = |status: &UpdateStatus| line(status, &read, Some(&info));
    let is = |words: String, failed| {
        let words = words.into();
        Some(NewsLine::OfferIsOpen { words, failed })
    };
    assert_eq!(opened(&there), is(format!("Version {new} ist da"), false));
    assert_eq!(
        opened(&failed(&info, Trouble::NotReached)),
        is("Update nicht installiert".into(), true)
    );
    assert_eq!(
        opened(&UpdateStatus::ReadyToRestart(info.clone())),
        is(format!("Version {new} ist bereit"), false)
    );
    assert_eq!(
        opened(&nothing),
        None,
        "withdrawn, and the page goes as well"
    );
}
