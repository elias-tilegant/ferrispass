//! A save takes what is typed in a field, also while the cursor is still in it.

use super::*;
use crate::app::kinds::{KEY_CVV, KEY_HOLDER, KEY_LINE, KEY_NUMBER, KEY_PIN, KEY_SID, KEY_SSID};
use crate::keepass::EntryDraft;
use crate::launch::sap::{KEY_CLIENT, KEY_INSTANCE};

/// How often each field is saved: with the key and with the button.
const WAYS: usize = 2;

/// An entry for each kind of form, with something in every field.
fn one_of_each() -> VaultDocument {
    let day = chrono::NaiveDate::from_ymd_opt(2030, 6, 15).expect("a day");
    let day = day.and_hms_opt(12, 0, 0);
    vault(|root| {
        new("Bakery")
            .login("nora@example.org", "pw-bakery")
            .url("https://bakery.example")
            .notes("Closed on Mondays")
            .code()
            .tag("food")
            .expires(day)
            .field("Branch", "Harbor")
            .secret("Phone PIN", "0000")
            .add(root);
        new("Bank card")
            .field(KEY_NUMBER, "0000111122223333")
            .field(KEY_HOLDER, "Nora Example")
            .secret(KEY_PIN, "0815")
            .secret(KEY_CVV, "123")
            .expires(day)
            .notes("Kitchen drawer")
            .add(root);
        new("At home")
            .login("", "pw-wifi")
            .field(KEY_SSID, "Garden-7")
            .notes("For guests")
            .add(root);
        new("Attic")
            .login("nora", "pw-attic")
            .url("ssh://attic.example:2200")
            .notes("Under the roof")
            .add(root);
        new("System")
            .login("NORA", "pw-system")
            .system("app.example", "100")
            .field(KEY_SID, "NHA")
            .field(KEY_LINE, "ERP")
            .notes("For practice")
            .add(root);
        new("Diary").notes("Quiet at the harbor").add(root);
    })
}

/// What to type over the value of a field, another text for each way.
fn typed_over(key: &Key, way: usize) -> String {
    let extra = |name: &str| match name {
        KEY_SID => ["NHP", "NHQ"][way].to_string(),
        KEY_CLIENT => format!("20{way}"),
        KEY_INSTANCE => format!("1{way}"),
        KEY_NUMBER => format!("411111111111111{way}"),
        KEY_PIN => format!("471{way}"),
        KEY_CVV => format!("98{way}"),
        _ => format!("typed-{way}"),
    };
    match key {
        Key::OwnName(number) => format!("name-{number}-{way}"),
        Key::OwnValue(number) => format!("value-{number}-{way}"),
        Key::Field(FormField::Port) => format!("222{way}"),
        Key::Field(FormField::Address) => format!("typed-{way}.example"),
        Key::Field(FormField::Entry(EntryField::OneTimeCode)) => {
            ["JBSWY3DPEHPK3PXQ", "JBSWY3DPEHPK3PXR"][way].to_string()
        }
        Key::Field(FormField::Entry(EntryField::Expires)) => ["3/31", "4/31"][way].to_string(),
        Key::Field(FormField::Entry(EntryField::Extra(name))) => extra(name),
        _ => format!("typed-{way}"),
    }
}

/// What the file has in the place of a field.
fn found(fields: &EntryDraft, key: &Key) -> String {
    let extra = |name: &str| {
        let mut fields = fields.custom_fields.iter();
        let field = fields.find(|field| field.key == *name);
        field
            .map(|field| field.value.to_string())
            .unwrap_or_default()
    };
    let field = match key {
        // The vault has them in another order once one has another name.
        Key::OwnName(_) | Key::OwnValue(_) => {
            let mut own = Vec::new();
            for field in &fields.custom_fields {
                own.extend([field.key.clone(), field.value.to_string()]);
            }
            return own.join(",");
        }
        Key::Field(field) => field,
    };
    match field {
        FormField::Address | FormField::Port | FormField::Entry(EntryField::Url) => {
            fields.url.clone()
        }
        FormField::Tags => fields.tags.join(","),
        FormField::Entry(EntryField::Title) => fields.title.clone(),
        FormField::Entry(EntryField::Username) => fields.username.clone(),
        FormField::Entry(EntryField::Password) => fields.password.to_string(),
        FormField::Entry(EntryField::Notes) => fields.notes.clone(),
        FormField::Entry(EntryField::OneTimeCode) => fields.otp.to_string(),
        FormField::Entry(EntryField::Expires) => {
            let end = fields.expires.expect("a day").and_utc();
            let last = end.with_timezone(&chrono::Local) - chrono::TimeDelta::seconds(1);
            last.format("%-m/%y").to_string()
        }
        FormField::Entry(EntryField::Extra(name)) => extra(name),
        other => panic!("nobody types in {other:?}"),
    }
}

#[gpui::test]
fn a_save_takes_the_field_the_cursor_is_still_in(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, one_of_each());
    let app = &saved.app;
    let titles = ["Bakery", "Bank card", "At home", "Attic", "System", "Diary"];
    let entries = titles.map(|title| app.id(cx, title));
    let mut kinds_of_fields = Vec::new();
    for (at, entry) in entries.iter().enumerate() {
        let edits = |cx: &mut TestAppContext| {
            app.wait(cx, QUESTION_RESTS);
            app.with(cx, |view, window, cx| view.pick(entry, window, cx));
            app.keys(cx, "cmd-e");
            assert!(app.is_editing(cx), "entry {at}");
        };
        edits(cx);
        let fields: Vec<Key> = app.form(cx, |form| {
            let typed = form.boxes.iter();
            let typed = typed.filter(|field| !matches!(field.body, boxes::Body::Pick(_)));
            typed.map(|field| field.key.clone()).collect()
        });
        app.keys(cx, "escape");
        for (number, key) in fields.iter().enumerate() {
            for way in 0..WAYS {
                let case = format!("entry {at}, field {number}, way {way}");
                edits(cx);
                app.go(cx, key.clone());
                app.keys(cx, "cmd-a");
                let typed = typed_over(key, way);
                app.typed(cx, &typed);
                assert!(app.cursor_is_in(cx, key.clone()), "{case}");
                if way == 0 {
                    app.keys(cx, "cmd-s");
                } else {
                    // Nobody types and finds the button faster than that.
                    app.wait(cx, QUESTION_RESTS);
                    app.click_on(cx, "fp-save-button");
                }
                assert!(!app.is_editing(cx), "{case}");
                let file = saved.in_file();
                let opened = file.open_entry(entry.as_str()).expect("the entry");
                let found = found(opened.fields(), key).replace(' ', "");
                assert!(found.contains(&typed), "{case}");
            }
        }
        kinds_of_fields.push(fields.len());
    }
    // So that none is left out because its entry has lost its kind.
    assert_eq!(kinds_of_fields, [12, 7, 4, 6, 9, 2]);
}
