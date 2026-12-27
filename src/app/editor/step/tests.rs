use super::super::testing::{editor, field, new_editor, system};
use super::*;
use crate::i18n::{Language, shown_in};
use crate::keepass::EntryField;
use crate::keepass::password_rule::{PasswordRule, RuleKind};
use zeroize::Zeroizing;

fn rule() -> PasswordRule {
    PasswordRule::new(RuleKind::Mixed)
}

fn entry(title: &str, url: &str) -> EntryDraft {
    EntryDraft {
        title: title.into(),
        url: url.into(),
        password: Zeroizing::new("in the file".into()),
        ..EntryDraft::default()
    }
}

fn cabin() -> EntryDraft {
    EntryDraft {
        custom_fields: vec![field("SSID", "Seven Gulls")],
        ..entry("Cabin", "")
    }
}

fn vpn(url: &str) -> EntryDraft {
    EntryDraft {
        custom_fields: vec![field("REMOTE_CLIENT", "Citrix")],
        ..entry("North", url)
    }
}

/// What is said before saving, in a vault that keeps no versions, and after
/// saving.
fn said(entry: &EntryDraft) -> [String; 3] {
    let mut editor = editor(entry);
    editor.roll_password(rule());
    let Some(AfterRoll::Kept { next, .. }) = editor.after_roll(true) else {
        panic!("the old one stays");
    };
    let Some(AfterRoll::Lost(lost)) = editor.after_roll(false) else {
        panic!("the old one is lost");
    };
    [next, lost, open_step(entry, true).text]
}

#[test]
fn it_says_where_else_the_password_has_to_change() {
    let website = "After saving, change it on the website too.";
    for (entry, before) in [
        (entry("Mail", "https://mail.example"), website),
        (entry("Mail", "mail.example"), website),
        (
            entry("Mail", ""),
            "After saving, change it where you sign in with it too.",
        ),
        (cabin(), "After saving, change it in the router too."),
        (
            entry("Database", "ssh://mw-db02.north.example:22"),
            "After saving, change it on mw-db02 too.",
        ),
        (
            vpn("vpn.north.example"),
            "After saving, change it on vpn.north.example too.",
        ),
        (
            vpn(""),
            "After saving, change it where you sign in with it too.",
        ),
        (
            system(),
            "After saving, change it in NHP 100 too, or it won’t work there.",
        ),
        // A name nobody can see is none.
        (
            EntryDraft {
                custom_fields: vec![
                    field("SAP_HOST", "sap.example"),
                    field("SAP_INSTANCE", "00"),
                ],
                ..entry("\u{200b}", "")
            },
            "After saving, change it in the SAP system too, or it won’t work there.",
        ),
    ] {
        assert_eq!(said(&entry)[0], before, "{} {}", entry.title, entry.url);
    }
}

#[test]
fn every_kind_has_its_sentences_in_german() {
    let kept = "Dieser Tresor hebt keine früheren Versionen auf. \
                Nach dem Sichern ist das bisherige Passwort weg, und vielleicht brauchst du es noch";
    let saved = "Das neue Passwort ist gesichert. Ändere es auch";
    for (entry, expected) in [
        (
            entry("Mail", "https://mail.example"),
            [
                "Ändere es nach dem Sichern auch auf der Website.".to_string(),
                format!("{kept} auf der Website."),
                format!("{saved} auf der Website."),
            ],
        ),
        (
            cabin(),
            [
                "Ändere es nach dem Sichern auch im Router.".to_string(),
                format!("{kept} im Router."),
                format!("{saved} im Router."),
            ],
        ),
        (
            entry("Mail", ""),
            [
                "Ändere es nach dem Sichern auch dort, wo du dich damit anmeldest.".to_string(),
                format!("{kept} dort, wo du dich damit anmeldest."),
                format!("{saved} dort, wo du dich damit anmeldest."),
            ],
        ),
        (
            entry("Database", "ssh://mw-db02:22"),
            [
                "Ändere es nach dem Sichern auch auf mw-db02.".to_string(),
                format!("{kept} auf mw-db02."),
                format!("{saved} auf mw-db02."),
            ],
        ),
        (
            system(),
            [
                "Ändere es nach dem Sichern auch in NHP 100, sonst gilt es dort nicht.".to_string(),
                format!("{kept} in NHP 100."),
                "NHP 100 kennt das neue Passwort noch nicht. \
                 Ändere es dort gleich, sonst scheitert das Anmelden."
                    .to_string(),
            ],
        ),
    ] {
        assert_eq!(shown_in::with(Language::German, || said(&entry)), expected);
    }
}

/// Only for an SAP system FerrisPass would send the password by itself, and a
/// few wrong tries can lock the user there.
#[test]
fn only_a_system_says_that_signing_in_has_to_wait() {
    assert!(open_step(&system(), false).signing_in.is_some());
    let mail = open_step(&entry("Mail", "https://mail.example"), true);
    assert_eq!((mail.signing_in, mail.has_previous), (None, true));
    assert!(!open_step(&system(), false).has_previous);
}

