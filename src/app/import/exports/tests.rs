//! The files here are made up. No message prints a value of one.

use std::time::Duration;

use crate::keepass::one_time_code_at;

use super::*;

const CHROME: &str = "name,url,username,password,note\n";
const APPLE: &str = "Title,URL,Username,Password,Notes,OTPAuth\n";
const FIREFOX: &str = "\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\
                       \"guid\",\"timeCreated\",\"timeLastUsed\",\"timePasswordChanged\"\r\n";

fn day(number: i64) -> NaiveDateTime {
    let day = DateTime::from_timestamp(1_600_000_000 + number * 86_400, 0);
    day.expect("a day").naive_utc()
}

#[track_caller]
fn export(head: &str, rows: &str) -> Export {
    match read(format!("{head}{rows}").as_bytes(), day(0)) {
        Ok(export) => export,
        Err(why) => panic!("it is not read: {why:?}"),
    }
}

fn refused(text: impl AsRef<[u8]>) -> Option<Unreadable> {
    read(text.as_ref(), day(0)).err()
}

/// Title, address, user, password and note of each entry.
fn plain(export: &Export) -> Vec<[&str; 5]> {
    let entries = export.entries.iter().map(|entry| &entry.draft);
    let plain = entries.map(|it| [&it.title, &it.url, &it.username, &*it.password, &it.notes]);
    plain.map(|values| values.map(String::as_str)).collect()
}

fn more_addresses(entry: &NewEntry) -> Vec<(&str, &str)> {
    let fields = entry.draft.custom_fields.iter();
    fields
        .map(|field| (field.key.as_str(), field.value.as_str()))
        .collect()
}

#[test]
fn a_file_of_chrome() {
    let export = export(
        CHROME,
        "bank.example,https://bank.example/login,nora,\"a,\"\"b\",\"first\nsecond\"\n\
         ,https://www.shop.example/,nora,pw,\n",
    );
    assert_eq!(export.layout, Layout::Chromium);
    let bank = [
        "bank.example",
        "https://bank.example/login",
        "nora",
        "a,\"b",
        "first\nsecond",
    ];
    let shop = [
        "www.shop.example",
        "https://www.shop.example/",
        "nora",
        "pw",
        "",
    ];
    assert!(plain(&export) == [bank, shop]);
    // Nothing in the file says when.
    let times = export.entries.iter().map(|it| (it.created, it.changed));
    assert!(times.eq([(None, None), (None, None)]));
}

#[test]
fn a_file_from_before_the_notes() {
    let export = export(
        "name,url,username,password\n",
        "Bank,https://bank.example,nora,pw\n",
    );
    assert_eq!(export.layout, Layout::Chromium);
    assert_eq!(export.entries.len(), 1);
}

#[test]
fn a_file_of_apple_passwords() {
    let export = export(
        APPLE,
        "bank.example (nora),https://bank.example/,nora,pw,A note,\n\
         Router (cellar),http://192.0.2.1/,admin,pw,,\n",
    );
    assert_eq!(export.layout, Layout::ApplePasswords);
    let bank = [
        "bank.example",
        "https://bank.example/",
        "nora",
        "pw",
        "A note",
    ];
    // What is in brackets here is not the user.
    let router = ["Router (cellar)", "http://192.0.2.1/", "admin", "pw", ""];
    assert!(plain(&export) == [bank, router]);
}

#[test]
fn a_code_from_apple_passwords_works() {
    // As Apple writes it, without a label.
    let code =
        "otpauth://totp?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&algorithm=SHA1&digits=6&period=30";
    let export = export(
        APPLE,
        &format!("Bank,https://bank.example,nora,pw,,{code}\n"),
    );
    let key = &export.entries[0].draft.otp;
    // The first example in RFC 6238, with six digits.
    let shown = one_time_code_at(key, Duration::from_secs(59)).expect("it gives codes");
    let digits: String = shown.code.chars().filter(char::is_ascii_digit).collect();
    assert_eq!(digits, "287082");
    assert_eq!(export.unusable_codes, 0);
}

