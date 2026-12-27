use std::path::PathBuf;

use zeroize::Zeroizing;

use super::whole::{STRANGE, STRANGE_SHOWN, Texts, whole};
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
    start.place_done(|_| Ok(()));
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
    start.place_done(|_| Ok(()));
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
        "„Persönlich.kdbx“ liegt dann in deinem Benutzerordner unter „FerrisPass“."
    );
    assert!(sentence(Place::ICloudDrive).contains("in iCloud Drive im Ordner „FerrisPass“. Eine"));
    let drive = Folders::new("/Users/anna".into(), true);
    for (folder, said) in [
        ("/Volumes/STICK", "liegt dann im Ordner „STICK“."),
        ("/Users/anna/Documents", "liegt dann im Ordner „Dokumente“."),
        ("/Users/anna/Documents/Privat", "im Ordner „Privat“."),
        ("/Users/anna/Privat/Documents", "im Ordner „Documents“."),
        ("/Users/anna", "liegt dann in deinem Benutzerordner."),
        ("/", "liegt dann ganz oben auf diesem Mac."),
    ] {
        let sentence = sentence(Place::Folder(folder.into()));
        assert!(sentence.ends_with(said), "{sentence}");
    }
    // The dialog can lead there as well, and then there is a copy too.
    let chosen = Place::Folder(drive.icloud_drive().join("Privat"));
    assert!(sentence(chosen).contains("in iCloud Drive im Ordner „Privat“. Eine"));
    let at_the_top = Place::Folder(drive.icloud_drive().into());
    assert!(sentence(at_the_top).contains("liegt dann in iCloud Drive. Eine"));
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
    assert_eq!(german(|| confirm_page(&start)).button, "Wird angelegt …");
    start.made(&create.path, Err(CreateError::NoRoom));
    let page = german(|| place_page(&start));
    assert!((page.error.unwrap()).starts_with("Dort ist nicht genug Platz. Wähl"));
    assert_eq!(page.button, "Tresor anlegen");
    start.type_name("");
    let page = german(|| place_page(&start));
    assert_eq!(page.why_not.unwrap(), "Der Tresor braucht noch einen Namen");
    assert!(page.sentence.is_none() && page.error.is_none());
}

/// What did not work comes with what to do about it, and the page does not say
/// in the same breath that the file will be there.
#[test]
fn what_went_wrong_says_what_to_do() {
    let page = |failure| {
        let mut start = typed(&[]);
        let create = start.check().unwrap();
        start.made(&create.path, Err(failure));
        let page = german(|| place_page(&start));
        assert_eq!(page.sentence, None, "{failure:?}");
        page.error.unwrap().to_string()
    };
    assert!(
        page(CreateError::NameTaken).ends_with("Nimm einen anderen Namen oder einen anderen Ort.")
    );
    assert_eq!(
        page(CreateError::NotAllowed),
        "FerrisPass darf in deinem Benutzerordner unter „FerrisPass“ keine Datei anlegen. \
         Wähl einen anderen Ort."
    );
    assert!(page(CreateError::NoRoom).contains("Wähl einen anderen Ort"));
    assert!(page(CreateError::FolderMissing).contains("Wähl"));
}

/// Nobody can convert a file that belongs to somebody else.
#[test]
fn a_shared_vault_that_is_only_shown_is_not_sent_to_another_app() {
    let mut start = start();
    start.join();
    start.joined(Path::new("/Users/anna/FerrisPass/Team.kdbx"));
    start.unlocked(Contents {
        entries: 214,
        folders: 9,
        sap_systems: 0,
        remote: 0,
        read_only: true,
    });
    let second = german(|| ready_page(&start, false, false).unwrap())
        .second
        .unwrap();
    assert!(!second.contains("KeePassXC"));
    assert!(second.contains("die Person, der er gehört"), "{second}");
}

/// A name can be made of signs that are never shown.
#[test]
fn a_name_that_cannot_be_shown_leaves_no_hole() {
    let folders = Folders::new("/Users/anna".into(), true);
    let file = Path::new("/Users/anna/\u{202e}/\u{202e}.kdbx");
    assert_eq!(german(|| vault_name(file)), "Tresor ohne Namen");
    let said = german(|| new_file_sentence(file, &folders));
    assert_eq!(said, "„.kdbx“ liegt dann in einem Ordner ohne Namen.");
    for unseen in ["\u{202e}", "\u{200b}", "\u{3164} ", "\u{200d}\u{fe0f}"] {
        let folder = Path::new("/Users/anna").join(unseen);
        let file = folder.join("Haus.kdbx");
        assert_eq!(german(|| way(&file, &folders)), "Benutzerordner");
        let said = german(|| new_file_sentence(&file, &folders));
        assert_eq!(said, "„Haus.kdbx“ liegt dann in einem Ordner ohne Namen.");
        let mut start = start();
        start.take_file(&folder);
        let said = german(|| file_trouble(&start)).unwrap();
        assert!(said.starts_with("Das ist keine KeePass-Datei"), "{said}");
    }
}

