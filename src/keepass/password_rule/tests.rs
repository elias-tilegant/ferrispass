use std::collections::{BTreeMap, BTreeSet};

use super::*;

const LANGUAGES: [WordLanguage; 2] = [WordLanguage::English, WordLanguage::German];

fn rolls(rule: PasswordRule) -> Vec<Zeroizing<String>> {
    (0..300).map(|_| rule.roll(WordLanguage::English)).collect()
}

/// Every number a draw can have, in order and over again. All sides come up
/// equally often only if the numbers that do not fill a round are thrown away.
#[test]
fn no_side_of_the_dice_is_favored() {
    for sides in [2, 8, 10, 26, 62, 81, 83, 2048] {
        let mut next: u16 = 0;
        let numbers = |bytes: &mut [u8]| {
            for two in bytes.as_chunks_mut().0 {
                *two = next.to_le_bytes();
                next = next.wrapping_add(1);
            }
        };
        let mut dice = Dice::new(numbers);
        let twice = 2 * ((1 << 16) / sides);
        let mut seen = vec![0; sides];
        for _ in 0..twice * sides {
            seen[dice.below(sides)] += 1;
        }
        assert_eq!(seen, vec![twice; sides], "with {sides} sides");
    }
}

#[test]
fn the_system_fills_every_byte() {
    let mut seen = [false; 64];
    for _ in 0..40 {
        let mut bytes = [0; 64];
        from_the_system(&mut bytes);
        for (seen, byte) in seen.iter_mut().zip(bytes) {
            *seen |= byte != 0;
        }
    }
    assert_eq!(seen, [true; 64]);
}

#[test]
fn a_mixed_password_has_some_of_everything() {
    for symbols in [true, false] {
        let rule = PasswordRule::new(RuleKind::Mixed)
            .with_length(8)
            .with_symbols(symbols);
        for password in rolls(rule) {
            assert_eq!(password.len(), 8);
            let has = |class: &[u8]| password.bytes().any(|c| class.contains(&c));
            assert!(has(UPPER) && has(LOWER) && has(DIGITS), "{}", *password);
            assert_eq!(has(SYMBOLS), symbols, "{}", *password);
        }
    }
}

/// SAP GUI cannot take `&` and `=` from its launch file, and SAP refuses a
/// password that begins with `!` or `?`. Both come up everywhere else.
#[test]
fn a_password_for_sap_gui_is_one_it_takes() {
    let rule = PasswordRule::new(RuleKind::SapGui).with_length(8);
    let mut later = false;
    for password in (0..4).flat_map(|_| rolls(rule)) {
        assert!(!password.contains(['&', '=']), "{}", *password);
        assert!(!password.starts_with(['!', '?']), "{}", *password);
        assert!(password.bytes().any(|c| SAP_SYMBOLS.contains(&c)));
        later |= password.contains(['!', '?']);
    }
    assert!(later, "they are fine further on");
    let mut kept: Vec<u8> = SYMBOLS.to_vec();
    kept.retain(|c| !b"&=".contains(c));
    assert_eq!(SAP_SYMBOLS, kept, "nothing else is missing");
    let sizes = [(26, 26), (26, 26), (10, 10), (19, 17)];
    let sizes = sizes.map(|(all, first)| ClassSize { all, first });
    assert_eq!(rule.bits(), bits_with_every_class(&sizes, 8));
}

#[test]
fn nothing_easy_to_type_looks_like_something_else() {
    let mut seen = BTreeSet::new();
    for password in rolls(PasswordRule::new(RuleKind::EasyToType)) {
        assert_eq!(password.len(), 16);
        assert!(password.bytes().any(|c| c.is_ascii_lowercase()));
        assert!(password.bytes().any(|c| c.is_ascii_digit()));
        seen.extend(password.chars());
    }
    for alike in ["0o", "1li", "2z", "5s", "6b", "8b", "9q", "yz"] {
        let both = alike.chars().filter(|c| seen.contains(c)).count();
        assert!(both <= 1, "{alike} are mixed up");
    }
    assert!(
        !seen.contains(&'y') && !seen.contains(&'z'),
        "keys that move"
    );
    assert_eq!(seen.len(), 26, "all of them come up");
}

