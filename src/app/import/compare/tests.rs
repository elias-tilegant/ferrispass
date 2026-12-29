//! A made-up vault. No message prints a value of an entry.

use chrono::{DateTime, NaiveDateTime};
use proptest::prelude::*;
use tempfile::TempDir;

use super::super::exports::read;
use super::*;
use crate::keepass::VaultDocument;
use crate::keepass::create::create_vault;

const APPLE: &str = "Title,URL,Username,Password,Notes,OTPAuth\n";
const CODE: &str = "otpauth://totp?secret=GEZDGNBVGY3TQOJQ&period=30";

fn now() -> NaiveDateTime {
    let now = DateTime::from_timestamp(1_600_000_000, 0);
    now.expect("a time").naive_utc()
}

fn vault() -> (VaultDocument, TempDir) {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("Work.kdbx");
    let doc = create_vault(&path, "Work", "pw".to_string().into());
    (doc.expect("a vault"), folder)
}

fn rows(head: &str, rows: &[&str]) -> Vec<NewEntry> {
    let text = format!("{head}{}\n", rows.join("\n"));
    match read(text.as_bytes(), now()) {
        Ok(export) => export.entries,
        Err(why) => panic!("it is not read: {why:?}"),
    }
}

/// How `file` stands to a vault with `held` in it.
#[track_caller]
fn standings(held: &[&str], file: &[&str]) -> Vec<Standing> {
    let (mut doc, _folder) = vault();
    let added = doc.add_entries(None, &rows(APPLE, held));
    added.expect("they are added");
    compare(&rows(APPLE, file), &doc.held_entries())
}

/// Without the entry it is about.
fn part(standing: &Standing) -> Option<Part> {
    match standing {
        Standing::Different(_, part) => Some(*part),
        Standing::There(_) | Standing::New => None,
    }
}

#[test]
fn what_the_vault_has_is_there() {
    let held = [
        "Bank,https://bank.example/login,nora,pw,A note,",
        "Mail,https://mail.example,nora,pw,,otpauth://totp/Mail:nora?secret=GEZDGNBVGY3TQOJQ&issuer=Mail",
    ];
    let same = format!("Mail,https://mail.example,nora,pw,,{CODE}");
    let file = [
        "Another title,https://www.bank.example,nora,pw,,",
        "Bank,https://bank.example,nora,pw,A note,",
        "Bank,https://bank.example,nora,,,",
        &same,
    ];
    let standings = standings(&held, &file);
    let there = |standing: &&Standing| matches!(standing, Standing::There(_));
    assert_eq!(standings.iter().filter(there).count(), standings.len());
}

#[test]
fn another_password_is_kept_and_named() {
    let held = ["Bank,https://bank.example,nora,pw,A note,"];
    let code = format!("Bank,https://bank.example,nora,pw,A note,{CODE}");
    let other = "Bank,https://bank.example,nora,pw,A note,otpauth://hotp?secret=GEZDGNBV";
    for (file, new) in [
        (
            "Bank,https://bank.example,nora,other,A note,",
            Part::Password,
        ),
        (
            "Bank,https://bank.example,nora,pw,Another note,",
            Part::Note,
        ),
        (
            "Bank,https://bank.example,nora,other,Another note,",
            Part::Password,
        ),
        (&code, Part::Code),
        (other, Part::Code),
    ] {
        let standings = standings(&held, &[file]);
        assert_eq!(standings.len(), 1);
        assert_eq!(part(&standings[0]), Some(new));
    }
}

#[test]
fn another_login_is_new() {
    let held = [
        "Bank,https://bank.example,nora,pw,,",
        "Router,,admin,pw,,",
        ",,,pw of nobody,,",
    ];
    for file in [
        "Bank,https://bank.example,jonas,pw,,",
        "Bank,https://bank.example:8443,nora,pw,,",
        "Bank,https://shop.example,nora,pw,,",
        // Without an address the title says what it is for.
        "Disk station,,admin,pw,,",
        "Router,http://192.0.2.1,admin,pw,,",
        // Nothing says what these two are for, so they have nothing in common.
        ",,,another pw,,",
    ] {
        assert_eq!(standings(&held, &[file]), [Standing::New], "{file}");
    }
    let router = standings(&held, &["Router,,admin,other,,"]);
    assert_eq!(part(&router[0]), Some(Part::Password));
}

/// The vault has two for the login already, the second from an import.
#[test]
fn the_one_that_says_all_of_it_counts() {
    let held = [
        "Bank,https://bank.example,nora,old,,",
        "Bank,https://bank.example,nora,pw,A note,",
    ];
    let same = standings(&held, &["Bank,https://bank.example,nora,pw,A note,"]);
    assert!(matches!(same[0], Standing::There(_)));
    let nearest = standings(&held, &["Bank,https://bank.example,nora,pw,Another,"]);
    assert_eq!(part(&nearest[0]), Some(Part::Note));
}

#[test]
fn what_is_in_the_trash_does_not_count() {
    let (mut doc, _folder) = vault();
    let bank = rows(APPLE, &["Bank,https://bank.example,nora,pw,,"]);
    doc.add_entries(None, &bank).expect("it is added");
    let id = doc.snapshot().live_entries()[0].id.clone();
    doc.delete_entry(&id).expect("it is in the Trash");
    assert_eq!(compare(&bank, &doc.held_entries()), [Standing::New]);
}

