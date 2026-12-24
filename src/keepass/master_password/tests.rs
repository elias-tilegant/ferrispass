use std::collections::BTreeSet;

use proptest::prelude::*;
use rand::rngs::StdRng;
use rand::{Rng as _, SeedableRng as _};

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

/// What people do to a word so that it looks like none.
fn dressed_up(word: &str, roll: &mut StdRng) -> String {
    let word = match roll.random_range(0..3) {
        0 => word.to_lowercase(),
        1 => word.to_uppercase(),
        _ => word.to_string(),
    };
    if roll.random_range(0..2) == 0 {
        return word;
    }
    let all = roll.random_range(0..2) == 0;
    let signs = word
        .chars()
        .map(|letter| match letter.to_ascii_lowercase() {
            'a' if all => '4',
            'e' => '3',
            'i' if all => '1',
            'l' if all && letter.is_lowercase() => '1',
            'o' => '0',
            's' if all => '$',
            't' if all => '7',
            _ => letter,
        });
    signs.collect()
}

/// The answer without the reason, which takes longer than all the rest.
fn is_let_in(password: &str, about: &[&str]) -> bool {
    easiest_way(password, &known_words(about)).tries >= ENOUGH
}

fn one_of<'a>(all: &[&'a str], roll: &mut StdRng) -> &'a str {
    all[roll.random_range(0..all.len())]
}

/// Single examples only show that somebody has thought of them. These are put
/// together the way people do it, some hundred of each kind.
#[test]
fn what_people_make_of_names_and_years_is_refused() {
    const FIRST: &[&str] = &[
        "Mark", "Anna", "Thomas", "Julia", "Jennifer", "Jessica", "Michael", "Stefan", "Laura",
        "Peter", "Sabine", "Lukas",
    ];
    const LAST: &[&str] = &[
        "Wolf",
        "Müller",
        "Schmidt",
        "Johnson",
        "King",
        "Weber",
        "Fischer",
        "Becker",
        "Smith",
        "Çelik",
        "Nováková",
    ];
    const WORD: &[&str] = &[
        "home", "familie", "passwort", "password", "sommer", "berlin", "love", "secret", "tresor",
        "hund", "dragon", "katze",
    ];
    const BETWEEN: &[&str] = &["", "", " ", "-", ".", "_", ":", "!", "#", "&", "*", "="];
    const END: &[&str] = &["", "!", "!!", "1", "123", "?", "#1", "$", "!1", "007"];

    for kind in [
        "name, name, year",
        "name, name, word, year",
        "two first names, year",
        "word, digits, year",
        "name, letter by letter",
    ] {
        let mut roll = StdRng::seed_from_u64(7);
        let mut let_in = Vec::new();
        for _ in 0..300 {
            let (first, last) = (one_of(FIRST, &mut roll), one_of(LAST, &mut roll));
            let between = one_of(BETWEEN, &mut roll);
            let year = roll.random_range(1950..2027).to_string();
            let owner = format!("{first} {last}");
            let mut dress = |word| dressed_up(word, &mut roll);
            let (parts, about) = match kind {
                "name, name, year" => (vec![dress(first), dress(last), year], &*owner),
                "name, name, word, year" => {
                    let word = one_of(WORD, &mut roll);
                    let mut dress = |word| dressed_up(word, &mut roll);
                    (vec![dress(first), dress(last), dress(word), year], &*owner)
                }
                "two first names, year" => {
                    let other = one_of(FIRST, &mut roll);
                    let mut dress = |word| dressed_up(word, &mut roll);
                    (vec![dress(first), dress(other), year], "")
                }
                "word, digits, year" => {
                    let word = one_of(WORD, &mut roll);
                    let times = roll.random_range(3..8);
                    let digits = roll.random_range(0..10).to_string().repeat(times);
                    (vec![dressed_up(word, &mut roll), digits, year], "")
                }
                _ => {
                    let letters = format!("{first}{last}");
                    (letters.chars().map(String::from).collect(), &*owner)
                }
            };
            let end = one_of(END, &mut roll);
            let password = format!("{}{end}", parts.join(between));
            if is_let_in(&password, &[about]) {
                let_in.push(password);
            }
        }
        assert!(let_in.is_empty(), "{kind}: {let_in:?}");
    }
}

