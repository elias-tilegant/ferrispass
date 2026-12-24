use std::path::PathBuf;

use zeroize::Zeroizing;

use super::*;
use crate::i18n::Language;
use crate::i18n::shown_in::with;
use crate::keepass::password_rule::WordLanguage;

fn german<R>(what: impl FnOnce() -> R) -> R {
    with(Language::German, what)
}

fn start() -> FirstStart {
    let folders = Folders::new("/Users/anna".into(), true);
    let name = "Persönlich".to_string();
    FirstStart::new(folders, WordLanguage::German, name, Vec::new())
}

fn at_the_words() -> FirstStart {
    let mut start = start();
    start.new_vault();
    start.place_done(|_| false);
    start
}

/// With the words typed, but for those at the places in `wrong`.
fn typed(wrong: &[usize]) -> FirstStart {
    let mut start = at_the_words();
    let words = Zeroizing::new(start.words().unwrap().password().to_owned());
    start.words_done();
    let recall = start.recall_mut().unwrap();
    for (n, word) in words.split(' ').enumerate() {
        recall.go_to(n);
        recall.type_text(if wrong.contains(&n) { "nein" } else { word });
    }
    start
}

fn made(place: Place) -> FirstStart {
    let mut start = start();
    start.new_vault();
    start.choose_place(place);
    start.place_done(|_| false);
    let words = Zeroizing::new(start.words().unwrap().password().to_owned());
    start.words_done();
    start.recall_mut().unwrap().type_text(&words);
    let create = start.check().unwrap();
    start.made(&create.path, Ok(()));
    start
}

#[test]
fn the_dots_count_four_steps() {
    let steps = [
        (Step::Welcome, None),
        (Step::Place, Some(1)),
        (Step::Words, Some(2)),
        (Step::Own, Some(2)),
        (Step::Confirm, Some(3)),
        (Step::Sheet, Some(4)),
        (Step::Ready, None),
        (Step::Open, None),
    ];
    for (step, n) in steps {
        assert_eq!(dot(step), n);
    }
    assert_eq!(german(|| dot_spoken(2)), "Schritt 2 von 4");
}

#[test]
fn the_page_says_where_the_file_will_be() {
    let sentence = |place: Place| {
        let mut start = start();
        start.new_vault();
        start.choose_place(place);
        german(|| place_page(&start)).sentence.unwrap().to_string()
    };
    assert_eq!(
        sentence(Place::ThisMac),
        "Die Datei heißt Persönlich.kdbx und liegt in deinem Benutzerordner unter FerrisPass."
    );
    assert!(sentence(Place::ICloudDrive).contains("in iCloud Drive unter FerrisPass. Eine"));
    let drive = Folders::new("/Users/anna".into(), true);
    for (folder, said) in [
        ("/Volumes/STICK", "im Ordner STICK."),
        ("/Users/anna/Documents", "im Ordner Dokumente."),
        ("/Users/anna/Documents/Privat", "im Ordner Privat."),
        ("/Users/anna/Privat/Documents", "im Ordner Documents."),
        ("/Users/anna", "im Ordner Benutzerordner."),
    ] {
        let sentence = sentence(Place::Folder(folder.into()));
        assert!(sentence.ends_with(said), "{sentence}");
    }
    // The dialog can lead there as well, and then there is a copy too.
    let chosen = Place::Folder(drive.icloud_drive().join("Privat"));
    assert!(sentence(chosen).contains("in iCloud Drive unter Privat. Eine"));
}

#[test]
fn icloud_drive_is_offered_only_while_it_is_on() {
    let choices = |icloud_is_on| {
        let folders = Folders::new("/Users/anna".into(), icloud_is_on);
        let start = FirstStart::new(folders, WordLanguage::German, "a".into(), Vec::new());
        let choices = place_page(&start).choices;
        choices.iter().map(|it| it.what).collect::<Vec<_>>()
    };
    let (this_mac, icloud, other) = (ChoiceOf::ThisMac, ChoiceOf::ICloudDrive, ChoiceOf::Other);
    assert_eq!(choices(true), [this_mac, icloud, other]);
    assert_eq!(choices(false), [this_mac, other]);
}

