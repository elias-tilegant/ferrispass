use super::super::testing::{editor, editor_in, field, new_editor, system};
use super::*;
use crate::app::editor::{ServerProgram, Unready};
use crate::i18n::{Language, shown_in};
use crate::keepass::{EntryDraft, FieldQuestion, FieldValue};
use zeroize::Zeroizing;

fn extra(key: &str) -> FormField {
    EntryField::Extra(key.into()).into()
}

/// The labels, line by line. One with a button to remove it has a minus.
fn labels(editor: &EditSession) -> Vec<String> {
    let label = |slot: &Slot| {
        let removable = if slot.removable { "-" } else { "" };
        format!("{removable}{}", slot.label)
    };
    let line = |line: &Vec<Slot>| line.iter().map(label).collect::<Vec<_>>().join(", ");
    editor.lines().iter().map(line).collect()
}

fn login() -> EntryDraft {
    EntryDraft {
        title: "Mail".into(),
        username: "alice".into(),
        password: Zeroizing::new("secret".into()),
        url: "https://mail.example".into(),
        notes: "Two boxes".into(),
        ..EntryDraft::default()
    }
}

fn secret(key: &str, value: &str) -> CustomField {
    let mut field = field(key, value);
    field.protected = true;
    field
}

fn card() -> EntryDraft {
    EntryDraft {
        title: "Everyday".into(),
        expires: Some(chrono::DateTime::UNIX_EPOCH.naive_utc() + chrono::Days::new(21_000)),
        custom_fields: vec![
            secret(KEY_NUMBER, "4000 0012"),
            secret(KEY_CVV, "123"),
            secret(KEY_PIN, "4711"),
            field(KEY_HOLDER, "A. Tern"),
        ],
        ..EntryDraft::default()
    }
}

/// As KeePassDX writes one.
fn network() -> EntryDraft {
    EntryDraft {
        title: "Cabin".into(),
        password: Zeroizing::new("gulls over the bay".into()),
        custom_fields: vec![field(KEY_SSID, "Seven Gulls"), field("Type", "WPA2")],
        ..EntryDraft::default()
    }
}

fn server() -> EntryDraft {
    EntryDraft {
        title: "db02".into(),
        url: "ssh://db02.example:22".into(),
        ..EntryDraft::default()
    }
}

#[test]
fn each_kind_has_its_fields_in_its_order() {
    for (kind, lines) in [
        (
            EditKind::Login,
            vec!["Website", "User name", "Password", "Notes"],
        ),
        (EditKind::Note, vec!["Note"]),
        (EditKind::Wifi, vec!["Network", "Password", "Notes"]),
        (
            EditKind::Card,
            vec![
                "Card number",
                "Valid until, Security code",
                "PIN",
                "Name on card",
                "Notes",
            ],
        ),
        (
            EditKind::Server,
            vec![
                "Address",
                "Connect with, Port",
                "User name",
                "Password",
                "Notes",
            ],
        ),
        (
            EditKind::Remote,
            vec!["App, Portal", "User name", "Password", "Notes"],
        ),
        (
            EditKind::Sap,
            vec![
                "SID, SAP client, System number",
                "User name",
                "Password",
                "Role, System line",
                "Server",
                "Notes",
            ],
        ),
    ] {
        assert_eq!(labels(&new_editor(kind)), lines, "{kind:?}");
    }
}

/// What the rest of the module takes for granted about the table.
#[test]
fn the_table_has_every_kind_once_and_the_notes_last() {
    assert_eq!(KINDS.map(|row| row.kind), EditKind::ALL);
    for row in &KINDS {
        assert_eq!(EditKind::from_key(row.key), Some(row.kind));
        let last = row.lines.last().and_then(|line| line.last());
        assert_eq!(last.map(|place| place.stored()), Some(EntryField::Notes));
        let texts = || {
            (
                row.kind.label(),
                places(row.kind).map(Place::label).collect(),
            )
        };
        let (german, english): ((String, Vec<String>), (String, Vec<String>)) =
            (shown_in::with(Language::German, texts), texts());
        assert!(!german.0.is_empty() && !english.0.is_empty());
        assert_eq!(german.1.len(), english.1.len());
    }
    assert_eq!(EditKind::from_key("passport"), None);
}

/// Every kind changed into every other one, and back. It is a change only
/// where the file will tell the new kind.
#[test]
fn changing_the_kind_loses_nothing() {
    let mut remote = login();
    remote.custom_fields = vec![field(KEY_REMOTE_CLIENT, "Citrix"), field("PIN", "12")];
    let mut sap = system();
    sap.url = "https://sap.example".into();
    sap.otp = Zeroizing::new("JBSWY3DPEHPK3PXP".into());
    let mut card = card();
    card.password = Zeroizing::new("portal".into());
    for fields in [login(), server(), remote, sap, card, network()] {
        for kind in EditKind::ALL {
            let mut editor = editor(&fields);
            let fields = editor.fields().clone();
            let from = editor.kind();
            let before = editor.text(EntryField::Expires);
            editor.set_kind(kind);
            assert_eq!(*editor.fields(), fields, "{from:?} to {kind:?}");
            assert_eq!(editor.text(EntryField::Expires), before, "{kind:?}");
            let shown: Vec<FormField> = editor
                .lines()
                .into_iter()
                .flatten()
                .map(|slot| slot.field)
                .collect();
            for (place, field) in shown.iter().enumerate() {
                assert!(!shown[..place].contains(field), "{field:?} twice");
            }
            let is_shown = |field: &EntryField| {
                let in_parts = kind == EditKind::Server && *field == EntryField::Url;
                in_parts || shown.contains(&field.clone().into())
            };
            let extras = fields.custom_fields.iter();
            let extras = extras.map(|it| EntryField::Extra(it.key.clone()));
            for field in [
                EntryField::Username,
                EntryField::Password,
                EntryField::Url,
                EntryField::Notes,
                EntryField::OneTimeCode,
                EntryField::Expires,
            ]
            .into_iter()
            .chain(extras)
            {
                let has_value = fields.value(&field).is_some_and(|it| !it.text.is_empty());
                assert!(
                    !has_value || is_shown(&field),
                    "{from:?} to {kind:?}: {field:?}"
                );
            }
            let changed = (editor.kind_after_saving() != from).then_some(FormField::Kind);
            assert_eq!(editor.changes(), Vec::from_iter(changed), "{kind:?}");
            editor.take_back(&FormField::Kind);
            assert_eq!((editor.kind(), editor.has_changes()), (from, false));
            assert_eq!(*editor.fields(), fields);
        }
    }
}

