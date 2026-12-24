use std::collections::BTreeSet;

use proptest::prelude::*;

use super::*;

const ABOUT: &[&str] = &["Familie Tausendschön", "Mia Vexler"];

fn judge(password: &str) -> Result<(), TooEasy> {
    judge_master_password(password, ABOUT)
}

#[test]
fn five_words_are_typed_the_way_they_are_shown() {
    for language in [WordLanguage::German, WordLanguage::English] {
        let list: BTreeSet<String> = language.list().lines().map(str::to_lowercase).collect();
        assert_eq!(list.len(), 2048);
        for _ in 0..50 {
            let rolled = RolledWords::roll(language);
            let words: Vec<&str> = rolled.words().collect();
            assert_eq!(words.len(), WORDS);
            assert_eq!(words.join(" "), rolled.password());
            for word in words {
                assert!(list.contains(word), "a word that is not on the list");
                assert!(word.bytes().all(|letter| letter.is_ascii_lowercase()));
            }
        }
    }
    assert_eq!(
        format!("{:?}", RolledWords::roll(WordLanguage::German)),
        "RolledWords(..)"
    );
}

#[test]
fn what_programs_try_first_is_refused_with_its_reason() {
    use TooEasy::*;
    let cases = [
        ("Sommer2026", WordWithYear),
        ("Summer2026", WordWithYear),
        ("sommer 2026", WordWithYear),
        ("Sommer26!", WordWithYear),
        ("2026Dezember", WordWithYear),
        ("Mia1998", WordWithYear),
        ("Jürgen1965", WordWithYear),
        ("Blech", OneWord),
        ("Blech!", OneWord),
        ("Tausendschön", OneWord),
        ("vexler", OneWord),
        ("Mai", OneWord),
        ("Mai26", WordWithYear),
        ("titan kram verlag", Short),
        ("dragon", OnLists),
        ("password", OnLists),
        ("24.12.1990", Date),
        ("24121990", Date),
        ("1990-12-24", Date),
        ("123456", Rows),
        ("12345678", Rows),
        ("qwertz", Rows),
        ("qwertzuiop", Rows),
        ("yxcvbnm", Rows),
        ("aaaaaaaaaaaaaaaa", Rows),
        ("abcdefghijk", Rows),
        ("tuba tuba tuba tuba", Rows),
        ("k7#Q", Short),
        ("Ofen Kurve", Short),
        ("ofen kurve lachs", Short),
        ("Mia2019Tom!", CommonWords),
        ("Mia Vexler 1985!", CommonWords),
        ("vexler familie zuhause 99", CommonWords),
        ("dragon monkey 1985!", CommonWords),
        ("", Short),
    ];
    let other: Vec<_> = cases
        .into_iter()
        .map(|(password, reason)| (password, judge(password), Err(reason)))
        .filter(|(_, judged, expected)| judged != expected)
        .collect();
    assert!(other.is_empty(), "{other:#?}");
}

#[test]
fn a_few_words_that_do_not_belong_together_are_enough() {
    for password in [
        "regen tuba blechdach sieben",
        "rain tuba tin seven",
        "Ofen-Kurve-Lachs-Fahne",
        "abend ader affe ahorn",
        // What the page tells somebody to do with Sommer2026.
        "Sommer2026 regen tuba",
        "Sommer2026 regen tuba lachs",
        "k7#Qm2pXv9!dR",
    ] {
        assert_eq!(judge(password), Ok(()), "{password}");
    }
}

/// Three words from the lists are never enough. Five rolled ones always are,
/// also when one of them is the name of the person.
#[test]
fn three_words_are_too_few_and_five_rolled_ones_pass() {
    for language in [WordLanguage::German, WordLanguage::English] {
        for _ in 0..100 {
            let rolled = RolledWords::roll(language);
            let words: Vec<&str> = rolled.words().collect();
            assert!(judge(&words[..3].join(" ")).is_err(), "{:?}", &words[..3]);
            assert_eq!(judge(rolled.password()), Ok(()), "{words:?}");
        }
        // The same ones each time: about two rolls in ten thousand have a name
        // and four words that everybody takes.
        let list: Vec<String> = language.list().lines().map(str::to_lowercase).collect();
        for first in 0..100 {
            let words: Vec<&str> = (0..WORDS)
                .map(|n| &*list[(first * 97 + n * 419) % list.len()])
                .collect();
            let judged = judge_master_password(&words.join(" "), &words[..1]);
            assert_eq!(judged, Ok(()), "{words:?}");
        }
    }
}

