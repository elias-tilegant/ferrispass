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

/// What is on the page decides, not what the version has for others.
#[test]
fn the_head_goes_by_what_the_reader_gets() {
    let only = |only: &str| json!({"name": {"en": "A"}, "text": {"en": "B."}, "only_for": [only]});
    let head = |what: &str, value: Value, sentence: Value| {
        let words = json!({"version": "1.1.0", "sentence": sentence, what: value});
        let words = from_manifest(json!([words]));
        page(&version("1.1.0"), &had("1.0.0"), &words, READER).head
    };
    let says = || json!({"en": "Different."});
    let sentence = || "Different.".to_owned();
    let german = || json!({"de": "Anders."});
    for what in ["things", "changed"] {
        let mine = || json!([only("english")]);
        let others = || json!([only("german")]);
        assert_eq!(head(what, mine(), says()), Head::Moved(sentence()));
        assert_eq!(head(what, others(), says()), Head::Plain(sentence()));
        assert_eq!(head(what, others(), json!(null)), Head::Swept, "{what}");
        assert_eq!(head(what, others(), german()), Head::Swept, "{what}");
        assert_eq!(head(what, mine(), german()), Head::Bare, "{what}");
    }
    // Something is left to do, and only the sentence about it is missing.
    let to_do = || json!([german()]);
    assert_eq!(head("to_do", to_do(), json!(null)), Head::Bare);
    assert_eq!(head("to_do", to_do(), says()), Head::Plain(sentence()));
}

/// Neither of the two vaults has both. With one that has, or while a condition
/// alone is asked for, it is true.
#[test]
fn all_conditions_hold_for_one_vault() {
    let text = json!({"en": "Something."});
    let only = |only: &[&str]| json!({"name": text, "label": text, "text": text, "only_for": only});
    let words = from_manifest(json!([{
        "version": "1.1.0",
        "things": [only(&["trash", "sharepoint"]), only(&["trash"])],
        "rows": [only(&["trash", "sharepoint"]), only(&["sharepoint", "english"])],
        "changed": [only(&["trash", "sharepoint"]), only(&["english"])],
    }]));
    let nothing = VaultFacts::default();
    let trash = VaultFacts {
        trash: true,
        ..nothing
    };
    let sharepoint = VaultFacts {
        sharepoint: true,
        ..nothing
    };
    let count = |vaults: &[VaultFacts]| {
        let language = Language::English;
        let reader = Reader { language, vaults };
        let page = page(&version("1.1.0"), &had("1.0.0"), &words, reader);
        let brings = brings(&version("1.0.0"), &version("1.1.0"), &words, reader);
        assert_eq!(brings.rows.len(), page.things.len() + page.rows.len());
        [page.things.len(), page.rows.len(), page.changed.len()]
    };
    assert_eq!(count(&[trash, sharepoint]), [1, 1, 1]);
    assert_eq!(count(&[trash, VAULT]), [2, 2, 2]);
    assert_eq!(count(&[]), [0, 0, 1], "while everything is locked");
}

/// Somebody new is shown what FerrisPass can do, by the newest version that has
/// anything for them. One that has something only for others has not.
#[test]
fn somebody_new_sees_the_newest_version_with_something_for_them() {
    let thing = |name: &str, only: &str| {
        let thing = json!({"name": {"en": name}, "text": {"en": "B."}, "only_for": [only]});
        json!([thing])
    };
    let shows = |newest: &str| {
        let words = from_manifest(json!([
            {"version": "1.1.0", "things": thing("first", "english")},
            {"version": "1.2.0", "things": thing("second", newest)},
        ]));
        let page = page(&version("1.2.0"), &Before::None, &words, READER);
        page.things.first().map(|thing| thing.name.clone())
    };
    assert_eq!(shows("english").as_deref(), Some("second"));
    assert_eq!(shows("german").as_deref(), Some("first"));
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
