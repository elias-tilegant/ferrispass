use std::collections::BTreeSet;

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
        ("Mia2019Tom!", Short),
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

/// Three words from the lists are never enough, and four always.
#[test]
fn the_line_lies_between_three_and_four_words() {
    for language in [WordLanguage::German, WordLanguage::English] {
        for _ in 0..100 {
            let rolled = RolledWords::roll(language);
            let words: Vec<&str> = rolled.words().collect();
            assert!(judge(&words[..3].join(" ")).is_err(), "{:?}", &words[..3]);
            // Sommer and Engel are on the list as well, and are tried first.
            let is_common = |word: &&str| COMMON_GERMAN.lines().any(|it| it == *word);
            let four: BTreeSet<&&str> = words[..4].iter().filter(|it| !is_common(it)).collect();
            if four.len() == 4 {
                assert_eq!(judge(&words[..4].join(" ")), Ok(()), "{:?}", &words[..4]);
            }
        }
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