#[test]
fn a_code_nobody_can_use_is_not_lost() {
    let export = export(
        APPLE,
        "Bank,https://bank.example,nora,pw,A note,otpauth://hotp?secret=GEZDGNBV\n",
    );
    let draft = &export.entries[0].draft;
    assert!(draft.otp.is_empty() && draft.notes == "A note");
    let field = &draft.custom_fields[0];
    assert!(field.protected && field.key == OTHER_CODE);
    assert!(field.value == "otpauth://hotp?secret=GEZDGNBV");
    assert_eq!(export.unusable_codes, 1);
}

#[test]
fn a_file_of_firefox_brings_its_dates() {
    let (created, changed) = (day(-900), day(-400));
    let row = format!(
        "\"https://bank.example\",\"nora\",\"pw\",,\"https://bank.example\",\"{{1}}\",\"{}123\",\"1\",\"{}999\"",
        created.and_utc().timestamp(),
        changed.and_utc().timestamp(),
    );
    let export = export(FIREFOX, &row);
    assert_eq!(export.layout, Layout::Firefox);
    let bank = ["bank.example", "https://bank.example", "nora", "pw", ""];
    assert!(plain(&export) == [bank]);
    assert_eq!(export.entries[0].created, Some(created));
    assert_eq!(export.entries[0].changed, Some(changed));
}

#[test]
fn a_time_that_cannot_be_right_is_none() {
    let tomorrow = day(1).and_utc().timestamp_millis().to_string();
    let last = i64::MAX.to_string();
    let early = (FIRST_YEAR * 1000 - 1).to_string();
    for value in ["", "0", "yesterday", "-5", &early, &tomorrow, &last] {
        assert_eq!(time(value, day(0)), None, "{value}");
    }
    assert!(time(&(FIRST_YEAR * 1000).to_string(), day(0)).is_some());
    let now = day(0).and_utc().timestamp_millis();
    assert_eq!(time(&now.to_string(), day(0)), Some(day(0)));
}

#[test]
fn the_keys_of_firefox_sync_never_get_in() {
    let export = export(
        FIREFOX,
        "\"chrome://FirefoxAccounts\",\"0f\",\"{\"\"kSync\"\":1}\",\"Firefox Accounts credentials\",,\"{1}\",\"1\",\"1\",\"1\"\r\n\
         \"https://bank.example\",\"nora\",\"pw\",,\"\",\"{2}\",\"1\",\"1\",\"1\"",
    );
    assert!(export.had_sync_keys);
    assert_eq!(export.entries.len(), 1);
    assert!(export.entries[0].draft.title == "bank.example");
}

/// Somebody moved from Firefox to another browser, and the keys moved too.
#[test]
fn the_keys_of_firefox_sync_stay_out_of_any_file() {
    for head in [CHROME, APPLE] {
        let last = if head == APPLE { "," } else { "" };
        let rows = format!(
            "Firefox,chrome://FirefoxAccounts/,0f,\"{{\"\"kSync\"\":1}}\",{last}\n\
             Bank,https://bank.example,nora,pw,{last}\n"
        );
        let export = export(head, &rows);
        assert!(export.had_sync_keys);
        assert_eq!(export.entries.len(), 1);
    }
}

#[test]
fn the_addresses_of_one_login_are_one_entry() {
    let export = export(
        CHROME,
        "bank.example,https://bank.example/,nora,pw,\n\
         accounts.bank.example,https://accounts.bank.example/,nora,pw,A note\n\
         www.bank.example,https://www.bank.example/,nora,pw,\n\
         bank.example,https://bank.example/,nora,pw,\n",
    );
    assert_eq!(export.entries.len(), 1);
    let entry = &export.entries[0];
    assert!(entry.draft.url == "https://bank.example/");
    assert!(entry.draft.notes == "A note");
    let more = [
        ("KP2A_URL", "https://accounts.bank.example/"),
        ("KP2A_URL_1", "https://www.bank.example/"),
    ];
    assert!(more_addresses(entry) == more);
}