#[test]
fn after_a_failure_the_button_makes_the_vault() {
    let mut start = typed(&[]);
    let create = start.check().unwrap();
    assert_eq!(german(|| confirm_page(&start)).button, "Wird angelegt ...");
    start.made(&create.path, Err(CreateError::NoRoom));
    let page = german(|| place_page(&start));
    assert_eq!(page.error.unwrap(), "Dort ist nicht genug Platz.");
    assert_eq!(page.button, "Tresor anlegen");
    start.type_name("");
    let page = german(|| place_page(&start));
    assert!(!page.can_go_on && page.sentence.is_none() && page.error.is_none());
}

#[test]
fn an_easy_password_gets_its_reason_and_a_way_out() {
    let mut start = at_the_words();
    start.make_up_own();
    let page = german(|| own_page(&start));
    assert_eq!(page.verdict, Verdict::Nothing);
    assert!(page.why_not.is_some());
    start.type_own("Sommer2026");
    let Verdict::Easy { said, why, .. } = german(|| own_page(&start)).verdict else {
        panic!("that is easy to guess");
    };
    assert_eq!(said, "Das wäre schnell erraten.");
    assert_eq!(
        why,
        "Ein Wort mit einer Jahreszahl probieren Programme als Erstes."
    );
    start.type_own("Regen tuba blechdach sieben");
    let page = own_page(&start);
    assert!(matches!(page.verdict, Verdict::Good(_)) && page.why_not.is_none());
}

#[test]
fn a_wrong_word_is_named() {
    let said = |wrong: &[usize]| {
        let mut start = typed(wrong);
        assert_eq!(german(|| confirm_page(&start)).why_not, None);
        assert!(start.check().is_none());
        let page = german(|| confirm_page(&start));
        assert_eq!(
            page.calm,
            "Schau ruhig noch mal nach. Es ist noch nichts angelegt."
        );
        (
            page.wrong.unwrap().to_string(),
            page.why_not.unwrap().to_string(),
        )
    };
    let words = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(
        said(&[2]),
        words(
            "Das dritte Wort war ein anderes.",
            "Das dritte Wort stimmt noch nicht"
        )
    );
    assert_eq!(
        said(&[0, 4]),
        words(
            "Das erste und das fünfte Wort waren andere.",
            "Einige Wörter stimmen noch nicht"
        )
    );
    assert_eq!(said(&[0, 1, 2]).0, "Mehrere Wörter waren andere.");
}

#[test]
fn an_own_password_has_one_field_and_a_sentence_of_its_own() {
    let mut start = at_the_words();
    start.make_up_own();
    start.type_own("Regen tuba blechdach sieben");
    start.own_done();
    let page = german(|| confirm_page(&start));
    assert!(page.fields.is_empty() && page.wrong.is_none());
    assert_eq!(page.why_not.unwrap(), "Hier steht noch nichts");
    start.recall_mut().unwrap().type_own("nein");
    start.check();
    let page = german(|| confirm_page(&start));
    assert_eq!(
        page.wrong.unwrap(),
        "Das war ein anderes. Schau ruhig noch mal nach."
    );
    assert_eq!(page.calm, "Noch ist nichts angelegt.");
    assert_eq!(page.why_not.unwrap(), "Das Passwort stimmt noch nicht");
}

#[test]
fn the_sheet_page_knows_where_the_vault_is() {
    let mut start = made(Place::ThisMac);
    let page = german(|| sheet_page(&start)).unwrap();
    assert_eq!(page.slip_vault, "FerrisPass, Tresor Persönlich");
    assert_eq!(page.slip_way, "Benutzerordner, FerrisPass");
    assert_eq!(page.to_copy.unwrap(), "Die fünf Wörter zum Abschreiben");
    assert!(!page.goes_on);
    start.sheet_is_out();
    start.lock();
    let page = sheet_page(&start).unwrap();
    assert!(page.goes_on && page.to_copy.is_none());

    let page = german(|| sheet_page(&made(Place::ICloudDrive))).unwrap();
    assert_eq!(page.slip_way, "iCloud Drive, FerrisPass");
    assert!(page.text.contains("Apple-Account"));
}

#[test]
fn the_last_sentence_is_true_for_every_place() {
    let text = |place| {
        german(|| ready_page(&made(place), true, false))
            .unwrap()
            .text
    };
    assert!(text(Place::ThisMac).contains("Persönlich liegt verschlüsselt auf diesem Mac."));
    assert!(text(Place::ICloudDrive).contains("in iCloud Drive,\nmit einer Kopie"));
    let stick = Place::Folder(PathBuf::from("/Volumes/STICK"));
    assert_eq!(
        text(stick),
        "Dein Tresor Persönlich liegt verschlüsselt im Ordner STICK."
    );
    let start = made(Place::ThisMac);
    assert!(ready_page(&start, true, false).unwrap().second.is_some());
    assert_eq!(ready_page(&start, false, false).unwrap().second, None);
    // A lock came before the page.
    let locked = german(|| ready_page(&start, true, true)).unwrap();
    assert_eq!(locked.text, text(Place::ThisMac));
    assert!(
        locked
            .second
            .unwrap()
            .starts_with("Er ist gerade gesperrt.")
    );
}

