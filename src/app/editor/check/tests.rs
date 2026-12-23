use std::path::PathBuf;

use super::*;
use crate::app::AppState;
use crate::domain::{CustomField, VaultGroup, VaultSnapshot};
use crate::i18n::{Language, shown_in};
use crate::keepass::VaultDocument;
use crate::keepass::password_rule::{PasswordRule, RuleKind};
use zeroize::Zeroizing;

const KEY: &str = "JBSWY3DPEHPK3PXP";

fn field(key: &str, value: &str) -> CustomField {
    CustomField {
        key: key.into(),
        value: value.into(),
        protected: false,
    }
}

/// An SAP system that can be signed in to.
fn system() -> EntryDraft {
    EntryDraft {
        title: "NHP 100".into(),
        username: "nweiss".into(),
        password: Zeroizing::new("in the file".into()),
        custom_fields: vec![
            field(KEY_HOST, "sap.example.com"),
            field(KEY_INSTANCE, "00"),
        ],
        ..EntryDraft::default()
    }
}

fn editor(fields: &EntryDraft) -> EditSession {
    let mut document = VaultDocument::new(
        keepass::Database::new(),
        VaultSnapshot::new(VaultGroup::default()),
        "pw".into(),
        None,
    );
    let root = document.database().root().id().to_string();
    let entry = document.create_entry(&root, fields).expect("an entry");
    let mut state = AppState::default();
    state.open_for_test(PathBuf::from("/nonexistent/check.kdbx"), document);
    state.open_editor(&entry).expect("the entry")
}

fn new_editor(kind: EditKind) -> EditSession {
    let mut state = AppState::default();
    let document = VaultDocument::new(
        keepass::Database::new(),
        VaultSnapshot::new(VaultGroup::default()),
        "pw".into(),
        None,
    );
    let root = document.database().root().id().to_string();
    state.open_for_test(PathBuf::from("/nonexistent/check.kdbx"), document);
    state
        .open_new_editor(kind, &root)
        .expect("the vault is open")
}

fn german(line: &[LinePart]) -> String {
    line.iter().map(|part| part.text.as_str()).collect()
}

#[test]
fn a_system_number_is_two_digits_or_a_port() {
    let number = extra(KEY_INSTANCE);
    for (text, right) in [
        ("01", true),
        (" 01 ", true),
        ("3200", true),
        ("", true),
        ("1", false),
        ("320", false),
        ("32000", false),
        ("ab", false),
        ("٠١", false),
    ] {
        let mut editor = editor(&system());
        editor.set_text(&number, text);
        let expected = (!right).then_some(Wrong::SystemNumber);
        assert_eq!(editor.wrong(&number), expected, "{text:?}");
        let unready = expected.map(|wrong| Unready::Wrong(number.clone(), wrong));
        assert_eq!(editor.unready(), unready, "{text:?}");
    }
    // The same field of another entry is somebody's own, and anything goes.
    let mut login = new_editor(EditKind::Login);
    login.set_text(&EntryField::Title, "Mail");
    login.set_text(&number, "first");
    assert_eq!(login.wrong(&number), None);
    assert_eq!(login.unready(), None);
}