/// One an import of KeePassXC has made: the address as Chrome writes it.
#[test]
fn an_app_is_found_however_its_address_is_written() {
    let (mut doc, _folder) = vault();
    let mut bank = rows(APPLE, &["Bank,https://bank.example,nora,pw,,"]);
    bank[0].draft.url = "android://aGFzaA==@example.game.mobile/".into();
    doc.add_entries(None, &bank).expect("it is added");
    let file = rows(
        "name,url,username,password,note\n",
        &[",android://b3RoZXI=@example.game.mobile/,nora,pw,"],
    );
    let standings = compare(&file, &doc.held_entries());
    assert!(matches!(standings[..], [Standing::There(_)]));
}

/// The name of an app is no host, even if it reads like one with `www.` or
/// `id.` in front.
#[test]
fn an_app_is_no_website() {
    const CHROME: &str = "name,url,username,password,note\n";
    let held = [
        ",https://bank.example,nora,pw,",
        ",android://aGFzaA==@my.bank.example/,nora,pw,",
    ];
    let (mut doc, _folder) = vault();
    doc.add_entries(None, &rows(CHROME, &held))
        .expect("they are added");
    let mut other = rows(CHROME, &[",android://aGFzaA==@id.bank.example/,nora,pw,"]);
    assert_eq!(compare(&other, &doc.held_entries()), [Standing::New]);
    // Other programs may write it in large letters.
    other[0].draft.url = "AndroidApp://id.bank.example".into();
    assert_eq!(compare(&other, &doc.held_entries()), [Standing::New]);
}

/// Otherwise one entry with many addresses would count as many entries.
#[test]
fn an_entry_is_at_each_place_once() {
    let more = [
        ("KP2A_URL", "https://shop.example"),
        ("KP2A_URL_1", "https://www.bank.example"),
    ];
    let more = more.map(|(key, value)| CustomField {
        key: key.into(),
        value: value.into(),
        protected: false,
    });
    let places = recognised_by("https://bank.example", &more, "Bank");
    assert_eq!(places.len(), 2);
}

/// After the first thousand of one login nobody looks for an equal one. It
/// comes in a second time then, and is not lost.
#[test]
fn the_work_for_one_login_has_an_end() {
    let row = |n: usize| format!("Site,https://site.example,nora,pw {n},,");
    let held: Vec<String> = (0..=MOST_OF_ONE_LOGIN).map(row).collect();
    let held: Vec<&str> = held.iter().map(String::as_str).collect();
    // With one title for all, the vault has them in any order.
    let standings = standings(&held, &held);
    let added = standings.iter().filter_map(part);
    assert!(added.eq([Part::Password]));
}

/// Few values, so that rows often have something in common, and all that is
/// special somewhere: spaces, signs no file holds, apps, codes nobody can use.
fn row() -> impl Strategy<Value = String> {
    let title = prop::sample::select(vec![
        "",
        "Bank",
        " Bank ",
        "bank.example (nora)",
        "Untitled",
    ]);
    let address = prop::sample::select(vec![
        "",
        "https://bank.example",
        "https://www.bank.example/login",
        "http://shop.example:81",
        "android://aGFzaA==@example.bank.mobile/",
        "android://aGFzaA==@id.bank.example/",
        "no address",
    ]);
    let user = prop::sample::select(vec!["", "nora", " nora", "Nora", "no\u{1}ra"]);
    let password = prop::sample::select(vec!["", "pw", "p\u{1}w", " "]);
    let note = prop::sample::select(vec!["", "A note", "\"two\r\nlines\"", " ", "\u{b}"]);
    let code = prop::sample::select(vec![
        "",
        CODE,
        "otpauth://hotp?secret=GEZDGNBV",
        "12\u{1}34",
    ]);
    (title, address, user, password, note, code)
        .prop_map(|(a, b, c, d, e, f)| [a, b, c, d, e, f].join(","))
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 64,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn the_same_file_twice_adds_nothing(mut file in prop::collection::vec(row(), 1..12)) {
        // One row is there for certain, or the file has nothing for a vault.
        file.push("Mail,https://mail.example,nora,pw,,".into());
        let file: Vec<&str> = file.iter().map(String::as_str).collect();
        let entries = rows(APPLE, &file);
        let (mut doc, _folder) = vault();
        doc.add_entries(Some("Imported"), &entries).expect("they are added");
        let there = |standing: &Standing| matches!(standing, Standing::There(_));
        prop_assert!(compare(&entries, &doc.held_entries()).iter().all(there));
    }

    /// Every row is in an entry with its password, its user, its note, its code,
    /// its address, and its title if it has one.
    #[test]
    fn nothing_of_a_file_is_lost(mut file in prop::collection::vec(row(), 1..12)) {
        file.push("Mail,https://mail.example,nora,pw,,".into());
        let all: Vec<&str> = file.iter().map(String::as_str).collect();
        let all = rows(APPLE, &all);
        for row in &file {
            let text = format!("{APPLE}{row}\n");
            let Ok(alone) = read(text.as_bytes(), now()) else {
                continue;
            };
            let alone = &alone.entries[0].draft;
            let has_title = !row.starts_with(',');
            let has_it = |entry: &NewEntry| {
                let draft = &entry.draft;
                let fields = &draft.custom_fields;
                let more = fields.iter().map(|field| &field.value);
                let mut addresses = std::iter::once(&draft.url).chain(more);
                let mut codes = alone.custom_fields.iter();
                draft.password == alone.password
                    && (!has_title || draft.title == alone.title)
                    && draft.username.trim() == alone.username.trim()
                    && (alone.notes.is_empty() || draft.notes == alone.notes)
                    && codes.all(|code| fields.contains(code))
                    && (alone.otp.is_empty() || draft.otp == alone.otp)
                    && addresses.any(|address| *address == alone.url)
            };
            prop_assert!(all.iter().any(has_it));
        }
    }
}