#[test]
fn a_value_without_a_field_keeps_the_name_it_had() {
    let mut mail = editor(&login());
    mail.set_kind(EditKind::Note);
    assert_eq!(
        labels(&mail),
        ["Note", "-Website", "-User name", "-Password"]
    );
    mail.set_kind(EditKind::Sap);
    assert_eq!(labels(&mail)[5..], ["-Website", "Notes"]);

    let mut db = editor(&server());
    db.set_kind(EditKind::Note);
    assert_eq!(labels(&db), ["Note", "-Address"]);
    // The last kind that had a field for it names it.
    db.set_kind(EditKind::Remote);
    db.set_kind(EditKind::Note);
    assert_eq!(labels(&db), ["Note", "-Portal"]);

    let mut nhp = editor(&system());
    nhp.set_kind(EditKind::Login);
    let labels = labels(&nhp);
    assert_eq!(labels[3..], ["-System number", "-Server", "Notes"]);

    // Not shown in this editor before: it goes by what it is.
    let mut odd = system();
    odd.url = "ssh://db02".into();
    assert_eq!(super::tests::labels(&editor(&odd))[5], "-Address");
    odd.url = "https://sap.example".into();
    assert_eq!(super::tests::labels(&editor(&odd))[5], "-Website");
}

#[test]
fn a_value_without_a_field_can_be_removed() {
    let mut mail = editor(&login());
    mail.set_kind(EditKind::Note);
    let slots: Vec<Slot> = mail.lines().into_iter().flatten().collect();
    for slot in slots.iter().filter(|slot| slot.removable) {
        mail.remove(slot);
    }
    assert_eq!(labels(&mail), ["Note"]);
    assert_eq!(mail.kind_after_saving(), EditKind::Note);
    assert_eq!(mail.fields().notes, "Two boxes");
}

/// Nothing in the file says which kind somebody chose, so it can turn out to
/// be another one.
#[test]
fn a_kind_holds_only_if_the_fields_tell_it() {
    let mut mail = editor(&login());
    mail.set_kind(EditKind::Note);
    assert_eq!(mail.kind_after_saving(), EditKind::Login);
    mail.set_kind(EditKind::Remote);
    assert_eq!(mail.kind_after_saving(), EditKind::Login);
    mail.set_text(extra(KEY_REMOTE_CLIENT), "Citrix");
    assert_eq!(mail.kind_after_saving(), EditKind::Remote);

    let mut db = new_editor(EditKind::Server);
    db.set_text(FormField::Address, "db02");
    assert_eq!(db.kind_after_saving(), EditKind::Server);
}

#[test]
fn a_server_has_three_fields_for_one_text() {
    let mut db = editor(&server());
    let text = |editor: &EditSession, field: FormField| editor.text(field).to_string();
    assert_eq!(db.kind(), EditKind::Server);
    assert_eq!(text(&db, FormField::Address), "db02.example");
    assert_eq!(text(&db, FormField::ConnectWith), "SSH");
    assert_eq!(text(&db, FormField::Port), "22");

    db.set_text(FormField::Address, "db03.example");
    assert_eq!(db.fields().url, "ssh://db03.example:22");
    assert_eq!(db.changes(), [FormField::Address]);
    db.set_text(FormField::Port, "22a22");
    assert_eq!(db.fields().url, "ssh://db03.example:2222");
    db.set_connect_with(ServerProgram::Rdp);
    assert_eq!(db.fields().url, "rdp://db03.example:2222");
    assert_eq!(
        db.changes(),
        [FormField::Address, FormField::ConnectWith, FormField::Port]
    );
    db.take_back(&FormField::ConnectWith);
    assert_eq!(db.changes(), [FormField::Address, FormField::Port]);
    db.take_back(&FormField::Port);
    db.set_text(FormField::Address, "db02.example");
    assert!(!db.has_changes());

    // Set back by hand it is no change, however the file spells it.
    let mut loud = server();
    loud.url = "SSH://db02.example/".into();
    let mut loud = editor(&loud);
    loud.set_text(FormField::Address, "x");
    loud.set_text(FormField::Address, "db02.example/");
    assert!(!loud.has_changes());
    assert_eq!(loud.fields().url, "SSH://db02.example/");
}