#[test]
fn nothing_is_said_unless_a_password_was_replaced_by_a_roll() {
    let mail = entry("Mail", "https://mail.example");
    let mut typed = editor(&mail);
    assert_eq!(typed.after_roll(true), None);
    typed.set_text(EntryField::Password, "typed");
    assert_eq!(typed.after_roll(true), None);

    let mut rolled = editor(&mail);
    rolled.roll_password(rule());
    assert!(rolled.after_roll(true).is_some());
    rolled.set_text(EntryField::Password, "typed");
    assert_eq!(rolled.after_roll(true), None);
    rolled.roll_password(rule());
    rolled.take_back(&EntryField::Password.into());
    assert_eq!(rolled.after_roll(true), None);

    // There is no other password anywhere yet, and nowhere to look for one.
    let mut new = new_editor(EditKind::Login);
    new.roll_password(rule());
    assert_eq!(new.after_roll(true), None);
    let mut had_none = editor(&EntryDraft {
        password: Zeroizing::default(),
        ..entry("Mail", "")
    });
    had_none.roll_password(rule());
    assert_eq!(had_none.after_roll(false), None);
}

/// It is told the same before and after saving, whatever kind is on screen.
#[test]
fn a_system_without_a_name_still_has_to_know_the_password() {
    let mut unnamed = system();
    unnamed.title = String::new();
    let [before, lost, after] = said(&unnamed);
    assert_eq!(
        before,
        "After saving, change it in the SAP system too, or it won’t work there."
    );
    assert!(lost.ends_with("you may still need it in the SAP system."));
    assert!(after.starts_with("The SAP system does not know the new password yet."));
    let german = shown_in::with(Language::German, || said(&unnamed));
    assert!(german[0].contains("auch im SAP-System, sonst"));
    assert!(german[2].starts_with("Das SAP-System kennt"));

    let mut as_login = editor(&system());
    as_login.set_kind(EditKind::Login);
    as_login.roll_password(rule());
    let Some(AfterRoll::Kept { next, .. }) = as_login.after_roll(true) else {
        panic!("the old one stays");
    };
    assert_eq!(next, said(&system())[0]);
}

#[test]
fn the_same_password_again_replaces_nothing() {
    let short = PasswordRule::new(RuleKind::Digits).with_length(4);
    let mut pin = entry("Door", "");
    let mut first = editor(&pin);
    first.roll_password(short);
    pin.password = first.fields().password.clone();
    let mut same = editor(&pin);
    // One in ten thousand is the one it had.
    while same.fields().password != pin.password || same.rolled().is_none() {
        same.roll_password(short);
    }
    assert_eq!(same.after_roll(true), None);
}

/// Somebody who enters an account they have had for years rolls a password the
/// website does not know. The entry may also have been there without one. After
/// saving nothing is left open: it may just as well be a new account.
#[test]
fn a_first_password_asks_whether_there_is_an_account_already() {
    for (language, question) in [
        (
            Language::English,
            "Do you already have an account there? Then change the password on the website too.",
        ),
        (
            Language::German,
            "Hast du dort schon ein Konto? Dann ändere das Passwort auch auf der Website.",
        ),
    ] {
        shown_in::with(language, || {
            let asks = Some(AfterRoll::New(question.into()));
            let new = new_editor(EditKind::Login);
            let without_one = editor(&EntryDraft {
                password: Zeroizing::default(),
                ..entry("Mail", "")
            });
            for mut first in [new, without_one] {
                first.set_text(EntryField::Url, "https://mail.example");
                assert_eq!(first.after_roll(true), None, "nothing is rolled");
                first.roll_password(rule());
                assert_eq!(first.after_roll(true), asks);
                assert_eq!(first.after_roll(false), asks, "nothing is lost either");
                assert!(!first.replaces_password(), "no step after saving");
                first.set_text(EntryField::Url, "ssh://mw-db02:22");
                assert_eq!(first.after_roll(true), None, "that is no website");
                first.set_text(EntryField::Url, "mail.example");
                assert_eq!(first.after_roll(true), asks);
                first.set_text(EntryField::Password, "typed");
                assert_eq!(first.after_roll(true), None);
            }
            let mut had_one = editor(&entry("Mail", "https://mail.example"));
            had_one.roll_password(rule());
            assert!(had_one.after_roll(true).is_some());
            assert_ne!(had_one.after_roll(true), asks);
        });
    }
}

#[test]
fn what_is_said_is_not_printed() {
    let server = entry("Database", "ssh://mw-db02.north.example:22");
    let mut rolled = editor(&server);
    rolled.roll_password(rule());
    let text = format!(
        "{:?} {:?} {:?}",
        rolled.after_roll(true),
        rolled.after_roll(false),
        open_step(&server, true)
    );
    assert!(text.contains("Kept") && !text.contains("mw-db02"));
}
