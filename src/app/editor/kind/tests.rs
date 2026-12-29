use super::*;
use crate::domain::CustomField;
use crate::keepass::EntryFile;
use zeroize::Zeroizing;

fn entry(title: &str, url: &str, extra: &[(&str, &str)]) -> EntryDraft {
    EntryDraft {
        title: title.into(),
        url: url.into(),
        password: Zeroizing::new("x".into()),
        custom_fields: extra
            .iter()
            .map(|(key, value)| CustomField {
                key: (*key).into(),
                value: (*value).into(),
                protected: false,
            })
            .collect(),
        ..EntryDraft::default()
    }
}

#[test]
fn an_entry_is_what_it_holds() {
    let note = EntryDraft {
        title: "Door".into(),
        notes: "The key is under the mat".into(),
        ..EntryDraft::default()
    };
    let mut note_and_more = note.clone();
    note_and_more.username = "alice".into();
    // What somebody adds to a note does not make it something else.
    let plan = Zeroizing::new(b"a plan".to_vec());
    let mut full_note = note.clone();
    full_note.tags = vec!["house".into()];
    full_note.custom_fields = entry("", "", &[("Colour", "blue")]).custom_fields;
    full_note.files = vec![EntryFile::new("Plan.pdf", plan).expect("a small one")];
    let only_a_file = EntryDraft {
        notes: String::new(),
        custom_fields: Vec::new(),
        ..full_note.clone()
    };
    for (fields, kind) in [
        (entry("Mail", "https://mail.example", &[]), EditKind::Login),
        (entry("Mail", "", &[]), EditKind::Login),
        (note, EditKind::Note),
        (note_and_more, EditKind::Login),
        (full_note, EditKind::Note),
        (only_a_file, EditKind::Note),
        (EntryDraft::default(), EditKind::Login),
        (
            entry("db02", "ssh://db02.example:22", &[]),
            EditKind::Server,
        ),
        (entry("db02", " RDP://db02.example", &[]), EditKind::Server),
        (
            entry("db02 vpn", "vnc://db02.example", &[]),
            EditKind::Server,
        ),
        (entry("North VPN", "", &[]), EditKind::Remote),
        (
            entry(
                "North",
                "ssh://db02.example",
                &[("REMOTE_CLIENT", "Citrix")],
            ),
            EditKind::Remote,
        ),
        (
            entry("Cisco Webex", "https://webex.example", &[]),
            EditKind::Login,
        ),
        (
            entry("Cisco VPN", "https://north.example", &[]),
            EditKind::Remote,
        ),
        (entry("Cisco", "", &[]), EditKind::Remote),
        (entry("Cabin", "", &[("SSID", "Gulls")]), EditKind::Wifi),
        (
            entry("Guests", "", &[("SSID", "Cisco-Guest")]),
            EditKind::Wifi,
        ),
        (
            entry("Library", "", &[("Number", "0042"), ("PIN", "4711")]),
            EditKind::Card,
        ),
        (
            entry("Bank", "https://bank.example", &[("PIN", "4711")]),
            EditKind::Login,
        ),
        (entry("NHP 100", "", &[]), EditKind::Sap),
        (entry("North", "", &[("SAP_SID", "NHP")]), EditKind::Sap),
    ] {
        assert_eq!(
            EditKind::of(&fields),
            kind,
            "{} {}",
            fields.title,
            fields.url
        );
    }
}

/// Its icon is all that tells a card that has nothing but a number.
#[test]
fn a_card_with_only_a_number_is_told_by_its_icon() {
    let mut card = EntryDraft {
        title: "Library".into(),
        custom_fields: entry("", "", &[("Number", "0042")]).custom_fields,
        ..EntryDraft::default()
    };
    assert_eq!(EditKind::of(&card), EditKind::Note);
    card.standard_icon = EditKind::Card.standard_icon();
    assert_eq!(EditKind::of(&card), EditKind::Card);
}
