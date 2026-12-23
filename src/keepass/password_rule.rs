//! Rolling a new password by a rule.
//!
//! A rule says what a password is made of and how long it is. How strong the
//! result is comes from the rule alone: it is the number of passwords the
//! rule could have made, whatever this one happens to look like. That only
//! holds if every one of them is as likely as every other, so each choice
//! comes from the random source of the operating system, and a number that
//! would favor some choices is thrown away and drawn again.
//!
//! Nothing can be said that way about a password somebody typed or pasted.
//! [`typed_is_weak`] can call one weak, and nothing here calls one strong.

use std::ops::RangeInclusive;

use rand::TryRngCore as _;
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;
use zxcvbn::Score;

use super::password_gen::{DIGITS, LOWER, SYMBOLS, UPPER, strength_from_bits};
use crate::domain::Strength;

#[cfg(test)]
mod tests;

/// For SAP GUI: its launch file has no way to write `&` and `=`.
const SAP_SYMBOLS: &[u8] = b"!@#$%^*()-_+[]{}<>?";
/// What a password for SAP must not begin with.
const NOT_FIRST_IN_SAP: &[u8] = b"!?";

/// Easy to type means that nobody has to look twice: no two characters that
/// look alike (0 and o, 1 and l and i, 2 and z, 5 and s, 6 and b, 9 and q),
/// and none that needs another key. Without y and z it can also be typed where
/// the keyboard turns out to be set to another country.
const EASY_LETTERS: &[u8] = b"acdefghjkmnprtuvwx";
const EASY_DIGITS: &[u8] = b"23456789";

/// How many words a list has. A power of two, so a word is worth 11 bits.
const WORDS: usize = 2048;

/// What a password is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleKind {
    /// Characters SAP GUI takes from its launch file.
    SapGui,
    /// Letters, digits and symbols.
    Mixed,
    /// For typing by hand from one screen to another.
    EasyToType,
    Words,
    Digits,
}

impl RuleKind {
    pub const ALL: [RuleKind; 5] = [
        RuleKind::SapGui,
        RuleKind::Mixed,
        RuleKind::EasyToType,
        RuleKind::Words,
        RuleKind::Digits,
    ];

    /// The lengths the rule can have: words for [`RuleKind::Words`], and
    /// characters for the others. SAP takes 40 characters at most.
    pub fn lengths(self) -> RangeInclusive<usize> {
        match self {
            RuleKind::SapGui => 8..=40,
            RuleKind::Mixed => 8..=64,
            RuleKind::EasyToType => 8..=40,
            RuleKind::Words => 3..=12,
            RuleKind::Digits => 4..=40,
        }
    }

    /// Six words and not five: five are worth 55 bits, which is not strong.
    pub fn default_length(self) -> usize {
        match self {
            RuleKind::SapGui | RuleKind::EasyToType => 16,
            RuleKind::Mixed => 20,
            RuleKind::Words | RuleKind::Digits => 6,
        }
    }

    /// Whether symbols can be turned off.
    pub fn has_symbols(self) -> bool {
        matches!(self, RuleKind::SapGui | RuleKind::Mixed)
    }
}

/// Which list the words come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordLanguage {
    English,
    German,
}

impl WordLanguage {
    pub(super) fn list(self) -> &'static str {
        match self {
            WordLanguage::English => include_str!("password_rule/english.txt"),
            WordLanguage::German => include_str!("password_rule/german.txt"),
        }
    }
}

/// How a new password is made. It holds no password, so it can be kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StoredRule")]
pub struct PasswordRule {
    kind: RuleKind,
    length: usize,
    symbols: bool,
}

/// A rule as it stands in the settings file, where anybody can write any
/// length.
#[derive(Deserialize)]
struct StoredRule {
    kind: RuleKind,
    length: usize,
    #[serde(default = "yes")]
    symbols: bool,
}

fn yes() -> bool {
    true
}

impl From<StoredRule> for PasswordRule {
    fn from(stored: StoredRule) -> Self {
        PasswordRule::new(stored.kind)
            .with_length(stored.length)
            .with_symbols(stored.symbols)
    }
}

impl PasswordRule {
    pub fn new(kind: RuleKind) -> Self {
        Self {
            kind,
            length: kind.default_length(),
            symbols: true,
        }
    }

    /// The same rule with another length, or with the nearest one it can have.
    pub fn with_length(self, length: usize) -> Self {
        let lengths = self.kind.lengths();
        Self {
            length: length.clamp(*lengths.start(), *lengths.end()),
            ..self
        }
    }

    /// Turns the symbols on or off. A rule that has none stays as it is.
    pub fn with_symbols(self, symbols: bool) -> Self {
        Self {
            symbols: symbols || !self.kind.has_symbols(),
            ..self
        }
    }

    /// One step shorter, or `None` where it ends.
    pub fn shorter(self) -> Option<Self> {
        let shorter = self.with_length(self.length - 1);
        (shorter != self).then_some(shorter)
    }

    /// One step longer, or `None` where it ends.
    pub fn longer(self) -> Option<Self> {
        let longer = self.with_length(self.length + 1);
        (longer != self).then_some(longer)
    }

    pub fn kind(&self) -> RuleKind {
        self.kind
    }

    /// Words for [`RuleKind::Words`], characters for the others.
    pub fn length(&self) -> usize {
        self.length
    }

    /// Whether symbols are in it, or `None` where that is no choice.
    pub fn symbols(&self) -> Option<bool> {
        self.kind.has_symbols().then_some(self.symbols)
    }