#[test]
fn two_rows_of_one_login_are_as_old_as_the_older_one() {
    let row = |created: i64, changed: i64| {
        let [created, changed] = [created, changed].map(|at| match at {
            0 => 0,
            at => day(at).and_utc().timestamp_millis(),
        });
        format!("https://bank.example,nora,pw,,,{{1}},{created},1,{changed}\r\n")
    };
    let times = |rows: [String; 2]| {
        let export = export(FIREFOX, &rows.concat());
        assert_eq!(export.entries.len(), 1);
        (export.entries[0].created, export.entries[0].changed)
    };
    let older = (Some(day(-900)), Some(day(-400)));
    assert_eq!(times([row(-900, -400), row(-800, -300)]), older);
    assert_eq!(times([row(-800, -300), row(-900, -400)]), older);
    // One of them does not say when it was made, so nobody can. But the
    // password was there on the day the other one names.
    let half = (None, Some(day(-300)));
    assert_eq!(times([row(-900, 0), row(0, -300)]), half);
    assert_eq!(times([row(0, -300), row(-900, 0)]), half);
}

#[test]
fn what_differs_stays_apart() {
    let rows = [
        "Bank,https://bank.example,nora,pw,one",
        "Bank,https://bank.example,nora,pw,two",
        "Bank,https://bank.example,nora,other,one",
        "Bank,https://bank.example,Nora,pw,one",
        "Bank,https://bank.example:8443,nora,pw,one",
        "Bank,https://shop.example,nora,pw,one",
    ];
    let export = export(CHROME, &rows.join("\n"));
    assert_eq!(export.entries.len(), rows.len());
}

#[test]
fn a_title_somebody_chose_is_not_lost() {
    let titles = |head: &str, rows: &str| {
        let entries = export(head, rows).entries.into_iter();
        let titles = entries.map(|entry| entry.draft.title.clone());
        titles.collect::<Vec<_>>()
    };
    let late = titles(
        CHROME,
        ",https://www.bank.example/,nora,pw,\nMy bank,https://bank.example/,nora,pw,\n",
    );
    assert!(late == ["My bank"]);
    // Chrome makes a name out of the address, so another one says nothing.
    let made = titles(
        CHROME,
        "bank.example,https://bank.example/,nora,pw,\n\
         www.bank.example,https://www.bank.example/,nora,pw,\n",
    );
    assert!(made == ["bank.example"]);
    // In Apple Passwords people write it.
    let chosen = titles(
        APPLE,
        "My bank (nora),https://bank.example/,nora,pw,,\n\
         Shared bank,https://bank.example/,nora,pw,,\n\
         My bank,https://www.bank.example/,nora,pw,,\n",
    );
    assert!(chosen == ["My bank", "Shared bank"]);
}

#[test]
fn an_app_joins_the_nearest_website() {
    let export = export(
        CHROME,
        "example.bank,https://example.bank/,nora,pw,One\n\
         mail.example.bank,https://mail.example.bank/,nora,pw,Two\n\
         Mail,android://aGFzaA==@bank.example.mail/,nora,pw,\n",
    );
    assert_eq!(export.entries.len(), 2);
    let app = ("KP2A_URL", "androidapp://bank.example.mail");
    assert!(more_addresses(&export.entries[1]) == [app]);
}

#[test]
fn an_app_joins_the_website_of_its_maker_only() {
    let export = export(
        CHROME,
        "Bank,android://aGFzaA==@example.bank.mobile/,nora,pw,\n\
         Game,android://aGFzaA==@example.game.mobile/,nora,pw,\n\
         ,android://aGFzaA==@example.shop.mobile/,nora,pw,\n\
         bank.example,https://www.bank.example/,nora,pw,\n\
         shop.example,https://shop.example/,nora,another,\n",
    );
    let titles: Vec<&str> = plain(&export).iter().map(|entry| entry[0]).collect();
    let expected = [
        "bank.example",
        "shop.example",
        "Game",
        "example.shop.mobile",
    ];
    assert!(titles == expected);
    let app = ("KP2A_URL", "androidapp://example.bank.mobile");
    assert!(more_addresses(&export.entries[0]) == [app]);
    assert!(export.entries[2].draft.url == "androidapp://example.game.mobile");
}

#[test]
fn a_row_with_nothing_to_keep_is_counted() {
    let export = export(
        CHROME,
        "Bank,https://bank.example,,,\nMail,https://mail.example,nora,,\n",
    );
    assert_eq!(export.empty_rows, 1);
    // A passkey can leave such a row. The user is worth keeping.
    assert_eq!(export.entries.len(), 1);
}