#[test]
fn no_word_is_rolled_twice() {
    for _ in 0..3000 {
        let rolled = RolledWords::roll(WordLanguage::German);
        let words: BTreeSet<&str> = rolled.words().collect();
        assert_eq!(words.len(), WORDS, "{:?}", rolled.password());
    }
}

/// A word that is on our lists as well stays as cheap as it is.
#[test]
fn a_name_on_our_lists_is_still_a_name() {
    for (password, about) in [
        ("Mark King 1985!", vec!["Mark King"]),
        ("mark king home 99", vec!["Mark King", "Home"]),
        ("mark-king.home", vec!["Mark King", "Home"]),
        ("MarkKingHomeKing", vec!["Mark King", "Home"]),
        ("Anna Engel 1985!", vec!["Anna Engel"]),
        ("anna engel zuhause 99", vec!["Anna Engel", "Zuhause"]),
        ("Engel, Anna: Zuhause", vec!["Anna Engel", "Zuhause"]),
    ] {
        let judged = judge_master_password(password, &about);
        assert_eq!(judged, Err(TooEasy::CommonWords), "{password}");
        // With two words that nobody expects it is a good one.
        let more = format!("{password} ofen kurve lachs");
        assert_eq!(judge_master_password(&more, &about), Ok(()), "{more}");
    }
}

/// The library alone knows these letters again, and both names are on the
/// English list as well.
#[test]
fn a_name_with_digits_for_letters_is_still_a_name() {
    for password in ["M4rk K1ng 1985!", "m4rk k1ng h0me"] {
        let judged = judge_master_password(password, &["Mark King", "Home"]);
        assert!(judged.is_err(), "{password}");
    }
}

#[test]
fn each_word_is_known_by_its_first_place() {
    let known = known_words(&["Mark King", "Zuhause"]);
    assert_eq!(known[..3], ["Mark", "King", "Zuhause"]);
    let words = known.iter().filter(|word| !word.is_empty());
    let mut seen = BTreeSet::new();
    for word in words {
        assert!(seen.insert(word.to_lowercase()), "{word} is there twice");
    }
    // Nothing from our lists is cheaper than another word on them.
    let first = known.iter().position(|word| *word == "Abend").unwrap();
    assert!(first as f64 + 1.0 >= LISTED);
}

#[test]
fn signs_between_letters_that_make_no_word_count() {
    for password in ["k9-m2!x7#p4", "8v-2q_9x.4m/7z", "-x7.k2_p9+w4,"] {
        assert_eq!(judge(password), Ok(()), "{password}");
    }
    // Between words they are the first thing to try.
    for password in [
        "ofen_kurve-lachs",
        "ofen.kurve.lachs",
        "Ofen / Kurve, Lachs",
    ] {
        assert_eq!(judge(password), Err(TooEasy::Short), "{password}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 100, ..ProptestConfig::default() })]

    /// What a password manager rolls is never refused, whatever is in it.
    #[test]
    fn random_signs_are_good(password in "[!-~]{16,24}") {
        prop_assert_eq!(judge(&password), Ok(()));
    }

    /// Random signs that are cut into groups are as good as in one piece.
    #[test]
    fn groups_of_random_signs_are_good(groups in prop::collection::vec("[a-z0-9]{3}", 5..7)) {
        prop_assert_eq!(judge(&groups.join("-")), Ok(()));
    }
}

#[test]
fn names_around_the_vault_are_easy_and_others_are_not() {
    // Nobody would try this one, unless it is the name of the person.
    let name = "Quendelmarx Obervogt";
    assert_eq!(judge_master_password(name, &[]), Ok(()));
    assert!(judge_master_password(name, &["Quendelmarx Obervogt"]).is_err());
}

#[test]
fn the_lists_are_plain_words() {
    for list in [ROWS, COMMON_GERMAN] {
        let words: Vec<&str> = list.lines().collect();
        let distinct: BTreeSet<&&str> = words.iter().collect();
        assert_eq!(distinct.len(), words.len());
        for word in words {
            assert_eq!(word, word.to_lowercase().trim());
            assert!(!word.is_empty());
        }
    }
}