#[test]
fn a_key_a_code_and_anything_else_are_told_apart() {
    use OneTimeKey::{IsACode, Unusable, Usable};
    let link = |rest: &str| format!("otpauth://totp/Mail:alice?secret={rest}");
    for (raw, expected) in [
        ("", None),
        ("  \n", None),
        (KEY, Some(Usable)),
        ("jbsw y3dp ehpk 3pxp", Some(Usable)),
        ("JBSW-Y3DP-EHPK-3PXP", Some(Usable)),
        ("JBSWY3DPEHPK3PXPJBSWY3DPEE======", Some(Usable)),
        ("JBSWY3DPEHPK3PXPJBSWY3DPEE", Some(Usable)),
        (&link(KEY), Some(Usable)),
        (&link("JBSWY3DP&digits=8&period=60"), Some(Usable)),
        ("123456", Some(IsACode)),
        ("123 456", Some(IsACode)),
        ("12345678", Some(IsACode)),
        // Digits a key can have, so it would even give codes.
        ("234567", Some(IsACode)),
        ("password", Some(Unusable)),
        ("1234567", Some(Unusable)),
        ("this is no key at all, sorry", Some(Unusable)),
        ("https://mail.example/qr", Some(Unusable)),
        ("otpauth://totp/Mail:alice", Some(Unusable)),
        (&link(""), Some(Unusable)),
        (&link("not base 32!"), Some(Unusable)),
        (&link("JBSWY3DP&digits=64"), Some(Unusable)),
        (&link("JBSWY3DP&digits=0"), Some(Unusable)),
        (&link("JBSWY3DP&period=0"), Some(Unusable)),
        (
            "otpauth://hotp/Mail:alice?secret=JBSWY3DPEHPK3PXP&counter=1",
            Some(Unusable),
        ),
    ] {
        assert_eq!(check_one_time_key(raw), expected, "{raw:?}");
    }

    let code = EntryField::OneTimeCode;
    let mut editor = editor(&system());
    assert_eq!((editor.wrong(&code), editor.remark(&code)), (None, None));
    for (raw, wrong, remark) in [
        (KEY, None, Some(Remark::KeyRecognized)),
        ("123456", Some(Wrong::CodeNotKey), None),
        ("hello", Some(Wrong::NoKey), None),
        ("", None, None),
    ] {
        editor.set_text(&code, raw);
        assert_eq!(editor.wrong(&code), wrong, "{raw:?}");
        assert_eq!(editor.remark(&code), remark, "{raw:?}");
    }
}

/// An entry from somewhere else can have all of it, and its notes can still be
/// changed and saved.
#[test]
fn only_what_was_changed_is_judged() {
    let mut odd = system();
    odd.title = String::new();
    odd.otp = Zeroizing::new("123456".into());
    odd.password = Zeroizing::new("a&b".into());
    odd.custom_fields[1].value = "first".into();
    odd.custom_fields.push(field("SAP_SID", "NHP"));
    let mut editor = editor(&odd);
    assert_eq!(editor.kind(), EditKind::Sap);
    editor.set_text(&EntryField::Notes, "new");
    let number = extra(KEY_INSTANCE);
    for field in [&EntryField::OneTimeCode, &EntryField::Password, &number] {
        assert_eq!(editor.wrong(field), None, "{field:?}");
        assert_eq!(editor.remark(field), None, "{field:?}");
    }
    assert_eq!(editor.unready(), None);

    editor.set_text(&EntryField::OneTimeCode, "654321");
    let wrong = Unready::Wrong(EntryField::OneTimeCode, Wrong::CodeNotKey);
    assert_eq!(editor.unready(), Some(wrong));
}

#[test]
fn an_entry_needs_a_name_and_so_does_each_field() {
    let mut new = new_editor(EditKind::Login);
    assert_eq!(new.unready(), Some(Unready::NoName));
    new.set_text(&EntryField::Title, "  ");
    assert_eq!(new.unready(), Some(Unready::NoName));
    new.set_text(&EntryField::Title, "Mail");
    assert_eq!(new.unready(), None);
    let row = new.add_extra(field(" ", ""));
    assert_eq!(new.unready(), None, "nobody has filled it");
    new.set_extra(row, field(" ", "x"));
    assert_eq!(new.unready(), Some(Unready::NoFieldName(row)));

    let mut existing = editor(&system());
    existing.set_text(&EntryField::Title, "");
    assert_eq!(existing.unready(), Some(Unready::NoName));
}

/// The launch file has no escaping. Only SAP GUI is started with one, and only
/// with these values.
#[test]
fn a_sign_the_launch_file_cannot_carry_gets_a_remark() {
    let mut system = editor(&system());
    let launched = [
        EntryField::Password,
        EntryField::Username,
        extra(KEY_HOST),
        extra(KEY_CLIENT),
    ];
    for field in &launched {
        for (text, remark) in [
            ("a&b", Some(Remark::LaunchFile)),
            ("a=b", Some(Remark::LaunchFile)),
            ("ab", None),
        ] {
            system.set_text(field, text);
            assert_eq!(system.remark(field), remark, "{field:?}: {text}");
        }
        system.set_text(field, "a&b");
        assert_eq!(system.unready(), None, "it can be saved");
    }
    system.set_text(&EntryField::Notes, "a&b");
    assert_eq!(system.remark(&EntryField::Notes), None);
    let mut login = new_editor(EditKind::Login);
    login.set_text(&EntryField::Password, "a&b");
    assert_eq!(login.remark(&EntryField::Password), None);
}

