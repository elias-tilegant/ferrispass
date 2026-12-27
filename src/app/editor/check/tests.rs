use super::super::testing::{editor, field, new_editor, system};
use super::*;
use crate::app::kinds::{KEY_NUMBER, KEY_SSID};
use crate::i18n::{Language, shown_in};
use crate::keepass::EntryDraft;
use crate::keepass::password_rule::{PasswordRule, RuleKind};
use zeroize::Zeroizing;

const KEY: &str = "JBSWY3DPEHPK3PXP";

fn german(line: &[LinePart]) -> String {
    line.iter().map(|part| part.text.as_str()).collect()
}

#[test]
fn a_system_number_is_two_digits_or_a_port() {
    let number = extra(KEY_INSTANCE);
    for (at, (text, right)) in [
        ("01", true),
        (" 01 ", true),
        ("3200", true),
        ("", true),
        ("1", false),
        ("320", false),
        ("32000", false),
        ("ab", false),
        ("٠١", false),
    ]
    .into_iter()
    .enumerate()
    {
        let mut editor = editor(&system());
        editor.set_text(&number, text);
        let expected = (!right).then_some(Wrong::SystemNumber);
        assert_eq!(editor.wrong(&number), expected, "number {at}");
        let unready = expected.map(|wrong| Unready::Wrong(number.clone(), wrong));
        assert_eq!(editor.unready(), unready, "number {at}");
    }
    // The same field of another entry is somebody's own, and anything goes.
    let mut login = new_editor(EditKind::Login);
    login.set_text(EntryField::Title, "Mail");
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
        // Saved, each of them would be a key.
        ("---", Some(Unusable)),
        (" - = ", Some(Unusable)),
        ("====", Some(Unusable)),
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
        (&link("===="), Some(Unusable)),
        (&link("JBSWY3DP&digits=64"), Some(Unusable)),
        ("OTPAUTH://TOTP/Mail?secret=JBSWY3DPEHPK3PXP", Some(Usable)),
        ("otpauth://totp?secret=JBSWY3DPEHPK3PXP", Some(Usable)),
        (
            "otpauth://totp2/Mail?secret=JBSWY3DPEHPK3PXP",
            Some(Unusable),
        ),
        ("mailto://totp/Mail?secret=JBSWY3DPEHPK3PXP", Some(Unusable)),
        ("JBSWY3DPEHPK3PXP&digits=8", Some(Unusable)),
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
    editor.set_text(EntryField::Notes, "new");
    let number = extra(KEY_INSTANCE);
    for field in [&EntryField::OneTimeCode, &EntryField::Password, &number] {
        assert_eq!(editor.wrong(field), None, "{field:?}");
        assert_eq!(editor.remark(field), None, "{field:?}");
    }
    assert_eq!(editor.unready(), None);

    editor.set_text(EntryField::OneTimeCode, "654321");
    let wrong = Unready::Wrong(EntryField::OneTimeCode, Wrong::CodeNotKey);
    assert_eq!(editor.unready(), Some(wrong));
}

#[test]
fn an_entry_needs_a_name_and_so_does_each_field() {
    let mut new = new_editor(EditKind::Login);
    assert_eq!(new.unready(), Some(Unready::NoName));
    // The second one is a mark without a width.
    for blank in ["  ", "\u{200b}"] {
        new.set_text(EntryField::Title, blank);
        assert_eq!(new.unready(), Some(Unready::NoName), "{blank:?}");
    }
    new.set_text(EntryField::Title, "Mail");
    assert_eq!(new.unready(), None);
    let row = new.add_extra(field(" ", ""));
    assert_eq!(new.unready(), None, "nobody has filled it");
    for blank in [" ", "\u{200b}"] {
        new.set_extra(row, field(blank, "x"));
        assert_eq!(new.unready(), Some(Unready::NoFieldName(row)), "{blank:?}");
    }
    // The file would get a field that nobody can see.
    new.set_extra(row, field("\u{200b}", ""));
    assert_eq!(new.unready(), Some(Unready::NoFieldName(row)));

    // One that came from somewhere else stops nothing. It is not lost either.
    let mut database = keepass::Database::new();
    let mut root = database.root_mut();
    let mut entry = root.add_entry();
    entry.set_unprotected("Title", "Mail");
    entry.set_unprotected(" ", "x");
    entry.set_unprotected("\u{200b}", "");
    let id = entry.id().to_string();
    let mut odd = super::super::testing::editor_in(database, &id);
    assert_eq!(odd.fields().custom_fields.len(), 2);
    odd.set_text(EntryField::Notes, "new");
    assert_eq!(odd.unready(), None);
    assert_eq!(odd.changes(), [EntryField::Notes.into()]);
    // The same once more is somebody's own, and would be lost.
    let row = odd.add_extra(field(" ", "x"));
    assert_eq!(odd.unready(), Some(Unready::NoFieldName(row)));

    let mut existing = editor(&system());
    existing.set_text(&EntryField::Title, "");
    assert_eq!(existing.unready(), Some(Unready::NoName));
}