#[test]
fn an_existing_file_is_counted_and_the_old_format_named() {
    let text = |entries, folders, read_only| {
        let mut start = start();
        start.take_file(Path::new("/Users/anna/Documents/Alt.kdbx"));
        start.unlocked(Contents {
            entries,
            folders,
            sap_systems: 0,
            remote: 0,
            read_only,
        });
        german(|| ready_page(&start, true, false)).unwrap()
    };
    let page = text(214, 9, false);
    assert_eq!(
        page.text,
        "214 Einträge in 9 Ordnern. Die Datei ist unverändert."
    );
    assert!(page.second.unwrap().starts_with("Bearbeite sie nicht"));
    assert!(text(1, 1, false).text.starts_with("1 Eintrag in 1 Ordner."));
    assert!(text(3, 0, false).text.starts_with("3 Einträge. Die"));
    assert!(
        text(1, 0, true)
            .second
            .unwrap()
            .starts_with("Ansehen geht.")
    );

    let folders = Folders::new("/Users/anna".into(), true);
    let file = Path::new("/Users/anna/Documents/Alt.kdbx");
    assert_eq!(
        german(|| stays_there(file, &folders, false)),
        "Im Ordner Dokumente. Sie bleibt dort."
    );
    assert!(german(|| stays_there(file, &folders, true)).contains("Kopie kommt auf diesen Mac"));
}

#[test]
fn a_shared_vault_says_what_is_in_it_and_who_sees_it() {
    let page = |sap_systems, remote, read_only| {
        let mut start = start();
        start.join();
        start.joined(Path::new("/Users/anna/FerrisPass/Team.kdbx"));
        start.unlocked(Contents {
            entries: 214,
            folders: 9,
            sap_systems,
            remote,
            read_only,
        });
        german(|| ready_page(&start, true, false)).unwrap()
    };
    let all = page(23, 6, false);
    assert_eq!(
        all.text,
        "214 Einträge, darunter 23 SAP-Systeme und 6 Fernzugänge."
    );
    let second = "Was du änderst, sehen alle, die diesen Tresor benutzen.";
    assert_eq!(all.second.unwrap(), second);
    assert_eq!(
        page(1, 0, false).text,
        "214 Einträge, darunter 1 SAP-System."
    );
    assert_eq!(
        page(0, 1, false).text,
        "214 Einträge, darunter 1 Fernzugang."
    );
    // A family has neither, and the page does not speak of them.
    let none = page(0, 0, true);
    assert_eq!(none.text, "214 Einträge in 9 Ordnern.");
    assert!(none.second.unwrap().starts_with("Ansehen geht."));
}

#[test]
fn a_yubikey_is_named_only_after_a_wrong_password() {
    let wrong = UnlockFailure::WrongPassword { key_file: false };
    assert!(may_be_a_yubikey(&wrong).is_some());
    assert_eq!(may_be_a_yubikey(&UnlockFailure::FileMissing), None);
}

#[test]
fn the_keys_are_spelled_out_and_named_only_if_they_are_set_up() {
    let shortcut = |worked| Shortcut::Ready {
        held: ["Control", "Option", "Command"].map(String::from).to_vec(),
        key: "P".into(),
        signs: "⌃⌥⌘P".into(),
        worked,
    };
    assert_eq!(
        german(|| reach_page(&shortcut(false))).said,
        "Halt Control, Option und Command, dann tipp P.\nProbier es gleich aus."
    );
    let page = german(|| reach_page(&shortcut(true)));
    assert_eq!(page.said, "Genau so");
    assert!(page.works_everywhere.is_some());
    assert!(
        german(|| reach_page(&Shortcut::NotSetUp))
            .said
            .contains("Truhe")
    );
    assert!(german(|| first_entry_hint(&shortcut(false))).contains("⌃⌥⌘P"));
    assert!(!german(|| first_entry_hint(&Shortcut::NotSetUp)).contains('⌘'));
}