/// What the three show is what is saved, in whatever order and into whichever
/// field it is typed.
#[test]
fn the_three_fields_of_a_server_show_what_is_saved() {
    use FormField::{Address, ConnectWith, Port};
    type Typed = [(FormField, &'static str)];
    let rows: [(&str, &Typed, &str, [&str; 3]); 14] = [
        (
            "https://db02.example:8443",
            &[(ConnectWith, "SSH"), (Port, "2222")],
            "ssh://db02.example:2222",
            ["db02.example", "SSH", "2222"],
        ),
        // The port of the website is in sight, and can be taken out there.
        (
            "https://db02.example:8443",
            &[(ConnectWith, "SSH")],
            "ssh://db02.example:8443",
            ["db02.example", "SSH", "8443"],
        ),
        (
            "ssh://db02",
            &[(Address, "db02:2222")],
            "ssh://db02:2222",
            ["db02:2222", "SSH", "2222"],
        ),
        (
            "ssh://db02",
            &[(Address, "db02:2222"), (Port, "4444")],
            "ssh://db02:4444",
            ["db02", "SSH", "4444"],
        ),
        (
            "ssh://db02:22",
            &[(Address, "rdp://db02")],
            "rdp://db02:22",
            ["rdp://db02", "RDP", "22"],
        ),
        (
            "ssh://db02",
            &[(Address, "rdp://db02"), (ConnectWith, "VNC")],
            "vnc://db02",
            ["db02", "VNC", ""],
        ),
        // Nobody types a port for a website.
        (
            "https://db02",
            &[(Port, "2222")],
            "ssh://db02:2222",
            ["db02", "SSH", "2222"],
        ),
        (
            "https://db02",
            &[(Port, "")],
            "https://db02",
            ["https://db02", "SSH", ""],
        ),
        (
            "ssh://db02",
            &[(Port, "123456")],
            "ssh://db02:12345",
            ["db02", "SSH", "12345"],
        ),
        (
            "ssh://db02",
            &[(Port, "99999")],
            "ssh://db02:9999",
            ["db02", "SSH", "9999"],
        ),
        (
            "ssh://db02",
            &[(Port, "0")],
            "ssh://db02",
            ["db02", "SSH", ""],
        ),
        (
            "ssh://root@::1",
            &[(Port, "22")],
            "ssh://root@[::1]:22",
            ["root@::1", "SSH", "22"],
        ),
        (
            "ssh://db02/?next=https://other",
            &[(Port, "2222")],
            "ssh://db02:2222/?next=https://other",
            ["db02/?next=https://other", "SSH", "2222"],
        ),
        (
            "db02/?next=https://other",
            &[(ConnectWith, "SSH")],
            "ssh://db02/?next=https://other",
            ["db02/?next=https://other", "SSH", ""],
        ),
    ];
    for (at, (file, typed, saved, shown)) in rows.into_iter().enumerate() {
        let mut fields = login();
        fields.url = file.into();
        let mut db = editor(&fields);
        db.set_kind(EditKind::Server);
        for (field, text) in typed {
            db.set_text(field, text);
        }
        assert_eq!(db.to_save().url, saved, "number {at}");
        let texts = [Address, ConnectWith, Port].map(|field| db.text(field).to_string());
        assert_eq!(texts, shown, "number {at}");
    }
}

/// The fields of the server are not in the file as long as it has no address.
#[test]
fn taking_back_something_else_leaves_the_server_alone() {
    let mut db = new_editor(EditKind::Server);
    db.set_connect_with(ServerProgram::Rdp);
    db.set_text(FormField::Port, "3390");
    db.set_text(EntryField::Username, "root");
    db.take_back(&EntryField::Username.into());
    let question = FieldQuestion {
        field: EntryField::Notes,
        theirs: None,
        removed_here: false,
        secret: false,
    };
    db.answer(&question, true);
    assert_eq!(db.connect_with(), ServerProgram::Rdp);
    assert_eq!(db.text(FormField::Port).as_str(), "3390");
    db.set_text(FormField::Address, "ts1");
    assert_eq!(db.fields().url, "rdp://ts1:3390");
}

/// Blanks and the way an address is spelled are no change by themselves, and
/// the file keeps its own.
#[test]
fn an_address_that_says_the_same_is_not_written() {
    let mut loud = server();
    loud.url = "SSH://db02.example:22".into();
    let mut loud = editor(&loud);
    loud.set_text(FormField::Address, "db02.example ");
    assert_eq!(loud.fields().url, "SSH://db02.example:22");
    loud.set_text(FormField::Address, "ssh://db02.example:22");
    assert_eq!(loud.fields().url, "SSH://db02.example:22");
    assert!(!loud.has_changes());

    // A website that is looked at as a server, and nothing else.
    let mut mail = login();
    mail.url = " https://mail.example ".into();
    let mut mail = editor(&mail);
    mail.set_kind(EditKind::Server);
    mail.set_text(FormField::Address, "https://mail.example");
    assert!(!mail.has_changes());
    assert_eq!(mail.fields().url, " https://mail.example ");
    mail.set_text(FormField::Port, "2222");
    assert_eq!(mail.changes(), [FormField::Kind, FormField::Address]);
    mail.take_back(&FormField::Address);
    assert!(!mail.has_changes());
    assert_eq!(mail.text(FormField::Port).as_str(), "");
}

#[test]
fn an_address_that_was_put_back_stays_so_with_another_kind() {
    let mut mail = editor(&login());
    mail.set_text(EntryField::Url, "https://typed.example");
    mail.take_back(&EntryField::Url.into());
    mail.set_kind(EditKind::Note);
    assert_eq!(mail.fields().url, "https://mail.example");

    let mut db = editor(&server());
    let question = FieldQuestion {
        field: EntryField::Url,
        theirs: Some(FieldValue {
            text: Zeroizing::new("rdp://db09.example".into()),
            protected: false,
        }),
        removed_here: false,
        secret: false,
    };
    db.answer(&question, true);
    assert_eq!(db.text(FormField::Address).as_str(), "db09.example");
    assert_eq!(db.connect_with(), ServerProgram::Rdp);
}

#[test]
fn an_sid_is_in_capitals_unless_the_file_has_it_otherwise() {
    let mut fields = system();
    fields.custom_fields.push(field(KEY_SID, "mep"));
    let mut system = editor(&fields);
    let sid = EntryField::Extra(KEY_SID.into());
    system.set_text(&sid, "nhp");
    assert_eq!(system.text(&sid).as_str(), "NHP");
    system.set_text(&sid, "mep");
    assert!(!system.has_changes());
}

#[test]
fn a_login_becomes_a_server_without_a_word_about_the_program() {
    let mut fields = login();
    fields.url = "db02.example".into();
    let mut db = editor(&fields);
    db.set_kind(EditKind::Server);
    // The file has to say it, or nobody could tell that it is a server.
    assert_eq!(db.to_save().url, "ssh://db02.example");
    assert_eq!(db.changes(), [FormField::Kind]);
    db.set_connect_with(ServerProgram::Vnc);
    assert_eq!(db.changes(), [FormField::Kind, FormField::ConnectWith]);
    db.take_back(&FormField::ConnectWith);
    db.set_text(FormField::Port, "2222");
    db.take_back(&FormField::Kind);
    assert_eq!(db.fields().url, "db02.example:2222");
    db.take_back(&EntryField::Url.into());
    assert!(!db.has_changes());

    // The address of a website is left alone until somebody says how to
    // connect.
    let mut mail = editor(&login());
    mail.set_kind(EditKind::Server);
    assert_eq!(
        mail.text(FormField::Address).as_str(),
        "https://mail.example"
    );
    assert_eq!(mail.fields().url, "https://mail.example");
    mail.set_connect_with(ServerProgram::Ssh);
    assert_eq!(mail.fields().url, "ssh://mail.example");
    assert_eq!(mail.changes(), [FormField::Kind, FormField::Address]);
}

/// A star is a tag in the file and a button here.
#[test]
fn an_entry_with_nothing_but_a_star_has_no_tags() {
    let mut starred = editor(&EntryDraft {
        tags: vec!["Favorite".into()],
        ..login()
    });
    let label = labels(&editor(&login()));
    assert_eq!(labels(&starred), label);
    assert!(starred.additions().contains(&Addition::Tags));
    starred.set_text(FormField::Tags, "mail");
    assert_eq!(labels(&starred).len(), label.len() + 1);
    assert!(!starred.additions().contains(&Addition::Tags));

    let slots = starred.lines().into_iter().flatten();
    let tags = slots.into_iter().find(|slot| slot.field == FormField::Tags);
    starred.remove(&tags.expect("a field"));
    assert_eq!(starred.fields().tags, ["Favorite"], "only the word went");
    assert!(!starred.has_changes());
}

#[test]
fn what_is_not_there_can_be_added_and_removed() {
    use Addition::{File, OneTimeCode, OwnField, Tags, ValidUntil};
    let mut mail = editor(&login());
    assert_eq!(
        mail.additions(),
        [OneTimeCode, ValidUntil, Tags, OwnField, File]
    );
    assert_eq!(OneTimeCode.label(), "One-time code", "what somebody gets");
    mail.add(OwnField);
    mail.add(Tags);
    mail.add(OneTimeCode);
    mail.add(ValidUntil);
    assert_eq!(mail.additions(), [OwnField, File]);
    assert_eq!(
        labels(&mail)[3..],
        [
            "-Key for one-time codes",
            "-Valid until",
            "-Tags",
            "-",
            "Notes"
        ]
    );
    assert!(!mail.has_changes(), "nothing is in them yet");

    mail.set_text(EntryField::OneTimeCode, "JBSWY3DPEHPK3PXP");
    mail.set_valid_until(chrono::NaiveDate::from_ymd_opt(2031, 3, 1));
    mail.set_tags(vec!["home".into()]);
    mail.set_extra(0, field("PIN", "12"));
    assert_eq!(mail.changes().len(), 4);
    let slots: Vec<Slot> = mail.lines().into_iter().flatten().collect();
    assert_eq!((slots[6].label.as_str(), slots[6].own), ("PIN", Some(0)));
    for slot in slots.iter().filter(|slot| slot.removable) {
        mail.remove(slot);
    }
    assert!(!mail.has_changes());
    assert_eq!(labels(&mail), ["Website", "User name", "Password", "Notes"]);

    // A note offers less, and shows what it has all the same.
    let note = EntryDraft {
        title: "Door".into(),
        notes: "Under the mat".into(),
        ..EntryDraft::default()
    };
    let mut note = editor(&note);
    assert_eq!(note.additions(), [Tags, OwnField, File]);
    note.set_text(EntryField::OneTimeCode, "JBSWY3DPEHPK3PXP");
    assert_eq!(labels(&note), ["Note", "-Key for one-time codes"]);
}

/// Saving refuses two fields with one name, so both have to be in sight.
#[test]
fn a_second_field_of_the_same_name_is_shown() {
    let mut nhp = editor(&system());
    let row = nhp.add_extra(field(KEY_HOST, "other.example"));
    let own = nhp
        .lines()
        .into_iter()
        .flatten()
        .find(|slot| slot.own == Some(row));
    assert_eq!(own.map(|slot| slot.label), Some(KEY_HOST.to_string()));
}

/// On the way to the name somebody has in mind an own field can be called like
/// one that the editor knows. It stays where it is.
#[test]
fn a_field_that_is_being_named_stays_in_its_place() {
    let names = |editor: &EditSession| {
        let slots = editor.lines().into_iter().flatten();
        let own = slots.filter(|slot| slot.own.is_some());
        own.map(|slot| slot.label).collect::<Vec<_>>()
    };
    for (at, (kind, value)) in [
        (EditKind::Login, ""),
        (EditKind::Login, "x"),
        (EditKind::Sap, ""),
        (EditKind::Sap, "x"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut new = new_editor(kind);
        new.add(Addition::OwnField);
        for name in ["SAP_SI", KEY_SID, "SAP_SID2"] {
            new.set_extra(0, field(name, value));
            assert_eq!(names(&new), [name], "number {at}");
            let slots = new.lines().into_iter().flatten();
            let of_this_name = slots.filter(|slot| slot.field == extra(name));
            let is_a_place = kind == EditKind::Sap && name == KEY_SID;
            assert_eq!(of_this_name.count(), 1 + usize::from(is_a_place), "{name}");
        }
        new.set_extra(0, field(KEY_SID, value));
        let slots: Vec<Slot> = new.lines().into_iter().flatten().collect();
        let own = slots.iter().find(|slot| slot.own.is_some());
        new.remove(own.expect("the row"));
        assert!(new.fields().custom_fields.is_empty());
    }

    // One the file already has is renamed the same way.
    let mut mail = login();
    mail.custom_fields = vec![field("Host", "db02")];
    let mut mail = editor(&mail);
    mail.set_extra(0, field(KEY_HOST, "db02"));
    assert_eq!(names(&mail), [KEY_HOST]);
}

/// The quick button of the old editor leaves fields without a value behind.
#[test]
fn an_empty_field_of_another_kind_is_not_shown() {
    let mut mail = login();
    mail.custom_fields = vec![field(KEY_HOST, ""), field("Empty", "")];
    let mail = editor(&mail);
    assert_eq!(
        labels(&mail),
        ["Website", "User name", "Password", "-Empty", "Notes"]
    );
    assert!(!mail.has_changes());
}

#[test]
fn a_name_is_proposed_from_what_is_there() {
    let name = |kind: EditKind, url: &str| {
        let mut editor = new_editor(kind);
        editor.set_text(EntryField::Url, url);
        editor.proposed(&EntryField::Title.into())
    };
    for (url, expected) in [
        (
            "https://kundenportal.stadtwerke.example/login",
            Some("Stadtwerke"),
        ),
        ("www.buchclub.example", Some("Buchclub")),
        ("https://1und1.example", Some("1und1")),
        ("https://login.shop.co.uk", Some("Shop")),
        ("https://Example.CO.UK", Some("Example")),
        ("https://WWW.co.uk", Some("Co")),
        ("https://.example.com", Some("Example")),
        ("shop.example/?next=https://other.example", Some("Shop")),
        ("https://www.co.uk", Some("Co")),
        ("https://my.sap.de", Some("Sap")),
        ("https://müller.example", Some("Müller")),
        ("https://user:pw@mail.example:8443/x?y#z", Some("Mail")),
        ("https://fritz.box", Some("Fritz")),
        ("http://intranet", Some("Intranet")),
        ("http://192.168.1.3:8006", Some("192.168.1.3")),
        ("http://[2001:db8::7]/", Some("2001:db8::7")),
        ("", None),
        ("two words", None),
    ] {
        assert_eq!(name(EditKind::Login, url).as_deref(), expected, "{url}");
    }
    assert_eq!(
        name(EditKind::Server, "ssh://root@mw-db02.north.example:22").as_deref(),
        Some("mw-db02")
    );
    assert_eq!(
        name(EditKind::Server, "ssh://10.0.0.7").as_deref(),
        Some("10.0.0.7")
    );
    assert_eq!(
        name(EditKind::Remote, "https://vpn.north.example").as_deref(),
        Some("North")
    );
    assert_eq!(name(EditKind::Note, "https://mail.example"), None);

    let mut mep = new_editor(EditKind::Sap);
    let title = EntryField::Title.into();
    assert_eq!(mep.proposed(&title), None);
    mep.set_text(extra(KEY_SID), "mep");
    assert_eq!(mep.text(extra(KEY_SID)).as_str(), "MEP");
    assert_eq!(mep.proposed(&title).as_deref(), Some("MEP"));
    mep.set_text(extra(KEY_CLIENT), "20");
    assert_eq!(mep.proposed(&title).as_deref(), Some("MEP 020"));
    assert_eq!(mep.proposed(&extra(KEY_ROLE)).as_deref(), Some("PRD"));
    mep.set_text(EntryField::Title, "Mine");
    assert_eq!(mep.proposed(&title), None);
}

#[test]
fn the_title_of_a_system_says_more_than_its_fields() {
    let nhp = editor(&system());
    assert_eq!(nhp.proposed(&extra(KEY_SID)).as_deref(), Some("NHP"));
    assert_eq!(nhp.proposed(&extra(KEY_CLIENT)).as_deref(), Some("100"));
    assert_eq!(nhp.proposed(&extra(KEY_ROLE)).as_deref(), Some("PRD"));
    assert_eq!(nhp.proposed(&extra(KEY_LINE)), None);
    assert_eq!(nhp.proposed(&extra(KEY_INSTANCE)), None, "it has one");
    let mut vpn = login();
    vpn.title = "North GlobalProtect".into();
    let vpn = editor(&vpn);
    let app = vpn.proposed(&extra(KEY_REMOTE_CLIENT));
    assert_eq!(app.as_deref(), Some("GlobalProtect"));
    let mut db = editor(&server());
    assert_eq!(db.proposed(&FormField::Port), None);
    db.set_text(FormField::Port, "");
    db.set_connect_with(ServerProgram::Rdp);
    assert_eq!(db.proposed(&FormField::Port).as_deref(), Some("3389"));
}

#[test]
fn every_app_to_choose_is_known_by_its_name() {
    for app in REMOTE_APPS {
        let program = RemoteProgram::from_client_field(app);
        assert!(!matches!(program, RemoteProgram::Other(_)), "{app}");
        let mut vpn = login();
        vpn.title = format!("North {app} VPN");
        let vpn = editor(&vpn);
        let proposed = vpn.proposed(&extra(KEY_REMOTE_CLIENT));
        assert_eq!(proposed.as_deref(), Some(app));
    }
}

#[test]
fn a_proposed_name_is_enough_to_save() {
    let mut mail = new_editor(EditKind::Login);
    assert_eq!(mail.unready(), Some(Unready::NoName));
    mail.set_text(EntryField::Url, "https://mail.example");
    assert_eq!(mail.unready(), None);
    assert_eq!(mail.to_save().title, "Mail");
    assert_eq!(mail.fields().title, "", "the form still shows it in gray");
    mail.set_text(EntryField::Title, "\u{200b}");
    assert_eq!(mail.to_save().title, "Mail", "nobody can read that name");
    mail.set_text(EntryField::Title, "");
    // Nobody can take back what nobody typed.
    assert_eq!(mail.changes(), [EntryField::Url.into()]);

    let mut nhp = editor(&system());
    nhp.set_text(EntryField::Title, "");
    nhp.set_text(extra(KEY_SID), "NHP");
    nhp.set_text(extra(KEY_CLIENT), "100");
    assert!(!nhp.is_changed(&EntryField::Title.into()), "the same name");
    nhp.set_text(extra(KEY_CLIENT), "200");
    assert!(nhp.is_changed(&EntryField::Title.into()));
    assert_eq!(nhp.to_save().title, "NHP 200");

    // Somebody left it without a name, and this edit is about the notes.
    for blank in ["", "\u{200b}"] {
        let mut old = login();
        old.title = blank.into();
        let mut old = editor(&old);
        assert_eq!(old.proposed(&EntryField::Title.into()), None);
        old.set_text(EntryField::Notes, "x");
        assert_eq!(old.to_save().title, blank);
        assert_eq!(old.changes(), [EntryField::Notes.into()]);
        assert_eq!(old.unready(), None, "{blank:?}");
    }
}

/// The name of an own field is the person's own text.
#[test]
fn a_slot_does_not_print_its_label() {
    let mut mail = login();
    mail.custom_fields = vec![field("Geheimnis", "x")];
    let mail = editor(&mail);
    let text = format!("{:?}", mail.lines());
    assert!(text.contains("own") && !text.contains("Geheimnis"));
}

#[test]
fn a_card_and_a_network_show_what_another_app_wrote() {
    let editor_of_a_card = editor(&card());
    assert_eq!(editor_of_a_card.kind(), EditKind::Card);
    let lines = [
        "Card number",
        "Valid until, Security code",
        "PIN",
        "Name on card",
        "Notes",
    ];
    assert_eq!(labels(&editor_of_a_card), lines);
    let additions = [Addition::Tags, Addition::OwnField, Addition::File];
    assert_eq!(editor_of_a_card.additions(), additions);

    // How the network is encrypted is a field like any other.
    let editor = editor(&network());
    assert_eq!(editor.kind(), EditKind::Wifi);
    assert_eq!(labels(&editor), ["Network", "Password", "-Type", "Notes"]);
    assert!(!editor.additions().contains(&Addition::OneTimeCode));
}

/// "PIN" and "Number" are words, and "SAP_HOST" is not. Only an entry that is
/// or was a card here has a place for them.
#[test]
fn an_own_field_that_is_called_like_one_of_a_card_stays_an_own_field() {
    let mut fields = login();
    fields.custom_fields = vec![field(KEY_HOLDER, ""), field(KEY_PIN, "4711")];
    let mut bank = editor(&fields);
    let own = |editor: &EditSession| -> Vec<(Option<usize>, String)> {
        let slots = editor.lines().into_iter().flatten();
        let extra =
            slots.filter(|slot| matches!(slot.field, FormField::Entry(EntryField::Extra(_))));
        extra.map(|slot| (slot.own, slot.label)).collect()
    };
    let rows = [
        (Some(0), KEY_HOLDER.to_string()),
        (Some(1), KEY_PIN.to_string()),
    ];
    assert_eq!(own(&bank), rows);
    // It is one change to give it another name.
    bank.set_extra(1, field("Phone PIN", "4711"));
    assert_eq!(bank.changes(), [extra("Phone PIN")]);
    bank.take_back(&extra("Phone PIN"));

    bank.set_kind(EditKind::Card);
    assert!(own(&bank).iter().all(|(row, _)| row.is_none()));
    // Now it is the card's, also while another kind is shown.
    bank.set_kind(EditKind::Login);
    assert_eq!(own(&bank), [(None, "PIN".to_string())]);
}

#[test]
fn the_number_of_a_card_can_be_read_and_the_other_two_are_dots() {
    let dots = |editor: &EditSession, key: &str| editor.shows_dots(&extra(key));
    // An empty one is a secret as well: dots from the first digit on.
    for editor in [editor(&card()), new_editor(EditKind::Card)] {
        assert!(!dots(&editor, KEY_NUMBER));
        assert!(dots(&editor, KEY_CVV) && dots(&editor, KEY_PIN));
        assert!(!dots(&editor, KEY_HOLDER));
    }
    // KeePassDX leaves nothing open that is a secret, but another app may.
    let mut open = card();
    open.custom_fields[2].protected = false;
    assert!(dots(&editor(&open), KEY_PIN));

    let mut mail = login();
    mail.custom_fields = vec![secret(KEY_NUMBER, "0042")];
    let mail = editor(&mail);
    assert!(dots(&mail, KEY_NUMBER), "nobody's card");
    assert!(mail.shows_dots(&EntryField::Password.into()));
    let mut bank = login();
    bank.custom_fields = vec![field(KEY_PIN, "4711")];
    assert!(!dots(&editor(&bank), KEY_PIN), "as the entry has it");
    assert!(!mail.shows_dots(&EntryField::Username.into()));
    assert!(!mail.shows_dots(&FormField::Tags));
}

#[test]
fn a_network_can_go_by_its_own_name() {
    let mut cabin = new_editor(EditKind::Wifi);
    let title = FormField::from(EntryField::Title);
    assert_eq!(cabin.proposed(&title), None);
    cabin.set_text(extra(KEY_SSID), " Seven Gulls ");
    assert_eq!(cabin.proposed(&title).as_deref(), Some("Seven Gulls"));
    cabin.set_text(&title, "Cabin");
    assert_eq!(cabin.proposed(&title), None);
    // A card has nothing that could stand in a list.
    let mut card = new_editor(EditKind::Card);
    card.set_text(extra(KEY_NUMBER), "4000 0012");
    assert_eq!(card.proposed(&title), None);
}

fn slots(editor: &EditSession, name: &str) -> Vec<Slot> {
    let slots = editor.lines().into_iter().flatten();
    slots.filter(|slot| slot.field == extra(name)).collect()
}

/// A name that was typed for an own field counts for that row and no longer
/// than the row is there.
#[test]
fn a_field_has_one_place_once_no_row_is_named_after_it() {
    let secret_place = EntryField::Extra(KEY_PIN.into());
    let mut card = editor(&EntryDraft {
        custom_fields: vec![secret(KEY_NUMBER, "4000 0012"), secret(KEY_CVV, "123")],
        ..login()
    });
    let row = card.add_extra(field("", ""));
    card.set_extra(row, field(KEY_PIN, ""));
    assert_eq!(slots(&card, KEY_PIN).len(), 2, "while it is named");
    let other = card.add_extra(field("Bank", "north"));
    let after = card.add_extra(field(KEY_PIN, ""));
    card.remove_extra(other);
    let slots_now = slots(&card, KEY_PIN);
    assert_eq!(slots_now.len(), 3);
    assert_eq!(slots_now[2].own, Some(after - 1), "it has moved up");
    card.remove_extra(after - 1);
    card.remove_extra(row);
    card.set_text(&secret_place, "1234");
    assert_eq!(slots(&card, KEY_PIN).len(), 1);
    card.take_back(&secret_place.into());
    assert!(!card.has_changes());

    let mut nhp = editor(&system());
    let row = nhp.add_extra(field(KEY_HOST, "other.example"));
    nhp.remove_extra(row);
    assert_eq!(slots(&nhp, KEY_HOST).len(), 1);
    nhp.add_extra(field(KEY_HOST, "other.example"));
    nhp.take_back(&extra(KEY_HOST));
    assert!(!nhp.has_changes());
    assert_eq!(slots(&nhp, KEY_HOST).len(), 1);

    // With another kind the field has a place of its own.
    let mut mail = editor(&login());
    mail.add_extra(field(KEY_SSID, "Guest"));
    mail.set_kind(EditKind::Wifi);
    assert_eq!(slots(&mail, KEY_SSID).len(), 1);
    assert_eq!(slots(&mail, KEY_SSID)[0].own, None);
}

/// Somebody gives an own field the name of one that is there and that the
/// login shows as "Server". That one stays where it is.
#[test]
fn an_own_field_does_not_hide_the_one_that_has_the_name() {
    let mut mail = login();
    mail.custom_fields = vec![field(KEY_HOST, "sap01")];
    let mut mail = editor(&mail);
    let before = labels(&mail);
    assert!(before.contains(&"-Server".to_string()), "{before:?}");
    let row = mail.add_extra(field("", ""));
    mail.set_extra(row, field(KEY_HOST, "other"));
    let own: Vec<Option<usize>> = slots(&mail, KEY_HOST).iter().map(|it| it.own).collect();
    assert_eq!(own, [None, Some(row)]);
    // Also if the row that gets the name stands in front of it.
    let mut fields = login();
    fields.custom_fields = vec![field("Host", "other"), field(KEY_HOST, "sap01")];
    let mut two = editor(&fields);
    two.set_extra(0, field(KEY_HOST, "other"));
    assert_eq!(two.text(extra(KEY_HOST)).as_str(), "sap01");
    two.set_text(extra(KEY_HOST), "sap02");
    let values = two.fields().custom_fields.iter();
    let values: Vec<&str> = values.map(|it| it.value.as_str()).collect();
    assert_eq!(values, ["other", "sap02"]);

    // And in the form of another kind, where the name has a place.
    let mut two = editor(&fields);
    two.set_extra(0, field(KEY_HOST, "other"));
    two.set_kind(EditKind::Sap);
    let own: Vec<Option<usize>> = slots(&two, KEY_HOST).iter().map(|it| it.own).collect();
    assert_eq!(own, [None, Some(0)]);
    assert_eq!(two.text(extra(KEY_HOST)).as_str(), "sap01");
    two.set_text(extra(KEY_HOST), "");
    assert_eq!(two.fields().custom_fields[0].value, "other");

    // One that got its name back is the one that has it again.
    fields.custom_fields = vec![field("Bank", "north"), field("Portal", "south")];
    let mut two = editor(&fields);
    two.set_extra(1, field("Gate", "south"));
    two.take_back(&extra("Gate"));
    assert!(!two.has_changes());
    two.set_extra(0, field("Portal", "north"));
    assert_eq!(two.text(extra("Portal")).as_str(), "south");
    mail.remove_extra(row);
    assert_eq!(labels(&mail), before);
}

/// The address is a host alone, and the entry goes on being a system or remote
/// access because of its other fields. So nothing is written for it.
#[test]
fn an_address_only_changes_where_the_editor_says_so() {
    let mut remote = login();
    remote.url = "vpn.example.com".into();
    remote.custom_fields = vec![field(KEY_REMOTE_CLIENT, "AnyConnect")];
    let mut nhp = system();
    nhp.url = "sap01.example.com".into();
    for fields in [&remote, &nhp] {
        let mut entry = editor(fields);
        entry.set_kind(EditKind::Server);
        assert_eq!(entry.changes(), []);
        assert_eq!(entry.to_save().url, fields.url);
        entry.set_connect_with(ServerProgram::Rdp);
        assert_eq!(entry.changes(), [FormField::ConnectWith]);
        assert_eq!(entry.to_save().url, format!("rdp://{}", fields.url));
        entry.take_back(&FormField::ConnectWith);
        assert_eq!(entry.to_save().url, fields.url);
    }
    // Without that field it is the server that the form shows.
    let mut entry = editor(&remote);
    entry.set_kind(EditKind::Server);
    entry.set_text(extra(KEY_REMOTE_CLIENT), "");
    assert_eq!(entry.to_save().url, "ssh://vpn.example.com");
    assert_eq!(entry.changes()[0], FormField::Kind);

    // The program that is shown anyway is no choice.
    let mut db = login();
    db.url = "db02.example".into();
    let mut db = editor(&db);
    db.set_kind(EditKind::Server);
    db.set_connect_with(ServerProgram::Ssh);
    assert_eq!(db.changes(), [FormField::Kind]);
    db.take_back(&FormField::Kind);
    assert_eq!(db.to_save().url, "db02.example");
    assert!(!db.has_changes());

    // Nor is it another address without it.
    let mut loud = server();
    loud.url = "SSH://db02.example:22".into();
    let mut loud = editor(&loud);
    loud.set_kind(EditKind::Login);
    loud.set_text(EntryField::Url, "db02.example:22");
    loud.set_kind(EditKind::Server);
    assert_eq!(loud.changes(), []);
    assert_eq!(loud.to_save().url, "SSH://db02.example:22");
}

/// A name is saved without the blanks around it, so everything else goes by
/// that name as well.
#[test]
fn a_name_with_blanks_counts_as_it_will_be_saved() {
    let mut note = editor(&EntryDraft {
        title: "Plan".into(),
        notes: "hello".into(),
        ..EntryDraft::default()
    });
    assert_eq!(note.kind_after_saving(), EditKind::Note);
    note.add_extra(field(" SAP_CUSTOM ", "x"));
    assert_eq!(note.kind_after_saving(), EditKind::Login);

    let mut mail = new_editor(EditKind::Login);
    mail.set_text(EntryField::Title, "Mail");
    mail.add_extra(field(&format!(" {KEY_HOST}"), "sap01"));
    mail.add_extra(field(&format!(" {KEY_INSTANCE} "), "bad"));
    assert_eq!(mail.kind_after_saving(), EditKind::Sap);
    assert!(matches!(mail.unready(), Some(Unready::Wrong(..))));
    let mut cabin = new_editor(EditKind::Login);
    cabin.add_extra(field(&format!("{KEY_SSID} "), "Guest"));
    assert_eq!(cabin.to_save().standard_icon, Some(12));

    let mut nhp = new_editor(EditKind::Sap);
    nhp.add_extra(field(&format!(" {KEY_SID}"), "NHP"));
    let title = nhp.proposed(&EntryField::Title.into());
    assert_eq!(title.as_deref(), Some("NHP"));

    // One that the file has with them keeps them.
    let mut database = keepass::Database::new();
    let mut root = database.root_mut();
    let mut entry = root.add_entry();
    entry.set_unprotected("Title", "Mail");
    entry.set_unprotected(" Portal ", "north");
    let id = entry.id().to_string();
    let mut mail = editor_in(database, &id);
    mail.set_text(EntryField::Notes, "more");
    assert_eq!(mail.to_save().custom_fields[0].key, " Portal ");
    assert_eq!(mail.changes(), [EntryField::Notes.into()]);
}