#[test]
fn an_easy_password_gets_its_reason_and_a_way_out() {
    let mut start = at_the_words();
    start.make_up_own();
    let page = german(|| own_page(&start));
    assert_eq!(page.verdict, Verdict::Nothing);
    assert_eq!(page.why_not.unwrap(), "Hier steht noch nichts");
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
        for (n, (_, mark)) in page.fields.iter().enumerate() {
            let says = german(|| page.says(*mark)).expect("a mark");
            match wrong.contains(&n) {
                true => assert_eq!(Some(says), page.wrong),
                false => assert_eq!(says, "Dieses Wort stimmt"),
            }
        }
        assert_eq!(page.says(Mark::None), None);
        assert_eq!(
            page.calm.unwrap(),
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
        "Das ist nicht das Passwort, das du gewählt hast. Schau ruhig noch mal nach."
    );
    assert_eq!(page.calm.unwrap(), "Noch ist nichts angelegt.");
    assert_eq!(page.why_not.unwrap(), "Das Passwort stimmt noch nicht");
}

#[test]
fn the_sheet_page_knows_where_the_vault_is() {
    let mut start = made(Place::ThisMac);
    let page = german(|| sheet_page(&start)).unwrap();
    assert_eq!(page.slip_vault, "FerrisPass, Tresor Persönlich");
    assert_eq!(page.slip_way, "Benutzerordner, FerrisPass");
    assert_eq!(page.to_copy.unwrap(), "Die fünf Wörter zum Abschreiben");
    assert!(!page.goes_on && page.cleared.is_none());
    start.sheet_is_out();
    start.lock();
    let page = german(|| sheet_page(&start)).unwrap();
    assert!(page.goes_on && page.to_copy.is_none());
    assert!(page.cleared.unwrap().starts_with("Beim Sperren hat"));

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
    assert!(text(Place::ThisMac).contains("„Persönlich“ liegt verschlüsselt auf diesem Mac."));
    assert!(text(Place::ICloudDrive).contains("in iCloud Drive,\nmit einer Kopie"));
    let stick = Place::Folder(PathBuf::from("/Volumes/STICK"));
    assert_eq!(
        text(stick),
        "Dein Tresor „Persönlich“ liegt verschlüsselt im Ordner „STICK“."
    );
    let start = made(Place::ThisMac);
    assert!(ready_page(&start, true, false).unwrap().second.is_some());
    assert_eq!(ready_page(&start, false, false).unwrap().second, None);
    // A lock came before the page.
    let page = german(|| ready_page(&start, true, true)).unwrap();
    assert_eq!((page.text, page.second), (text(Place::ThisMac), None));
    let locked = page.locked.unwrap();
    assert!(locked.starts_with("Der Tresor ist gerade gesperrt."));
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
    let old = text(1, 0, true).second.unwrap();
    assert!(old.starts_with("Du kannst die Datei ansehen."));

    let folders = Folders::new("/Users/anna".into(), true);
    let file = Path::new("/Users/anna/Documents/Alt.kdbx");
    assert_eq!(
        german(|| stays_there(file, &folders, false)),
        "Sie liegt im Ordner „Dokumente“ und bleibt dort."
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
    let second = none.second.unwrap();
    assert!(second.starts_with("FerrisPass kann dir diesen Tresor nur zeigen."));
}

#[test]
fn a_yubikey_is_named_only_after_a_wrong_password() {
    let wrong = UnlockFailure::WrongPassword { key_file: false };
    assert!(may_be_a_yubikey(&wrong).is_some());
    assert_eq!(may_be_a_yubikey(&UnlockFailure::FileMissing), None);
    // The page names the key file, and that comes first.
    let with_a_key_file = UnlockFailure::WrongPassword { key_file: true };
    assert_eq!(may_be_a_yubikey(&with_a_key_file), None);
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
        german(|| reach_page(&shortcut(false), true)).said,
        "Per Schnellzugriff kommst du überall an deine Passwörter.\n\
         Halt Control, Option und Command gedrückt und tipp P."
    );
    let page = german(|| reach_page(&shortcut(true), true));
    assert_eq!(page.said, "Genau so");
    assert!(page.works_everywhere.is_some());
    let does_the_same = "Die Truhe öffnet den Schnellzugriff auch.".into();
    assert_eq!(page.menu_bar, Some(does_the_same));
    // Without a shortcut there is nothing it could do as well.
    let alone = german(|| reach_page(&Shortcut::NotSetUp, true));
    assert!(alone.said.contains("Truhe"));
    let does_it = "Die Truhe öffnet den Schnellzugriff.".into();
    assert_eq!(alone.menu_bar, Some(does_it));
    for has_icon in [true, false] {
        let hint = german(|| first_entry_hint(&shortcut(false), has_icon));
        assert!(hint.expect("the shortcut").contains("⌃⌥⌘P"));
        let hint = german(|| first_entry_hint(&Shortcut::NotSetUp, has_icon));
        assert_eq!(hint.is_some_and(|hint| hint.contains("Truhe")), has_icon);
    }
}

