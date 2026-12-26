//! What is in `news/` keeps the rules of `news/README.md`, and what comes from
//! outside cannot do harm.

use std::collections::BTreeSet;
use std::path::Path;

use proptest::prelude::*;
use serde_json::json;

use super::super::page::{Reader, VaultFacts, brings, closes_a_hole};
use super::super::version::release;
use super::*;

fn files() -> Vec<(&'static str, Value)> {
    INSIDE
        .iter()
        .map(|(name, text)| {
            let value = serde_json::from_str(text).unwrap_or_else(|err| panic!("{name}: {err}"));
            (*name, value)
        })
        .collect()
}

/// Every pair of texts below `value` with its place and the object it is in.
fn pairs<'a>(
    place: String,
    value: &'a Value,
    within: &'a Value,
) -> Vec<(String, &'a Value, &'a Value)> {
    match value {
        Value::Object(fields) if fields.contains_key("de") || fields.contains_key("en") => {
            vec![(place, value, within)]
        }
        Value::Object(fields) => fields
            .iter()
            .flat_map(|(key, inner)| pairs(format!("{place}.{key}"), inner, value))
            .collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .flat_map(|(at, inner)| pairs(format!("{place}.{at}"), inner, value))
            .collect(),
        _ => Vec::new(),
    }
}

/// The texts of all versions, for the test that holds every text of the app
/// to `design/glossary.toml`.
pub(crate) fn texts() -> Vec<(Language, String, String)> {
    let mut texts = Vec::new();
    for (name, value) in files() {
        for (place, pair, _) in pairs(format!("news.{name}"), &value, &value) {
            for language in Language::ALL {
                if let Some(text) = pair[language.code()].as_str() {
                    texts.push((language, place.clone(), text.to_owned()));
                }
            }
        }
    }
    texts
}