/// A save could only take the last of several fields with one name, and refuses
/// all of them. Until then every one of them counts, but none twice.
#[test]
fn a_field_under_a_name_that_is_there_counts() {
    let mut database = keepass::Database::new();
    let mut root = database.root_mut();
    let mut entry = root.add_entry();
    entry.set_unprotected("Title", "Mail");
    entry.set_unprotected("Room", "42");
    // Another program can write these two.
    entry.set_unprotected("Floor", "1");
    entry.set_unprotected("Floor ", "2");
    let id = entry.id().to_string();
    let open = || super::super::testing::editor_in(database.clone(), &id);
    let counts = |editor: &EditSession| (editor.changes().len(), editor.left_out());
    assert_eq!(counts(&open()), (0, 0));

    let cases: [(&[(&str, &str)], usize); 9] = [
        (&[("Garage", "1")], 1),
        (&[("Room", "7")], 1),
        (&[(" Room ", "7")], 1),
        (&[("Room", "42")], 1),
        (&[("Room", "7"), ("Room", "42")], 2),
        (&[("Garage", "1"), ("Garage", "2")], 2),
        (&[("Garage", ""), ("Garage", "")], 2),
        (&[("Garage", "1"), ("", "4711")], 2),
        (&[("Floor", "3")], 1),
    ];
    for (added, count) in cases {
        let mut editor = open();
        for (name, value) in added {
            editor.add_extra(field(name, value));
        }
        let (changes, left_out) = counts(&editor);
        assert_eq!(
            changes + left_out,
            count,
            "{added:?}: {changes}, {left_out}"
        );
    }
    // One of the two from the file gets another value.
    let mut editor = open();
    editor.set_text(EntryField::Extra("Floor ".into()), "3");
    assert_eq!(counts(&editor), (1, 0));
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
        let is_password = *field == EntryField::Password;
        let remark = if is_password {
            Remark::LaunchFile
        } else {
            Remark::LaunchValue
        };
        for (at, (text, remark)) in [
            ("a&b", Some(remark)),
            ("a=b", Some(remark)),
            ("a\nb", Some(remark)),
            ("ab", None),
        ]
        .into_iter()
        .enumerate()
        {
            system.set_text(field, text);
            assert_eq!(system.remark(field), remark, "{field:?}: number {at}");
        }
        system.set_text(field, "a&b");
        assert_eq!(system.unready(), None, "it can be saved");
    }
    system.set_text(EntryField::Notes, "a&b");
    assert_eq!(system.remark(&EntryField::Notes), None);
    // It is wrong anyway, and one sentence is enough.
    let number = extra(KEY_INSTANCE);
    system.set_text(&number, "0&");
    assert_eq!(system.wrong(&number), Some(Wrong::SystemNumber));
    assert_eq!(system.remark(&number), None);
    let mut login = new_editor(EditKind::Login);
    login.set_text(EntryField::Password, "a&b");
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

    new.set_text(extra(KEY_INSTANCE), "00");
    assert_eq!(
        in_german(&new),
        "Zum Anmelden fehlen noch Server und Passwort."
    );
    new.set_text(extra(KEY_HOST), "  ");
    new.set_text(EntryField::Password, "x");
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
    let german_name = shown_in::with(Language::German, || alone(extra(KEY_INSTANCE)));
    let sentence = "Zum Anmelden fehlt noch die Systemnummer.";
    assert_eq!(german_name, (sentence.into(), "Systemnummer".into()));
    let expected = [
        (
            extra(KEY_INSTANCE),
            "Signing in still needs the system number.",
            "system number",
        ),
        (
            extra(KEY_HOST),
            "To sign in, you still need the server.",
            "server",
        ),
        (
            EntryField::Password,
            "To sign in, you still need the password.",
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
        line.is_some_and(|line| line == "You have everything you need to sign in.")
    };
    let changed = |field: EntryField, text: &str| {
        let mut editor = editor(&system());
        editor.set_text(&field, text);
        editor
    };
    assert!(ready(&editor(&system())));
    assert!(ready(&changed(EntryField::Notes, "x")));
    assert!(ready(&changed(EntryField::Username, "other")));
    // Somebody who types it knows it, so it is the one that counts there.
    assert!(ready(&changed(EntryField::Password, "new")));
    let mut without = system();
    without.password = Zeroizing::default();
    let mut without = editor(&without);
    without.roll_password(PasswordRule::new(RuleKind::SapGui));
    assert!(
        ready(&without),
        "there is no old one it could be mixed up with"
    );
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
        let wrong = [
            Wrong::SystemNumber,
            Wrong::CodeNotKey,
            Wrong::NoKey,
            Wrong::Month,
        ];
        let remarks = [
            Remark::KeyRecognized,
            Remark::LaunchFile,
            Remark::LaunchValue,
            Remark::NetworkPassword,
        ];
        let mut texts: Vec<String> = wrong.into_iter().map(Wrong::text).collect();
        texts.extend(remarks.into_iter().map(Remark::text));
        texts
    };
    let mut english = texts();
    assert!(english[0].starts_with("Two digits"));
    assert!(english[1].starts_with("This is a code"));
    assert!(english[2].starts_with("That is not a key"));
    assert!(english[3].starts_with("Month and year"));
    assert!(english[4].starts_with("Key recognized"));
    assert!(english[5].contains("copies the password") && english[5].contains("& or ="));
    assert!(english[6].starts_with("With & or ="));
    assert!(english[7].contains("8 to 63"));
    english.extend(shown_in::with(Language::German, texts));
    english.sort();
    english.dedup();
    assert_eq!(english.len(), 16);
}