// ------------------------------------------ every page with every fact --

const FAILURES: [CreateError; 8] = [
    CreateError::NameTaken,
    CreateError::IsOpen,
    CreateError::FileMissing,
    CreateError::NotAllowed,
    CreateError::NoRoom,
    CreateError::FolderMissing,
    CreateError::NotReadable,
    CreateError::Other,
];

fn places() -> Vec<Place> {
    let drive = Folders::new("/Users/anna".into(), true);
    let drive = drive.icloud_drive().to_path_buf();
    let folder = |path: &str| Place::Folder(path.into());
    vec![
        Place::ThisMac,
        Place::ICloudDrive,
        Place::Folder(drive.join(STRANGE)),
        Place::Folder(drive),
        folder("/"),
        folder("/Volumes/STICK"),
        folder("/Users/anna"),
        folder("/Users/anna/FerrisPass"),
        folder("/Users/anna/Documents"),
        folder(&format!("/Users/anna/{STRANGE}")),
        folder("/Users/anna/\u{202e}"),
    ]
}

/// What can stand in a sentence and came from outside, or from the person.
const NAMES: [&str; 4] = [STRANGE_SHOWN, "STICK", "Documents", "Dokumente"];

fn goes_to_icloud(start: &FirstStart, file: &Path) -> bool {
    start.folders().way_to(file).0 == Start::ICloudDrive
}

/// [`whole`], and whether `said` is on the page exactly if `fact` holds.
struct Page(Texts, String);

impl Page {
    fn new(about: impl std::fmt::Debug, texts: impl Fn() -> Texts) -> Self {
        Self(whole(&NAMES, texts), format!("{about:?}"))
    }

    #[track_caller]
    fn says(&self, said: &str, fact: bool) {
        assert_eq!(self.0.has(said), fact, "{said:?}: {} {:#?}", self.1, self.0);
    }
}

#[test]
fn the_page_of_the_place_is_right_with_every_fact() {
    for place in places() {
        for name in ["", STRANGE, "Persönlich"] {
            for failure in [None].into_iter().chain(FAILURES.map(Some)) {
                for makes in [false, true] {
                    // Without a name nothing is made, and only after a failure
                    // it is made from this page.
                    if failure.is_some() && name.is_empty() || makes && failure.is_none() {
                        continue;
                    }
                    let mut start = start();
                    start.new_vault();
                    start.type_name(name);
                    start.choose_place(place.clone());
                    if let Some(failure) = failure {
                        start.place_done(|_| Ok(()));
                        let words = Zeroizing::new(start.words().unwrap().password().to_owned());
                        start.words_done();
                        start.recall_mut().unwrap().type_text(&words);
                        let create = start.check().unwrap();
                        start.made(&create.path, Err(failure));
                    }
                    if makes {
                        start.place_done(|_| Ok(())).expect("it is made again");
                    }
                    let page = Page::new((&place, name, failure, makes), || {
                        let page = place_page(&start);
                        let mut texts = Texts::default();
                        for choice in page.choices {
                            texts.say([choice.title, choice.text]);
                        }
                        texts.say(page.sentence).say(page.error).say(page.why_not);
                        texts.say([page.button]);
                        texts
                    });
                    let file = start.new_file();
                    let failure = start.failure();
                    let will_be = file.is_some() && failure.is_none();
                    page.says("will be", will_be);
                    page.says("still needs a name", file.is_none());
                    let copied = file.is_some_and(|file| goes_to_icloud(&start, &file));
                    page.says("An encrypted copy will be kept", copied && will_be);
                    page.says(
                        "This folder is gone",
                        failure == Some(CreateError::FolderMissing),
                    );
                    page.says("Creating", start.is_making());
                }
            }
        }
    }
}