/// The other side: nobody is sent away with a good one.
#[test]
fn random_signs_and_four_words_are_let_in() {
    let mut roll = StdRng::seed_from_u64(7);
    let about = ["Mark King", "Home"];
    for (signs, most) in [(11, 50), (12, 25), (13, 5), (14, 1)] {
        let mut refused = Vec::new();
        for _ in 0..300 {
            let mut one = || char::from(roll.random_range(b'!'..=b'~'));
            let password: String = (0..signs).map(|_| one()).collect();
            if !is_let_in(&password, &about) {
                refused.push(password);
            }
        }
        assert!(refused.len() <= most, "{signs} signs: {refused:?}");
    }
    for language in [WordLanguage::German, WordLanguage::English] {
        let list: Vec<&str> = language.list().lines().collect();
        for between in [" ", "", ":"] {
            let mut refused = Vec::new();
            for _ in 0..100 {
                let words: Vec<&str> = (0..4).map(|_| one_of(&list, &mut roll)).collect();
                let password = words.join(between);
                if !is_let_in(&password, &about) {
                    refused.push(password);
                }
            }
            assert!(refused.len() <= 5, "four words: {refused:?}");
        }
    }
}

/// One password for each way to hide a word.
#[test]
fn a_name_that_is_dressed_up_is_still_a_name() {
    for (password, about) in [
        ("M4rk K1ng 1985!", vec!["Mark King"]),
        ("m4rk k1ng h0me", vec!["Mark King", "Home"]),
        ("m4rk:w0lf:1985!", vec!["Mark Wolf"]),
        ("M1ch431 1985!", vec!["Michael King"]),
        ("mArK wOlF 1985!", vec!["Mark Wolf"]),
        ("M*a*r*k*W*o*l*f*1*9*8*5", vec!["Mark Wolf"]),
        ("Mark King 777777 1985!", vec!["Mark King"]),
        ("Mark King !!!!!! 1985", vec!["Mark King"]),
        ("PauIa Wa11ner 1985", vec!["Paula Wallner"]),
        ("nehcsdnesuaT eilimaF", vec!["Familie Tausendschen"]),
        // As two characters, the letter and what stands above or below it.
        ("Mu\u{308}ller-Ko\u{308}nig", vec!["Müller König"]),
        ("Müller-König", vec!["Mu\u{308}ller Ko\u{308}nig"]),
        ("Muller Celik 1985", vec!["Müller Çelik"]),
        // Nobody's name, but each of them is on every list.
        ("jenniferjessicajohnson1985!", vec![]),
        ("!jenniferjohnson:1985!", vec![]),
        // Eleven signs, but only three different ones.
        (" +. .+ +.+ ", vec![]),
        ("k#k#7#k7#7k#k77", vec![]),
    ] {
        let judged = judge_master_password(password, &about);
        assert!(judged.is_err(), "{password}");
    }
}

/// A few letters in the middle of random signs are no word that somebody
/// would try there.
#[test]
fn a_word_by_chance_does_no_harm() {
    for password in [
        "9#K2!ThE7$x4@",
        "x7!ThE-9q#AnD-4m",
        "k9!2x7#-t_h-e",
        "k9!2x7#-t_h-a.t",
        "7q!9zmAc4$x2#",
        "F0&<iS._1>9$$m",
        "@/9!;;+B1CXx8!",
    ] {
        let judged = judge_master_password(password, &["Elias's Mac"]);
        assert_eq!(judged, Ok(()), "{password}");
    }
}

/// Somebody pastes a whole file. The page judges with each key press.
#[test]
fn a_long_text_is_judged_at_its_beginning() {
    let start = std::time::Instant::now();
    let long = "a1b2".repeat(250_000);
    assert_eq!(judge(&long), Err(TooEasy::Rows));
    let words = "regen tuba blechdach sieben ".repeat(40_000);
    assert_eq!(judge(&words), Ok(()));
    // One letter that is two in small letters.
    assert!(judge(&"İ".repeat(LOOKED_AT + 1)).is_err());
    assert!(start.elapsed().as_secs() < 5);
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