    /// The groups the characters come from. A password has at least one
    /// character of each, because many websites ask for that.
    fn classes(&self) -> Vec<&'static [u8]> {
        let mut classes: Vec<&'static [u8]> = match self.kind {
            RuleKind::SapGui | RuleKind::Mixed => vec![UPPER, LOWER, DIGITS],
            RuleKind::EasyToType => vec![EASY_LETTERS, EASY_DIGITS],
            RuleKind::Digits => vec![DIGITS],
            RuleKind::Words => vec![],
        };
        match (self.kind, self.symbols) {
            (RuleKind::SapGui, true) => classes.push(SAP_SYMBOLS),
            (RuleKind::Mixed, true) => classes.push(SYMBOLS),
            _ => {}
        }
        classes
    }

    fn can_begin_with(&self, character: u8) -> bool {
        self.kind != RuleKind::SapGui || !NOT_FIRST_IN_SAP.contains(&character)
    }

    /// How many passwords the rule can make, as a power of two.
    pub fn bits(&self) -> f64 {
        if self.kind == RuleKind::Words {
            return (WORDS as f64).log2() * self.length as f64;
        }
        let sizes: Vec<ClassSize> = self
            .classes()
            .iter()
            .map(|class| ClassSize {
                all: class.len(),
                first: class.iter().filter(|c| self.can_begin_with(**c)).count(),
            })
            .collect();
        bits_with_every_class(&sizes, self.length)
    }

    pub fn strength(&self) -> Strength {
        // Rounded down: what falls short of strong is not strong.
        strength_from_bits(self.bits() as u32)
    }

    /// A new password. The words are those of `language`; the other rules
    /// have none.
    pub fn roll(&self, language: WordLanguage) -> Zeroizing<String> {
        self.roll_with(language, &mut Dice::new(from_the_system))
    }

    fn roll_with<F: FnMut(&mut [u8])>(
        &self,
        language: WordLanguage,
        dice: &mut Dice<F>,
    ) -> Zeroizing<String> {
        // Never grows, so no copy of a part of it stays behind.
        let mut password = Zeroizing::new(String::with_capacity(16 * self.length));
        if self.kind == RuleKind::Words {
            for n in 0..self.length {
                if n > 0 {
                    password.push('-');
                }
                let word = language.list().lines().nth(dice.below(WORDS));
                password.push_str(word.expect("a list has as many words as it says"));
            }
            return password;
        }
        let classes = self.classes();
        let size = classes.iter().map(|class| class.len()).sum();
        // All of it again and not just the character that is wrong, so that
        // every password the rule allows stays as likely as the others.
        loop {
            password.clear();
            for _ in 0..self.length {
                let n = dice.below(size);
                let character = classes.iter().copied().flatten().nth(n);
                password.push(char::from(*character.expect("one of them")));
            }
            let characters = password.as_bytes();
            let has = |class: &&[u8]| characters.iter().any(|c| class.contains(c));
            if self.can_begin_with(characters[0]) && classes.iter().all(has) {
                return password;
            }
        }
    }
}

/// The characters of a group, and those of them that may come first.
struct ClassSize {
    all: usize,
    first: usize,
}

/// The passwords of `length` characters that have at least one of every class,
/// as a power of two: all of them, less those that miss a class, plus those
/// that miss two and were taken off twice, and so on.
fn bits_with_every_class(classes: &[ClassSize], length: usize) -> f64 {
    let all: usize = classes.iter().map(|class| class.all).sum();
    let all = all as f64;
    let share: f64 = (0..1_u32 << classes.len())
        .map(|missing| {
            let left = || {
                let classes = classes.iter().enumerate();
                classes.filter(|(n, _)| missing & (1 << n) == 0)
            };
            let first: usize = left().map(|(_, class)| class.first).sum();
            let rest: usize = left().map(|(_, class)| class.all).sum();
            let share = first as f64 / all * (rest as f64 / all).powi(length as i32 - 1);
            if missing.count_ones() % 2 == 0 {
                share
            } else {
                -share
            }
        })
        .sum();
    all.log2() * length as f64 + share.log2()
}

/// Draws numbers from random bytes.
struct Dice<F> {
    fill: F,
    bytes: Zeroizing<[u8; 64]>,
    used: usize,
}

fn from_the_system(bytes: &mut [u8]) {
    // Without random bytes there is no password. Anything put in their place
    // could be guessed.
    OsRng
        .try_fill_bytes(bytes)
        .expect("the operating system hands out random bytes");
}

impl<F: FnMut(&mut [u8])> Dice<F> {
    fn new(fill: F) -> Self {
        let bytes = Zeroizing::new([0; 64]);
        let used = bytes.len();
        Self { fill, bytes, used }
    }

    /// A number below `sides`, each as likely as the others. The numbers at
    /// the top that do not fill another round of `sides` would favor the low
    /// ones, so they are drawn again.
    fn below(&mut self, sides: usize) -> usize {
        const ALL: usize = 1 << 16;
        debug_assert!((1..=ALL).contains(&sides));
        let fair = ALL - ALL % sides;
        loop {
            if self.used == self.bytes.len() {
                (self.fill)(self.bytes.as_mut_slice());
                self.used = 0;
            }
            let two = [self.bytes[self.used], self.bytes[self.used + 1]];
            self.used += two.len();
            let number = usize::from(u16::from_le_bytes(two));
            if number < fair {
                return number % sides;
            }
        }
    }
}

/// Whether a password somebody typed or pasted is certainly a weak one: it is
/// among the first hundred million that a program would try. `about` is what
/// else stands in the entry, such as its name and the user, since a password
/// made from those comes early.
///
/// `false` does not mean that it is a good one. An estimate cannot see that a
/// long password is the name of a street with a year.
pub fn typed_is_weak(password: &str, about: &[&str]) -> bool {
    !password.is_empty() && zxcvbn::zxcvbn(password, about).score() < Score::Three
}