#[test]
fn every_file_is_in_the_app_and_is_read_to_the_last_word() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("news");
    let there: BTreeSet<String> = std::fs::read_dir(folder)
        .expect("the folder news")
        .map(|entry| {
            entry
                .expect("a file")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter_map(|name| Some(name.strip_suffix(".json")?.to_owned()))
        .collect();
    let inside: BTreeSet<String> = INSIDE.iter().map(|(name, _)| (*name).to_owned()).collect();
    assert_eq!(there, inside, "a file in news/ has to be in INSIDE as well");
    for (name, value) in files() {
        let words: Release =
            serde_json::from_value(value.clone()).unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!(words.version.to_string(), name);
        let read = serde_json::to_value(&words).expect("words");
        assert_eq!(read, value, "news/{name}.json has something nobody reads");
    }
}

/// A release without words would leave people wondering what has changed, and
/// they cannot be added later. A test build may be without. Words for a
/// version that is still to come do not matter here: they can be written long
/// before its number is in Cargo.toml.
#[test]
fn a_release_has_its_words() {
    let running = Version::parse(crate::app::APP_VERSION).expect("the version in Cargo.toml");
    let has_words = inside().iter().any(|words| words.version == running);
    assert!(
        has_words || !running.pre.is_empty(),
        "Cargo.toml says {running}, and news/{running}.json is missing. FerrisPass tells people \
         after the update what is new, and news/README.md says how to write it. Then add the \
         file to INSIDE in src/news/words.rs"
    );
}

#[test]
fn every_text_is_in_both_languages_unless_it_is_true_in_one() {
    for (name, value) in files() {
        for (place, pair, within) in pairs(format!("news/{name}"), &value, &value) {
            let only = |language: &str| {
                let conditions = within["only_for"].as_array();
                conditions.is_some_and(|all| all.iter().any(|one| one == language))
            };
            assert!(
                pair.get("de").is_some() || only("english"),
                "{place}: no German"
            );
            assert!(
                pair.get("en").is_some() || only("german"),
                "{place}: no English"
            );
        }
    }
}

fn sentences(text: &str) -> usize {
    let ends = text.char_indices().filter(|&(at, c)| {
        let after = &text[at + c.len_utf8()..];
        matches!(c, '.' | '?' | '!') && (after.is_empty() || after.starts_with(' '))
    });
    ends.count()
}

#[test]
fn the_words_keep_their_own_rules() {
    for words in inside() {
        let version = &words.version;
        assert!(words.headline.is_some(), "{version}: no headline");
        assert!(words.things.len() <= 2, "{version}: more than two pictures");
        assert!(words.rows.len() <= 6, "{version}: more than six rows");
        let ids: Vec<_> = words.things.iter().map(|thing| thing.id).collect();
        assert!(
            ids.iter().all(Option::is_some),
            "{version}: a thing without its picture"
        );
        assert!(
            ids.len() < 2 || ids[0] != ids[1],
            "{version}: a picture twice"
        );
        // Otherwise the page would say that there is nothing to do, or nothing.
        let is_small =
            words.to_do.is_empty() && words.things.is_empty() && words.changed.is_empty();
        assert!(
            is_small || words.security.is_some() || words.sentence.is_some(),
            "{version}: needs a sentence under its title"
        );
        let holes = words.security.iter().map(|hole| (hole, true));
        let old = words
            .from_0_9
            .iter()
            .filter_map(|old| old.security.as_ref());
        for (hole, is_offered) in holes.chain(old.map(|hole| (hole, false))) {
            assert!(
                hole.title.is_some() && hole.text.is_some(),
                "{version}: half a notice"
            );
            assert_eq!(
                hole.still_open.is_some(),
                is_offered,
                "{version}: before the update"
            );
        }
        for change in &words.changed {
            if let Some(keys) = &change.keys {
                gpui::Keystroke::parse_with_os(keys, gpui::OperatingSystem::Mac)
                    .unwrap_or_else(|err| panic!("{version}: {err}"));
            }
        }
    }
    for (_, place, text) in texts() {
        let most = if place.contains("security") { 3 } else { 2 };
        assert!(sentences(&text) <= most, "{place}: too many sentences");
        let is_a_name = ["headline", "title", "label", "name"]
            .iter()
            .any(|name| place.ends_with(name));
        assert_eq!(
            text.ends_with(['.', '?']),
            !is_a_name,
            "{place}: how it ends"
        );
    }
}

fn read(value: Value) -> Vec<Release> {
    from_manifest(json!([value]))
}

/// What cannot be read is left out. The rest stays.
#[test]
fn a_later_kind_of_words_loses_only_what_nobody_can_read() {
    let good = json!({"de": "Gut.", "en": "Good."});
    let words = read(json!({
        "version": "1.0.2", "date": "soon", "mood": "cheerful",
        "headline": 7, "sentence": good,
        "to_do": [good, 5, {"de": 1}, good],
        "changed": "nothing",
        "things": [
            {"id": "video", "name": good, "text": good},
            {"name": good},
            {"name": good, "text": good, "only_for": "sap"},
            {"name": good, "text": good, "only_for": ["people_with_a_printer"]},
        ],
        "rows": [
            {"label": good, "text": good, "open": "browser"},
            {"label": good, "text": {"fr": "Bon."}},
            {"label": good, "text": good, "only_for": ["people_with_a_printer"]},
            {"label": good, "text": good, "only_for": "sap"},
            {"label": good, "text": good, "only_for": [{"language": "en"}]},
        ],
    }));
    let [words] = &words[..] else {
        panic!("{words:?}");
    };
    assert_eq!((words.date, &words.headline), (None, &None));
    assert!(words.sentence.is_some());
    assert_eq!(words.to_do.len(), 2);
    assert_eq!(words.changed, []);
    assert_eq!(words.things.len(), 2);
    assert_eq!(words.things[0].id, None);
    assert_eq!(words.things[1].only_for, [OnlyFor::Unknown]);
    // The last two say for whom they are in a way nobody understands, so they
    // are for nobody. The one before has a condition that never holds.
    assert_eq!(words.rows.len(), 2);
    assert_eq!(words.rows[0].open, None);
    assert_eq!(words.rows[1].only_for, [OnlyFor::Unknown]);
}

#[test]
fn a_hole_counts_whatever_is_said_about_it() {
    for (security, is_one) in [
        (json!(null), false),
        (json!(false), false),
        (json!(true), true),
        (json!({}), true),
        (json!("closed"), true),
        (json!({"title": {"de": 3}, "severity": "high"}), true),
    ] {
        let words = read(json!({"version": "1.0.2", "security": security}));
        assert_eq!(words[0].security.is_some(), is_one, "{security}");
    }
    assert_eq!(read(json!({"version": "1.0.2"}))[0].security, None);
}

#[test]
fn a_manifest_that_says_nothing_useful_has_no_words() {
    for nothing in [
        json!(null),
        json!("1.0.2"),
        json!({"version": "1.0.2"}),
        json!([]),
        json!([null, 1, "1.0.2", {}, {"version": 1}, {"version": "one"}]),
        // Words are for a release, and a test build has the same.
        json!([{"version": "1.0.2-pre.1"}]),
    ] {
        assert_eq!(from_manifest(nothing.clone()), [], "{nothing}");
    }
    let endless = (0..100)
        .rev()
        .map(|patch| json!({"version": format!("1.0.{patch}")}));
    let words = from_manifest(endless.collect());
    assert_eq!(words.len(), RELEASES);
    let newest = words.last().expect("words").version.patch;
    assert_eq!(newest, 99, "the first ones of the list");
    let twice = json!([
        {"version": "1.0.2", "headline": {"en": "First"}},
        {"version": "1.0.1"},
        {"version": "1.0.2", "headline": {"en": "Second"}},
    ]);
    let words = from_manifest(twice);
    assert_eq!(words.len(), 2);
    let headline = words[1].headline.as_ref().expect("a headline");
    assert_eq!(headline.in_language(Language::English), Some("First"));
}

#[test]
fn a_text_is_whole_and_visible_or_not_there() {
    let is_read = |text: String| {
        let words: Result<Words, _> = serde_json::from_value(json!({ "en": text }));
        words.is_ok()
    };
    assert!(is_read("Press ⌘C, then “OK” … 42\u{a0}% - done".into()));
    assert!(is_read("ß".repeat(LONGEST)));
    assert!(!is_read("ß".repeat(LONGEST + 1)));
    assert!(!is_read("a".repeat(10_000_000)));
    for hidden in ["\u{202e}", "\u{200b}", "\n", "\u{0}", "\u{2066}", "\t"] {
        assert!(!is_read(format!("Pay{hidden}now")), "{hidden:?}");
        assert!(!is_read(hidden.into()), "{hidden:?}");
    }
    let named = |letters: usize| {
        let label = json!({"en": "a".repeat(letters)});
        let row = json!({"label": label, "text": {"en": "Text."}});
        read(json!({"version": "1.0.2", "headline": label, "rows": [row]}))[0].clone()
    };
    let fits = named(LONGEST_NAME);
    assert!(fits.headline.is_some() && fits.rows.len() == 1);
    let too_long = named(LONGEST_NAME + 1);
    assert!(too_long.headline.is_none() && too_long.rows.is_empty());
}

/// A German name is often the longer one. Whoever reads English does not lose
/// the row for that.
#[test]
fn a_name_too_long_in_one_language_is_there_in_the_other() {
    let name = json!({"de": "a".repeat(LONGEST_NAME + 1), "en": "Files"});
    let text = json!({"de": "Dateien bleiben.", "en": "Files stay."});
    let one = json!({"name": name, "label": name, "text": text});
    let words = read(
        json!({"version": "1.0.2", "headline": name, "rows": [one], "things": [one],
        "security": {"title": name}}),
    );
    let [words] = &words[..] else {
        panic!("{words:?}");
    };
    let names = [
        words.headline.as_ref(),
        words.rows.first().map(|row| &row.label),
        words.things.first().map(|thing| &thing.name),
        words.security.as_ref().and_then(|hole| hole.title.as_ref()),
    ];
    for (number, name) in names.into_iter().enumerate() {
        let name = name.unwrap_or_else(|| panic!("name {number} is gone"));
        assert_eq!(name.in_language(Language::English), Some("Files"));
        assert_eq!(name.in_language(Language::German), None);
    }
}

/// Any JSON, built from the names the reader looks for.
fn anything() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        ".{0,12}".prop_map(Value::from),
        (0..6u64).prop_map(|patch| json!(format!("1.0.{patch}"))),
        Just(json!("a".repeat(LONGEST + 1))),
        Just(json!("sharepoint")),
    ];
    leaf.prop_recursive(6, 200, 14, |inner| {
        let name = prop::sample::select(vec![
            "version",
            "date",
            "headline",
            "sentence",
            "from_0_9",
            "security",
            "to_do",
            "changed",
            "things",
            "rows",
            "label",
            "name",
            "text",
            "title",
            "still_open",
            "only_for",
            "open",
            "keys",
            "id",
            "de",
            "en",
        ]);
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..14).prop_map(Value::from),
            prop::collection::btree_map(name.prop_map(str::to_owned), inner, 0..14)
                .prop_map(|fields| Value::Object(fields.into_iter().collect())),
        ]
    })
}