#[test]
fn a_column_nobody_knows_stops_it() {
    // KeePassXC, LastPass and Dashlane: folders and codes would be lost.
    for head in [
        "\"Group\",\"Title\",\"Username\",\"Password\",\"URL\",\"Notes\",\"TOTP\"",
        "url,username,password,totp,extra,name,grouping,fav",
        "username,username2,title,password,note,url,category,otpSecret",
        "folder,favorite,type,name,login_uri,login_username,login_password",
        "Title,URL,Username,Password,Notes,OTPAuth,Folder",
        "name,url,username,password,password",
    ] {
        let text = format!("{head}\n");
        assert_eq!(refused(text), Some(Unreadable::AnotherProgram), "{head}");
    }
}

#[test]
fn a_file_without_passwords() {
    let files = [
        "",
        "\n\n",
        "Name,Street,City\nNora,High Street,Kiel\n",
        CHROME,
        "name,url,username,password\nBank,https://bank.example,,\n",
    ];
    for text in files {
        assert_eq!(refused(text), Some(Unreadable::NoPasswords), "{text:?}");
    }
    let only_sync = "\"chrome://FirefoxAccounts\",\"0f\",\"{}\",,,\"{1}\",\"1\",\"1\",\"1\"";
    let only_sync = refused(format!("{FIREFOX}{only_sync}"));
    assert_eq!(only_sync, Some(Unreadable::NoPasswords));
    assert_eq!(refused([0xff, 0xfe, b'a', 0]), Some(Unreadable::NotText));
}

#[test]
fn a_file_that_was_cut_off_brings_nothing() {
    let at = |line| Some(Unreadable::Damaged(Damaged { line }));
    let whole = "Bank,https://bank.example,nora,pw,\n";
    for cut in [
        "Mail,https://mail.example,no",
        "Mail,\"https",
        "Mail",
        "\"\"",
    ] {
        assert_eq!(refused(format!("{CHROME}{whole}{cut}")), at(3), "{cut}");
    }
    let more = format!("{CHROME}{whole}Mail,https://mail.example,nora,pw,,more\n");
    assert_eq!(refused(more), at(3));
}

#[test]
fn a_file_can_be_too_large() {
    let row = "a,b,c,d,\n";
    let rows = format!("{CHROME}{}", row.repeat(MAX_ROWS + 1));
    assert_eq!(refused(rows), Some(Unreadable::TooLarge));
    assert_eq!(
        refused(vec![b' '; MAX_BYTES + 1]),
        Some(Unreadable::TooLarge)
    );
}

/// A file made to keep the app busy: every row has to be compared with all
/// before it. What comes after the first thousand stays apart, and is not lost.
#[test]
fn the_work_for_one_login_has_an_end() {
    let row = |n: usize| format!("Site,https://site.example,nora,pw {n},\n");
    let mut rows: String = (0..=MOST_OF_ONE_LOGIN).map(row).collect();
    rows.push_str(&row(0));
    rows.push_str(&row(MOST_OF_ONE_LOGIN));
    assert_eq!(export(CHROME, &rows).entries.len(), MOST_OF_ONE_LOGIN + 2);

    let row = |n: usize| format!("Site,https://site.example/{n},nora,pw,\n");
    let rows: String = (0..MOST_OF_ONE_LOGIN + 5).map(row).collect();
    let export = export(CHROME, &rows);
    let addresses = export.entries.iter();
    let addresses = addresses.map(|entry| 1 + more_addresses(entry).len());
    assert!(addresses.eq([MOST_OF_ONE_LOGIN + 1, 4]));
}

#[test]
fn an_error_never_quotes_the_file() {
    let secret = "correct horse";
    let texts = [
        format!("{CHROME}Bank,https://bank.example,nora,\"{secret}"),
        format!("{CHROME}Bank,https://bank.example,nora,{secret}"),
        format!("password,{secret}\n"),
        secret.to_string(),
    ];
    for text in texts {
        let why = refused(text).expect("it is refused");
        assert!(!format!("{why:?}").contains("horse"));
    }
}