#[test]
fn the_page_of_an_own_password_is_right_with_every_verdict() {
    let typed = [
        ("", false),
        ("Sommer2026", false),
        ("regen", false),
        ("24.12.2026", false),
        ("qwertzuiop", false),
        ("Regen tuba blechdach sieben", true),
    ];
    for (at, (password, is_good)) in typed.into_iter().enumerate() {
        let mut start = at_the_words();
        start.make_up_own();
        start.type_own(password);
        let page = Page::new(at, || {
            let page = own_page(&start);
            let mut texts = Texts::default();
            texts.say([tr!("start.password.nobody_resets")]);
            match page.verdict {
                Verdict::Nothing => {}
                Verdict::Good(said) => drop(texts.say([said])),
                Verdict::Easy {
                    said,
                    why,
                    what_helps,
                } => drop(texts.say([said, why, what_helps])),
            }
            texts.say(page.why_not);
            texts
        });
        page.says("hard to guess", is_good);
        page.says("too easy", !is_good && !password.is_empty());
        page.says("Nothing has been typed", password.is_empty());
    }
}

#[test]
fn the_page_for_typing_from_memory_is_right_with_every_fact() {
    let own = |typed: &str| {
        let mut start = at_the_words();
        start.make_up_own();
        start.type_own("Regen tuba blechdach sieben");
        start.own_done();
        start.recall_mut().unwrap().type_own(typed);
        start
    };
    let mut starts = vec![own(""), own("nein"), own("Regen tuba blechdach sieben")];
    for wrong in 0..32 {
        let wrong: Vec<usize> = (0..WORDS).filter(|n| wrong >> n & 1 == 1).collect();
        starts.push(typed(&wrong));
    }
    for start in &mut starts {
        for is_checked in [false, true] {
            if is_checked {
                start.check();
            }
            let recall = start.recall();
            let is_wrong = !recall.wrong().is_empty() || recall.own_was_wrong();
            let page = Page::new((start.takes_own(), recall.wrong()), || {
                let page = confirm_page(start);
                let mut texts = Texts::default();
                texts.say([page.instruction, page.button]);
                texts.say(page.wrong).say(page.calm).say(page.why_not);
                texts.show(page.fields.into_iter().map(|(name, _)| name));
                texts
            });
            page.says("othing has been created yet", !start.is_making());
            page.says("Creating", start.is_making());
            let own = start.takes_own();
            page.says("not the password you chose", is_wrong && own);
            page.says("different", is_wrong && !own);
            page.says("not right yet", is_wrong);
            page.says(
                "Nothing has been typed",
                start.takes_own() && !recall.is_complete() && !is_wrong,
            );
        }
    }
}

#[test]
fn the_page_of_the_sheet_is_right_with_every_fact() {
    for place in places() {
        for (is_out, has_failed, is_locked) in (0..8).map(|n| (n & 1 > 0, n & 2 > 0, n & 4 > 0)) {
            let mut start = made(place.clone());
            if is_out {
                start.sheet_is_out();
            }
            if has_failed {
                start.pdf_saved(false);
            }
            if is_locked {
                start.lock();
            }
            let page = Page::new((&place, is_out, has_failed, is_locked), || {
                let page = sheet_page(&start).unwrap();
                assert_eq!(page.goes_on, is_out);
                let mut texts = Texts::default();
                texts.say([page.text, tr!("start.sheet.not_printed")]);
                texts.say(page.to_copy).say(page.cleared).say(page.error);
                texts.show([page.slip_vault, page.slip_way]);
                texts
            });
            page.says("to copy down", !is_locked);
            page.says("Write it down from memory", is_locked);
            page.says("could not be saved", has_failed);
            let file = start.vault().unwrap().file();
            page.says("Apple Account", goes_to_icloud(&start, file));
            // Whatever the place is.
            page.says("can reset", true);
            page.says("by hand", true);
            // Many people have no printer.
            page.says("any piece of paper", true);
            page.says("Print", false);
            // What the page shows is gone after it, so nothing on it says that
            // there is a later.
            page.says("later", false);
        }
    }
}