#[test]
fn what_is_missing_to_sign_in_is_named_and_leads_there() {
    let mut new = new_editor(EditKind::Sap);
    let line = |editor: &EditSession| editor.sign_in_line().expect("a line");
    let in_german =
        |editor: &EditSession| shown_in::with(Language::German, || german(&line(editor)));
    assert_eq!(
        in_german(&new),
        "Zum Anmelden fehlen noch Systemnummer, Server und Passwort."
    );
    let parts = line(&new);
    let fields: Vec<_> = parts.iter().filter_map(|part| part.field.clone()).collect();
    assert_eq!(
        fields,
        [extra(KEY_INSTANCE), extra(KEY_HOST), EntryField::Password]
    );
    assert_eq!(parts[1].text, "system number");
    assert_eq!(parts[1].field, Some(extra(KEY_INSTANCE)));
    assert_eq!(parts[0].field, None);

    new.set_text(&extra(KEY_INSTANCE), "00");
    assert_eq!(
        in_german(&new),
        "Zum Anmelden fehlen noch Server und Passwort."
    );
    new.set_text(&extra(KEY_HOST), "  ");
    new.set_text(&EntryField::Password, "x");
    assert_eq!(in_german(&new), "Nur der Server fehlt noch zum Anmelden.");
    let alone = |field: EntryField| {
        let mut fields = system();
        fields.put(&field, None);
        let parts = line(&editor(&fields));
        let there: Vec<_> = parts.iter().filter(|part| part.field.is_some()).collect();
        assert_eq!(there.len(), 1, "{parts:?}");
        assert_eq!(there[0].field, Some(field));
        (german(&parts), there[0].text.clone())
    };
    let expected = [
        (
            extra(KEY_INSTANCE),
            "Signing in still needs the system number.",
            "system number",
        ),
        (
            extra(KEY_HOST),
            "Only the server is still missing to sign in.",
            "server",
        ),
        (
            EntryField::Password,
            "Only the password is still missing to sign in.",
            "password",
        ),
    ];
    for (field, sentence, name) in expected {
        assert_eq!(alone(field), (sentence.to_string(), name.to_string()));
    }

    for kind in [
        EditKind::Login,
        EditKind::Note,
        EditKind::Server,
        EditKind::Remote,
    ] {
        assert_eq!(new_editor(kind).sign_in_line(), None, "{kind:?}");
    }
}

/// It is said only when SAP GUI would really start with this: a new password
/// is not known to the system yet, and a value it can't be given stops it.
#[test]
fn everything_is_there_only_if_signing_in_works() {
    let ready = |editor: &EditSession| {
        let line = editor.sign_in_line().map(|line| german(&line));
        line.is_some_and(|line| line == "Everything is there to sign in.")
    };
    let changed = |field: EntryField, text: &str| {
        let mut editor = editor(&system());
        editor.set_text(&field, text);
        editor
    };
    assert!(ready(&editor(&system())));
    assert!(ready(&changed(EntryField::Notes, "x")));
    assert!(ready(&changed(EntryField::Username, "other")));
    assert!(!ready(&changed(EntryField::Password, "new")));
    assert!(!ready(&changed(extra(KEY_INSTANCE), "1")));
    assert!(!ready(&changed(EntryField::Username, "a&b")));
    let mut rolled = editor(&system());
    rolled.roll_password(PasswordRule::new(RuleKind::SapGui));
    assert_eq!(rolled.sign_in_line(), None);
    let mut odd = system();
    odd.password = Zeroizing::new("a=b".into());
    assert!(!ready(&editor(&odd)), "also one that was there before");
}

#[test]
fn every_judgement_has_its_sentence() {
    let texts = || {
        let wrong = [Wrong::SystemNumber, Wrong::CodeNotKey, Wrong::NoKey];
        let remarks = [Remark::KeyRecognized, Remark::LaunchFile];
        let mut texts: Vec<String> = wrong.into_iter().map(Wrong::text).collect();
        texts.extend(remarks.into_iter().map(Remark::text));
        texts
    };
    let mut english = texts();
    assert!(english[0].starts_with("Two digits"));
    assert!(english[1].starts_with("This is a code"));
    assert!(english[2].starts_with("That is not a key"));
    assert!(english[3].starts_with("Key recognized"));
    assert!(english[4].contains("& and ="));
    english.extend(shown_in::with(Language::German, texts));
    english.sort();
    english.dedup();
    assert_eq!(english.len(), 10);
}
