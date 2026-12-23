use super::super::testing::{editor, field, new_editor, system};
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
            vec!["Website", "User", "Password", "Notes"],
        ),
        (EditKind::Note, vec!["Note"]),
        (
            EditKind::Server,
            vec!["Address", "Connect with, Port", "User", "Password", "Notes"],
        ),
        (
            EditKind::Remote,
            vec!["App, Portal", "User", "Password", "Notes"],
        ),
        (
            EditKind::Sap,
            vec![
                "SID, SAP client, System number",
                "User",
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
    assert_eq!(EditKind::from_key("wifi"), None);
}

/// Every kind changed into every other one, and back.
#[test]
fn changing_the_kind_loses_nothing() {
    let mut remote = login();
    remote.custom_fields = vec![field(KEY_REMOTE_CLIENT, "Citrix"), field("PIN", "12")];
    let mut sap = system();
    sap.url = "https://sap.example".into();
    sap.otp = Zeroizing::new("JBSWY3DPEHPK3PXP".into());
    for fields in [login(), server(), remote, sap] {
        for kind in EditKind::ALL {
            let mut editor = editor(&fields);
            let fields = editor.fields().clone();
            let from = editor.kind();
            editor.set_kind(kind);
            assert_eq!(*editor.fields(), fields, "{from:?} to {kind:?}");
            let shown: Vec<FormField> = editor
                .lines()
                .into_iter()
                .flatten()
                .map(|slot| slot.field)
                .collect();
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
            let changed = (kind != from).then_some(FormField::Kind);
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
    assert_eq!(labels(&mail), ["Note", "-Website", "-User", "-Password"]);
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
    assert_eq!(db.fields().url, "ssh://db02.example");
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

#[test]
fn what_is_not_there_can_be_added_and_removed() {
    use Addition::{File, OneTimeCode, OwnField, Tags, ValidUntil};
    let mut mail = editor(&login());
    assert_eq!(
        mail.additions(),
        [OneTimeCode, ValidUntil, Tags, OwnField, File]
    );
    mail.add(OwnField);
    mail.add(Tags);
    mail.add(OneTimeCode);
    mail.add(ValidUntil);
    assert_eq!(mail.additions(), [OwnField, File]);
    assert_eq!(
        labels(&mail)[3..],
        ["-One-time code", "-Valid until", "-Tags", "-", "Notes"]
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
    assert_eq!(labels(&mail), ["Website", "User", "Password", "Notes"]);

    // A note offers less, and shows what it has all the same.
    let note = EntryDraft {
        title: "Door".into(),
        notes: "Under the mat".into(),
        ..EntryDraft::default()
    };
    let mut note = editor(&note);
    assert_eq!(note.additions(), [Tags, OwnField, File]);
    note.set_text(EntryField::OneTimeCode, "JBSWY3DPEHPK3PXP");
    assert_eq!(labels(&note), ["Note", "-One-time code"]);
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

/// The quick button of the old editor leaves fields without a value behind.
#[test]
fn an_empty_field_of_another_kind_is_not_shown() {
    let mut mail = login();
    mail.custom_fields = vec![field(KEY_HOST, ""), field("Empty", "")];
    let mail = editor(&mail);
    assert_eq!(
        labels(&mail),
        ["Website", "User", "Password", "-Empty", "Notes"]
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

    let mut nhp = editor(&system());
    nhp.set_text(EntryField::Title, "");
    nhp.set_text(extra(KEY_SID), "NHP");
    nhp.set_text(extra(KEY_CLIENT), "100");
    assert!(!nhp.is_changed(&EntryField::Title.into()), "the same name");
    nhp.set_text(extra(KEY_CLIENT), "200");
    assert!(nhp.is_changed(&EntryField::Title.into()));
    assert_eq!(nhp.to_save().title, "NHP 200");

    // Somebody left it without a name, and this edit is about the notes.
    let mut old = login();
    old.title = String::new();
    let mut old = editor(&old);
    old.set_text(EntryField::Notes, "x");
    assert_eq!(old.to_save().title, "");
    assert_eq!(old.changes(), [EntryField::Notes.into()]);
}