#[test]
fn digits_are_digits() {
    for password in rolls(PasswordRule::new(RuleKind::Digits)) {
        assert_eq!(password.len(), 6);
        assert!(password.bytes().all(|c| c.is_ascii_digit()));
    }
}

#[test]
fn words_come_from_the_list_of_the_language() {
    for language in LANGUAGES {
        let list: BTreeSet<&str> = language.list().lines().collect();
        let rule = PasswordRule::new(RuleKind::Words);
        for _ in 0..100 {
            let password = rule.roll(language);
            let words: Vec<&str> = password.split('-').collect();
            assert_eq!(words.len(), 6);
            assert!(words.iter().all(|word| list.contains(word)));
        }
    }
}

/// What is left of a word when it is read out over a bad line: letters that
/// are mixed up easily are one, and a double letter is a single one.
fn as_heard(word: &str) -> String {
    let word = word.to_lowercase().replace("ph", "f").replace("ie", "i");
    let mut heard: Vec<char> = word
        .chars()
        .filter(|letter| *letter != 'h')
        .map(|letter| match letter {
            'p' => 'b',
            'd' => 't',
            'k' | 'q' | 'c' => 'g',
            'v' | 'w' => 'f',
            'n' => 'm',
            'z' => 's',
            'e' | 'y' => 'i',
            'u' => 'o',
            letter => letter,
        })
        .collect();
    heard.dedup();
    heard.into_iter().collect()
}

/// The lists are written by hand. A word that is there twice, or one that
/// begins like another, would make a password worth less than it says. Two
/// that sound alike would make it hard to read one out.
#[test]
fn the_word_lists_hold_what_the_bits_say() {
    for language in LANGUAGES {
        let words: Vec<&str> = language.list().lines().collect();
        assert_eq!(words.len(), WORDS, "{language:?}");
        for word in &words {
            assert!((3..=8).contains(&word.len()), "{word}");
            let mut letters = word.bytes();
            let first = letters.next().expect("not empty");
            match language {
                WordLanguage::English => assert!(first.is_ascii_lowercase(), "{word}"),
                WordLanguage::German => assert!(first.is_ascii_uppercase(), "{word}"),
            }
            assert!(letters.all(|c| c.is_ascii_lowercase()), "{word}");
        }
        let mut heard = BTreeMap::new();
        for word in &words {
            if let Some(other) = heard.insert(as_heard(word), word) {
                panic!("{word} and {other} sound alike");
            }
        }
        // In this order a word stands right before the words that begin
        // with it.
        let mut sorted: Vec<String> = words.iter().map(|word| word.to_lowercase()).collect();
        sorted.sort();
        for two in sorted.windows(2) {
            assert!(!two[1].starts_with(&two[0]), "{} and {}", two[0], two[1]);
        }
    }
}

/// Counts them one by one where there are few enough to do so.
#[test]
fn the_bits_are_the_number_of_passwords() {
    let cases: [(&[(usize, usize)], usize); 5] = [
        (&[(3, 3)], 4),
        (&[(2, 2), (3, 3)], 5),
        (&[(2, 2), (2, 2), (3, 1)], 5),
        (&[(1, 1), (2, 2), (1, 1), (2, 0)], 6),
        (&[(4, 4), (3, 3)], 2),
    ];
    for (classes, length) in cases {
        // Which class a character is of, and whether it may come first.
        let characters: Vec<(usize, bool)> = (0..classes.len())
            .flat_map(|class| (0..classes[class].0).map(move |n| (class, n < classes[class].1)))
            .collect();
        let mut count = 0_u32;
        for password in 0..characters.len().pow(length as u32) {
            let mut rest = password;
            let mut seen = BTreeSet::new();
            let mut allowed = true;
            for place in 0..length {
                let (class, first) = characters[rest % characters.len()];
                allowed &= place > 0 || first;
                seen.insert(class);
                rest /= characters.len();
            }
            count += u32::from(allowed && seen.len() == classes.len());
        }
        let sizes: Vec<ClassSize> = classes
            .iter()
            .map(|(all, first)| ClassSize {
                all: *all,
                first: *first,
            })
            .collect();
        let bits = bits_with_every_class(&sizes, length);
        assert!(
            (bits - f64::from(count).log2()).abs() < 1e-9,
            "{count} passwords, {bits} bits"
        );
    }
}