proptest! {
    /// Whatever is signed, the page about the update has a bounded number of
    /// texts of a bounded length, and none of them hides a sign.
    #[test]
    fn no_manifest_breaks_the_page(
        versions in prop::collection::vec((0..6u64, anything()), 0..20),
        rows in anything(),
        german in any::<bool>(),
    ) {
        let news = versions.into_iter().map(|(patch, mut value)| {
            if let Value::Object(fields) = &mut value {
                fields.insert("version".into(), json!(format!("1.0.{patch}")));
                fields.insert("rows".into(), rows.clone());
            }
            value
        });
        let words = from_manifest(news.collect());
        prop_assert!(words.len() <= RELEASES);
        let everything = VaultFacts {
            trash: true, earlier_versions: true, master_password: true, sap: true, sharepoint: true,
        };
        let language = if german { Language::German } else { Language::English };
        let reader = Reader { language, vaults: &[everything] };
        let (running, offered) = (Version::new(1, 0, 1), Version::new(1, 0, 4));
        let brings = brings(&running, &offered, &words, reader);
        prop_assert_eq!(brings.holes > 0, closes_a_hole(&running, &offered, &words));
        prop_assert!(brings.rows.len() <= 3 * 2 * MOST && brings.to_do.len() <= 3 * MOST);
        prop_assert!(brings.about_the_holes.len() <= brings.holes);
        let rows = brings.rows.iter().flat_map(|row| [&row.label, &row.text]);
        for text in rows.chain(&brings.to_do).chain(&brings.about_the_holes) {
            prop_assert!(!text.is_empty() && text.chars().count() <= LONGEST);
            let hides = text.contains(['\n', '\u{202e}', '\u{200b}']);
            prop_assert!(!hides);
        }
        prop_assert!(brings.rows.iter().all(|row| row.open.is_none()));
        prop_assert!(words.iter().all(|words| words.version == release(&words.version)));
    }
}