/// It is still a system once it is saved, so its values are still judged.
#[test]
fn another_kind_on_screen_does_not_let_a_wrong_number_through() {
    let mut nhp = editor(&system());
    nhp.set_text(extra(KEY_INSTANCE), "bad");
    nhp.set_text(EntryField::Password, "a&b");
    nhp.set_kind(EditKind::Login);
    assert_eq!(nhp.kind_after_saving(), EditKind::Sap);
    let wrong = Unready::Wrong(extra(KEY_INSTANCE), Wrong::SystemNumber);
    assert_eq!(nhp.unready(), Some(wrong));
    let remark = nhp.remark(&EntryField::Password);
    assert_eq!(remark, Some(Remark::LaunchFile));
}

/// A name with blanks around it is saved without them, and is the field of the
/// system then.
#[test]
fn blanks_around_a_name_hide_no_wrong_value() {
    let mut fields = system();
    fields.custom_fields.remove(1);
    let mut nhp = editor(&fields);
    nhp.set_text(EntryField::Title, "NHP 100");
    nhp.add_extra(field(&format!(" {KEY_INSTANCE} "), "bad"));
    let wrong = Unready::Wrong(extra(KEY_INSTANCE), Wrong::SystemNumber);
    assert_eq!(nhp.unready(), Some(wrong));
}

#[test]
fn a_card_is_not_saved_with_half_a_month() {
    let expires = EntryField::Expires;
    let mut card = new_editor(EditKind::Card);
    card.set_text(EntryField::Title, "Everyday");
    // Any card has a number, and nobody knows what they all look like.
    card.set_text(extra(KEY_NUMBER), "no. 7");
    assert_eq!(card.unready(), None);
    for (at, (typed, wrong)) in [
        ("1", true),
        ("11/2", true),
        ("13/29", true),
        ("11/29", false),
        ("", false),
    ]
    .into_iter()
    .enumerate()
    {
        card.set_text(&expires, typed);
        let wrong = wrong.then_some(Wrong::Month);
        assert_eq!(card.wrong(&expires), wrong, "number {at}");
        let unready = wrong.map(|wrong| Unready::Wrong(expires.clone(), wrong));
        assert_eq!(card.unready(), unready, "number {at}");
    }
    for key in [KEY_NUMBER, "CVV", "PIN"] {
        card.set_text(extra(key), "x");
        assert_eq!(card.wrong(&extra(key)), None, "{key}");
        assert_eq!(card.remark(&extra(key)), None, "{key}");
    }
}

