use super::*;
use crate::domain::CustomField;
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
    for (fields, kind) in [
        (entry("Mail", "https://mail.example", &[]), EditKind::Login),
        (entry("Mail", "", &[]), EditKind::Login),
        (note, EditKind::Note),
        (note_and_more, EditKind::Login),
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
