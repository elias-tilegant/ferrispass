use serde_json::{Value, json};

use super::*;
use crate::news::from_manifest;

const VAULT: VaultFacts = VaultFacts {
    trash: true,
    earlier_versions: true,
    master_password: true,
    sap: true,
    sharepoint: true,
};
const READER: Reader<'static> = Reader {
    language: Language::English,
    vaults: &[VAULT],
};

fn version(text: &str) -> Version {
    Version::parse(text).expect("a version")
}

fn had(text: &str) -> Before {
    Before::Version(version(text))
}

/// Somebody who skipped a version would read that a shortcut does two things.
#[test]
fn of_two_sentences_about_one_shortcut_the_newer_one_counts() {
    let change = |version: &str, keys: Value, text: &str| {
        json!({"version": version, "sentence": {"en": "Different."},
            "changed": [{"keys": keys, "text": {"en": text}}]})
    };
    let words = from_manifest(json!([
        change("1.1.0", json!("cmd-k"), "opens the menu."),
        change("1.2.0", json!(null), "Groups are folders."),
        change("1.3.0", json!("cmd-k"), "opens the search."),
        change("1.4.0", json!(null), "Tags have colors."),
    ]));
    let page = page(&version("1.4.0"), &had("1.0.0"), &words, READER);
    let texts: Vec<_> = page.changed.iter().map(|it| it.text.as_str()).collect();
    let expected = [
        "Groups are folders.",
        "opens the search.",
        "Tags have colors.",
    ];
    assert_eq!(texts, expected);
}

#[test]
fn six_of_the_updates_before_are_enough() {
    let all = (0..10).map(|patch| json!({"version": format!("1.0.{patch}")}));
    let words = from_manifest(all.collect());
    let page = page(&version("1.0.9"), &had("1.0.8"), &words, READER);
    let earlier: Vec<_> = page.earlier.iter().map(|it| it.version.patch).collect();
    assert_eq!(earlier, [8, 7, 6, 5, 4, 3]);
}

/// The button would open something the version that runs does not have.
#[test]
fn what_is_not_installed_has_no_buttons() {
    let text = json!({"en": "Large text."});
    let words = from_manifest(json!([{
        "version": "1.1.0",
        "things": [{"id": "security", "name": text, "text": text}],
        "rows": [{"label": text, "text": text, "open": "text_size"}],
    }]));
    let brings = brings(&version("1.0.0"), &version("1.1.0"), &words, READER);
    assert_eq!(brings.rows.len(), 2);
    assert!(brings.rows.iter().all(|row| row.open.is_none()));
    let page = page(&version("1.1.0"), &had("1.0.0"), &words, READER);
    assert_eq!(page.rows[0].open, Some(Open::TextSize), "and then it does");
}
