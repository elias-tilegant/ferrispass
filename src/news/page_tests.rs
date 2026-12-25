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

/// Nobody knows what somebody had, so the page says what is true of this
/// version for anybody: neither what 1.0 says to those from 0.9, nor what came
/// with versions they may have had for long.
#[test]
fn without_a_known_version_before_it_is_about_this_one_alone() {
    let text = json!({"en": "Something."});
    let news = |version: &str| {
        json!({"version": version, "sentence": {"en": version}, "to_do": [{"en": version}],
            "rows": [{"label": {"en": version}, "text": text}], "security": {"text": {"en": version}},
            "from_0_9": {"sentence": text, "security": {"text": text}, "to_do": [text]}})
    };
    let words = from_manifest(json!([news("1.0.0"), news("1.1.0"), news("1.2.0")]));
    let page = |before: Before| page(&version("1.2.0"), &before, &words, READER);
    let unknown = page(Before::Unknown);
    assert_eq!(unknown.head, Head::SecurityFirst);
    assert_eq!(unknown.notices.len(), 1);
    assert_eq!(unknown.notices[0].text.as_deref(), Some("1.2.0"));
    assert_eq!(unknown.notices[0].to_do, ["1.2.0"]);
    assert_eq!(unknown.rows.len(), 1);
    assert_eq!(unknown.earlier.len(), 2);
    let from_0_9 = page(Before::V0_9);
    assert_eq!(from_0_9.head, Head::Plain("Something.".into()));
    assert_eq!((from_0_9.notices.len(), from_0_9.rows.len()), (6, 3));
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
