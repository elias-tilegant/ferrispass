use super::*;
use crate::autotype::ParseError;
use crate::i18n::{Language, shown_in};

const ENTRY: &str = "Zq entry of the vault";
const WINDOW: &str = "Zq letter to the doctor";

fn front(title: &str, browser: bool) -> ForegroundInfo {
    ForegroundInfo {
        pid: 1,
        app_name: "Zq app in front".into(),
        window_title: title.into(),
        browser,
    }
}

/// Every way a run can end, except the one that ends without a word.
fn every_end() -> Vec<Outcome> {
    let entry_title = ENTRY.to_string();
    vec![
        Outcome::Typed {
            entry_title: entry_title.clone(),
        },
        Outcome::NoForeground,
        Outcome::SelfForeground,
        Outcome::NotTrusted,
        Outcome::VaultLocked,
        Outcome::NoMatch,
        Outcome::SeveralMatches,
        Outcome::EntryGone,
        Outcome::HeldBackInBrowser,
        Outcome::NoPassword,
        Outcome::AutoTypeDisabled { entry_title },
        Outcome::BadSequence(ParseError::UnknownToken(ENTRY.into())),
        Outcome::TypingFailed(ENTRY.into()),
        Outcome::FocusChanged {
            app_name: "Mail".into(),
        },
        Outcome::FocusChanged {
            app_name: String::new(),
        },
    ]
}

/// Everything the display can say.
fn everything() -> Vec<Said> {
    let mut all = vec![
        Said::Starts(3),
        Said::Starts(1),
        Said::PasswordToPaste,
        Said::Not(Why::QuickAccessIsOpen),
        Said::Not(Why::NotSetUp),
    ];
    for front in [front(WINDOW, false), front(WINDOW, true), front(" ", false)] {
        for end in every_end() {
            let said = Said::of(&end, &front).expect("words");
            if !all.contains(&said) {
                all.push(said);
            }
        }
    }
    all
}

/// No name of an entry, no title of a window and no word of an error, also not
/// where something is printed for whoever looks for a bug.
#[test]
fn nothing_out_of_a_vault_or_a_window_gets_in() {
    for language in [Language::English, Language::German] {
        shown_in::with(language, || {
            for said in everything() {
                let texts = format!("{} {said:?}", said.whole());
                for hidden in [ENTRY, WINDOW, "Zq"] {
                    assert!(!texts.contains(hidden), "{texts}");
                }
            }
        });
    }
}

/// Each end reads differently from each other, in both languages, and says
/// what helps unless it went well.
#[test]
fn every_end_has_words_of_its_own() {
    let all = everything();
    assert_eq!(
        all.len(),
        2 + 1 + 2 + 15 + 2,
        "in a browser and without a title"
    );
    for language in [Language::English, Language::German] {
        shown_in::with(language, || {
            let mut heads: Vec<_> = all.iter().map(Said::what).collect();
            heads.sort();
            heads.dedup();
            assert_eq!(heads.len(), all.len(), "{heads:?}");
            for said in &all {
                assert_eq!(said.helps().is_none(), *said == Said::Typed, "{said:?}");
            }
        });
    }
    let front = front(WINDOW, false);
    assert_eq!(Said::of(&Outcome::Cancelled, &front), None);
}

/// A button opens what the sentence beside it names, and there is none where
/// neither quick access nor the settings help.
#[test]
fn a_button_is_there_only_if_it_helps() {
    for said in everything() {
        let whole = said.whole();
        match said.help() {
            Some(Help::Settings) => assert!(whole.contains("settings"), "{whole}"),
            Some(Help::QuickAccess) => assert!(!whole.contains("settings"), "{whole}"),
            None => assert!(
                !said.is_a_failure()
                    || matches!(
                        said,
                        Said::Not(
                            Why::NoWindow | Why::OwnWindow | Why::QuickAccessIsOpen | Why::NotSetUp
                        )
                    ),
                "{whole}"
            ),
        }
        if whole.contains("in Quick Access") || whole.contains("In Quick Access") {
            assert_eq!(said.help(), Some(Help::QuickAccess), "{whole}");
        }
    }
}

/// After ⇧⌘T nothing was compared: somebody picked the entry. What can come of
/// that as well does not speak of one that fits.
#[test]
fn a_picked_entry_is_not_called_one_that_fits() {
    for (language, fits) in [
        (Language::English, &["fits", "matches"][..]),
        (Language::German, &["passt", "passend"][..]),
    ] {
        shown_in::with(language, || {
            let mut all = [Why::NoPassword, Why::TurnedOff, Why::EntryGone]
                .map(|why| Said::Not(why).whole())
                .to_vec();
            all.push(tr!("typing.no_password"));
            all.push(tr!("typing.entry_gone"));
            for words in all {
                assert!(!fits.iter().any(|fits| words.contains(fits)), "{words}");
            }
        });
    }
}

#[test]
fn the_name_of_an_app_is_one_short_line() {
    let name = |name: &str| AppName::of(name).map(|name| name.0.to_string());
    assert_eq!(
        name(" SAP\n Logon\u{0} 770 ").as_deref(),
        Some("SAP Logon 770")
    );
    assert_eq!(name(" \n\t"), None);
    let long = name(&"ä".repeat(1_000_000)).expect("a name");
    assert_eq!(long, format!("{}…", "ä".repeat(NAME_CHARS)));
    let words = name(&"ab ".repeat(100)).expect("a name");
    assert_eq!(words.chars().count(), NAME_CHARS + 1);
}