#[test]
fn a_password_a_network_will_not_take_gets_a_remark() {
    let password = EntryField::Password;
    let network = |kind: &str| EntryDraft {
        title: "Cabin".into(),
        password: Zeroizing::new("old".into()),
        custom_fields: vec![field(KEY_SSID, "Seven Gulls"), field("Type", kind)],
        ..EntryDraft::default()
    };
    let key = "0123456789abcdefABCDEF".repeat(3)[..64].to_string();
    for (at, (kind, typed, fits)) in [
        ("WPA2", "1234567".to_string(), false),
        ("WPA2", "12345678".to_string(), true),
        ("WPA2", "x".repeat(63), true),
        ("WPA2", "x".repeat(64), false),
        ("WPA2", key, true),
        ("WPA2", String::new(), true),
        // Eight signs, whatever they take up.
        ("", "\u{fc}".repeat(8), true),
        ("", "\u{fc}".repeat(7), false),
        ("WEP", "abcde".to_string(), true),
        ("wep 128", "abcde".to_string(), true),
    ]
    .into_iter()
    .enumerate()
    {
        let mut cabin = editor(&network(kind));
        assert_eq!(cabin.remark(&password), None, "it was there before");
        cabin.set_text(&password, &typed);
        let remark = (!fits).then_some(Remark::NetworkPassword);
        assert_eq!(cabin.remark(&password), remark, "number {at}");
        // It may be right all the same, so nothing stops the save.
        assert_eq!(cabin.unready(), None);
        // It is still a network, whatever the form shows.
        cabin.set_kind(EditKind::Login);
        assert_eq!(cabin.remark(&password), remark, "number {at}");
    }
    let mut mail = new_editor(EditKind::Login);
    mail.set_text(&password, "short");
    assert_eq!(mail.remark(&password), None);
}

/// The date stays as it was, so a new password alone does not make the entry
/// valid again. That is said while it is so, and only then.
#[test]
fn an_expired_entry_with_a_new_password_is_still_expired() {
    let day = |text: &str| text.parse::<NaiveDateTime>().expect("a time");
    let expires = day("2026-03-14T22:59:59");
    let (before, after) = (day("2026-03-14T22:59:58"), day("2026-03-14T22:59:59"));
    let old = EntryDraft {
        title: "Mail".into(),
        password: Zeroizing::new("old".into()),
        expires: Some(expires),
        ..EntryDraft::default()
    };
    let is_said = |editor: &EditSession, now| editor.still_expired_at(now).is_some();
    let mut mail = editor(&old);
    assert!(!is_said(&mail, after), "nothing was changed");
    mail.set_text(EntryField::Username, "alice");
    assert!(!is_said(&mail, after), "not the password");
    mail.set_text(EntryField::Password, "typed");
    assert!(is_said(&mail, after));
    assert!(!is_said(&mail, before), "it is not over yet");
    assert!(mail.still_expired().is_some(), "today");
    assert_eq!(mail.fields().expires, Some(expires), "nothing is changed");

    mail.set_text(EntryField::Password, "");
    assert!(!is_said(&mail, after), "no password at all");
    mail.roll_password(PasswordRule::new(RuleKind::Mixed));
    let said = mail.still_expired_at(after).expect("it is said");
    let texts = [said.text, said.new_date, said.no_expiry];
    assert_eq!(
        texts,
        ["Still counts as expired", "New date", "Remove date"]
    );
    let german = shown_in::with(Language::German, || {
        let said = mail.still_expired_at(after).expect("it is said");
        [said.text, said.new_date, said.no_expiry]
    });
    let expected = ["Gilt noch als abgelaufen", "Neues Datum", "Datum entfernen"];
    assert_eq!(german, expected);

    // Each of the two buttons ends it, and so does going back.
    let mut dated = editor(&old);
    dated.set_text(EntryField::Password, "typed");
    dated.set_valid_until(chrono::NaiveDate::from_ymd_opt(2027, 3, 14));
    assert!(!is_said(&dated, after));
    dated.set_valid_until(None);
    assert!(!is_said(&dated, after));
    dated.take_back(&EntryField::Expires.into());
    assert!(is_said(&dated, after));
    dated.take_back(&EntryField::Password.into());
    assert!(!is_said(&dated, after));

    let mut new = new_editor(EditKind::Login);
    new.set_text(EntryField::Password, "typed");
    new.set_valid_until(Some(expires.date()));
    assert!(
        !is_said(&new, day("2027-01-01T00:00:00")),
        "somebody chose it"
    );
}