#[test]
fn the_page_at_the_end_is_right_with_every_fact() {
    let texts = |start: &FirstStart, has_sensor, is_locked| {
        let page = ready_page(start, has_sensor, is_locked).unwrap();
        let mut texts = Texts::default();
        texts.say([page.title, page.text]);
        texts.say(page.second).say(page.locked);
        texts
    };
    for (has_sensor, is_locked) in (0..4).map(|n| (n & 1 > 0, n & 2 > 0)) {
        for place in places() {
            let start = made(place.clone());
            let about = (&place, has_sensor, is_locked);
            let page = Page::new(about, || texts(&start, has_sensor, is_locked));
            page.says("Touch ID", has_sensor && !is_locked);
            page.says("locked right now", is_locked);
            let in_icloud = goes_to_icloud(&start, start.vault().unwrap().file());
            page.says("in iCloud Drive", in_icloud);
            page.says("copy on this Mac", in_icloud);
        }
        for n in 0..64 {
            let bit = |at: u32| n >> at & 1 == 1;
            let (shared, read_only) = (bit(0), bit(1));
            let contents = Contents {
                entries: 1 + 40 * usize::from(bit(2)),
                folders: usize::from(bit(3)),
                sap_systems: usize::from(bit(4)),
                remote: 2 * usize::from(bit(5)),
                read_only,
            };
            let mut start = start();
            if shared {
                start.join();
                start.joined(Path::new("/Users/anna/FerrisPass/Team.kdbx"));
            } else {
                start.take_file(Path::new("/Users/anna/Documents/Alt.kdbx"));
            }
            start.unlocked(contents);
            let about = (contents, shared, has_sensor, is_locked);
            let page = Page::new(about, || texts(&start, has_sensor, is_locked));
            page.says("Touch ID", false);
            page.says("locked right now", is_locked);
            page.says("You can view the file", read_only && !shared);
            page.says("can only show you", read_only && shared);
            page.says("sees what you change", shared && !read_only);
            page.says("in another app", !shared && !read_only);
            page.says("SAP", shared && contents.sap_systems > 0);
            page.says("remote access", shared && contents.remote > 0);
        }
    }
}

#[test]
fn a_file_that_is_there_is_named_in_quotation_marks() {
    let folders = Folders::new("/Users/anna".into(), true);
    for place in places() {
        let Some(folder) = folders.folder(&place) else {
            continue;
        };
        let file = folder.join(format!("{STRANGE}.kdbx"));
        for through_a_copy in [false, true] {
            let page = Page::new(&file, || {
                let mut texts = Texts::default();
                texts.say([stays_there(&file, &folders, through_a_copy)]);
                texts.show([way(&file, &folders)]);
                texts
            });
            page.says("stays there", true);
            page.says("an encrypted copy", through_a_copy);
        }
        for ending in ["kdbx", "pdf"] {
            let mut start = start();
            start.take_file(&file.with_extension(ending));
            start.not_fetched();
            let page = Page::new(&file, || {
                let mut texts = Texts::default();
                texts.say(file_trouble(&start));
                texts
            });
            page.says("is not a vault", ending == "pdf");
            let from_icloud = goes_to_icloud(&start, &file);
            page.says("from iCloud Drive", ending == "kdbx" && from_icloud);
            page.says("can’t reach the file", ending == "kdbx" && !from_icloud);
        }
    }
}

#[test]
fn the_last_page_is_right_with_every_shortcut() {
    let ready = |worked| Shortcut::Ready {
        held: vec!["Control".into()],
        key: "P".into(),
        signs: "⌃P".into(),
        worked,
    };
    let shortcuts = [ready(false), ready(true), Shortcut::NotSetUp, Shortcut::Off];
    for (shortcut, has_icon) in shortcuts.iter().flat_map(|it| [(it, true), (it, false)]) {
        let page = Page::new((shortcut, has_icon), || {
            let page = reach_page(shortcut, has_icon);
            let mut texts = Texts::default();
            texts
                .say([page.said])
                .say(page.menu_bar)
                .say(page.works_everywhere);
            texts
        });
        let is_set_up = matches!(shortcut, Shortcut::Ready { .. });
        let failed = *shortcut == Shortcut::NotSetUp;
        page.says("opens Quick Access too", is_set_up && has_icon);
        page.says("could not be set up", failed && has_icon);
        page.says("has no shortcut", !is_set_up && !(failed && has_icon));
        page.says("try it", false);
        page.says("Hold down", *shortcut == ready(false));
        // Nothing speaks of a chest that is not there.
        if !has_icon {
            page.says("chest", false);
        }
    }
}