#[test]
fn the_word_strong_is_earned() {
    let strength = |kind, length| PasswordRule::new(kind).with_length(length).strength();
    assert_eq!(strength(RuleKind::Words, 3), Strength::Weak);
    assert_eq!(strength(RuleKind::Words, 5), Strength::Fair);
    assert_eq!(strength(RuleKind::Words, 6), Strength::Strong);
    assert_eq!(strength(RuleKind::Digits, 6), Strength::Weak);
    assert_eq!(strength(RuleKind::Digits, 18), Strength::Fair);
    assert_eq!(strength(RuleKind::Digits, 19), Strength::Strong);
    for kind in RuleKind::ALL {
        let expected = match kind {
            RuleKind::Digits => Strength::Weak,
            _ => Strength::Strong,
        };
        let rule = PasswordRule::new(kind);
        assert_eq!(rule.strength(), expected, "{kind:?} as it comes");
        assert!(kind.lengths().contains(&rule.length()));
        let mut rule = rule.with_length(0);
        while let Some(longer) = rule.longer() {
            assert!(longer.bits() > rule.bits(), "{kind:?} {}", rule.length());
            rule = longer;
        }
    }
}

#[test]
fn a_rule_stays_within_its_lengths() {
    for kind in RuleKind::ALL {
        let rule = PasswordRule::new(kind);
        let shortest = rule.with_length(0);
        assert_eq!(shortest.length(), *kind.lengths().start());
        assert_eq!(shortest.shorter(), None);
        let longest = rule.with_length(usize::MAX);
        assert_eq!(longest.length(), *kind.lengths().end());
        assert_eq!(longest.longer(), None);
        assert_eq!(
            longest.shorter().and_then(PasswordRule::longer),
            Some(longest)
        );
    }
}

#[test]
fn only_rules_with_symbols_can_go_without() {
    let without = |kind| PasswordRule::new(kind).with_symbols(false).symbols();
    let expected = BTreeMap::from([
        ("SapGui", Some(false)),
        ("Mixed", Some(false)),
        ("EasyToType", None),
        ("Words", None),
        ("Digits", None),
    ]);
    for kind in RuleKind::ALL {
        assert_eq!(without(kind), expected[format!("{kind:?}").as_str()]);
        assert_eq!(
            PasswordRule::new(kind).with_symbols(false) == PasswordRule::new(kind),
            !kind.has_symbols()
        );
    }
}

/// The settings file is there for anybody to edit.
#[test]
fn a_rule_from_a_file_is_one_that_works() {
    let read = |text: &str| serde_json::from_str::<PasswordRule>(text);
    let long = read(r#"{"kind":"mixed","length":100000}"#).expect("a rule");
    assert_eq!(long, PasswordRule::new(RuleKind::Mixed).with_length(64));
    let words = read(r#"{"kind":"words","length":0,"symbols":false}"#).expect("a rule");
    assert_eq!(words, PasswordRule::new(RuleKind::Words).with_length(3));
    assert!(read(r#"{"kind":"unknown","length":9}"#).is_err());
    for kind in RuleKind::ALL {
        let rule = PasswordRule::new(kind).with_symbols(false).with_length(11);
        let text = serde_json::to_string(&rule).expect("it is written");
        assert_eq!(read(&text).expect("it is read"), rule);
    }
}

#[test]
fn a_typed_password_can_only_be_called_weak() {
    assert!(typed_is_weak("sommer", &[]));
    assert!(typed_is_weak("Password2026", &[]));
    assert!(!typed_is_weak("vexqorlumi", &["nora"]));
    assert!(typed_is_weak("vexqorlumi", &["nora", "Vexqorlumi"]));
    assert!(!typed_is_weak("", &[]), "there is none");
    let rolled = PasswordRule::new(RuleKind::Mixed).roll(WordLanguage::English);
    assert!(!typed_is_weak(&rolled, &[]));
}
