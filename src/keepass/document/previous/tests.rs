use keepass::db::{Database, History};

use super::*;
use crate::domain::{VaultGroup, VaultSnapshot};
use crate::keepass::EntryDraft;

/// An entry whose password was each of `versions` once, the oldest first, as
/// they stand in a file, and is `now`.
fn vault(versions: &[&str], now: &str) -> (VaultDocument, String) {
    let snapshot = VaultSnapshot::new(VaultGroup::default());
    let mut document = VaultDocument::new(Database::new(), snapshot, "pw".into(), None);
    let root = document.database().root().id().to_string();
    let draft = EntryDraft {
        title: "Mail".into(),
        password: Zeroizing::new(now.into()),
        ..EntryDraft::default()
    };
    let id = document.create_entry(&root, &draft).expect("an entry");
    let entry = find_entry_id(&document.database, &id).expect("it is there");
    let mut entry = document.database.entry_mut(entry).expect("it is there");
    let mut history = History::default();
    // `add_entry` puts a version at the front.
    for (age, password) in versions.iter().rev().enumerate() {
        let mut version = Entry::clone(&entry);
        version.set_protected("Password", *password);
        // The clock was wrong: the times run backwards.
        version.times.last_modification = keepass::db::Times::now()
            .checked_add_signed(chrono::Duration::days(i64::try_from(age).expect("few")));
        history.add_entry(version);
    }
    entry.history = Some(history);
    (document, id)
}

fn previous(versions: &[&str], now: &str) -> Option<String> {
    let (document, id) = vault(versions, now);
    let password = document.previous_password(&id);
    assert_eq!(document.has_previous_password(&id), password.is_some());
    password.map(|password| password.to_string())
}

#[test]
fn the_previous_password_is_the_last_other_one() {
    for (versions, now, expected) in [
        (&["first", "second", "third"][..], "now", Some("third")),
        (&["first"], "now", Some("first")),
        // The notes were changed after the password was.
        (&["first", "second", "now"], "now", Some("second")),
        // For a while it had none.
        (&["first", ""], "now", Some("first")),
        (&["first"], "", Some("first")),
        (&["now"], "now", None),
        (&[], "now", None),
    ] {
        let expected = expected.map(str::to_string);
        assert_eq!(previous(versions, now), expected, "{versions:?}, {now}");
    }
    let (document, _) = vault(&["first"], "now");
    assert_eq!(document.previous_password("nobody"), None);
}

#[test]
fn a_vault_can_keep_no_earlier_versions() {
    let (mut document, _) = vault(&[], "now");
    for (limit, keeps) in [
        (None, true),
        (Some(10), true),
        (Some(-1), true),
        (Some(0), false),
    ] {
        document.database.meta.history_max_items = limit;
        assert_eq!(document.keeps_earlier_versions(), keeps, "{limit:?}");
    }
}
