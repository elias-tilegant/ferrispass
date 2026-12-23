//! A master password for a new vault: five rolled words, or one that somebody
//! made up and that is not easy to guess.
//!
//! Five words from a list of 2048 are one of 2^55 passwords. That is enough
//! here because every guess has to go through the key derivation of the vault
//! (see `create`). Each moves about 20 GB through memory, so a graphics card
//! that moves 1000 GB a second tries 50 passwords a second. Half of all five
//! words take one card eleven million years, and a thousand of them eleven
//! thousand. With four words it would be 5600 years for one card, which is a
//! matter of money. The password of a website is often kept in a form that is
//! tried a billion times faster. Five words are too few there, and the rules
//! for those start at six.

use zeroize::Zeroizing;
use zxcvbn::Entropy;
use zxcvbn::feedback::Warning;
use zxcvbn::matching::patterns::MatchPattern;

use super::password_rule::{PasswordRule, RuleKind, WordLanguage};

#[cfg(test)]
mod tests;

/// How many words make a master password.
pub const WORDS: usize = 5;

/// Five rolled words, all lowercase, with one space between them. Capitals
/// and other signs are the first thing to go wrong on another keyboard.
#[derive(Clone, PartialEq, Eq)]
pub struct RolledWords(Zeroizing<String>);

impl RolledWords {
    pub fn roll(language: WordLanguage) -> Self {
        let rolled = PasswordRule::new(RuleKind::Words)
            .with_length(WORDS)
            .roll(language);
        // Never grows, so no copy of a part of it stays behind.
        let mut words = Zeroizing::new(String::with_capacity(rolled.len()));
        words.extend(rolled.chars().map(|character| match character {
            '-' => ' ',
            letter => letter.to_ascii_lowercase(),
        }));
        Self(words)
    }

    /// As it is typed to unlock the vault.
    pub fn password(&self) -> &str {
        &self.0
    }

    pub fn words(&self) -> impl Iterator<Item = &str> {
        self.0.split(' ')
    }
}

impl std::fmt::Debug for RolledWords {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("RolledWords(..)")
    }
}

/// Why a master password is easy to guess.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TooEasy {
    /// One word or name, perhaps with a sign or a digit.
    OneWord,
    /// A word or a name with a year.
    WordWithYear,
    /// Among the passwords most people use.
    OnLists,
    Date,
    /// Rows such as 1234 or qwertz, and the same again and again.
    Rows,
    Short,
}

/// Where easy to guess ends. With the settings of a new vault, trying this
/// many takes a graphics card sixty years.
///
/// It also lies between three and four words from the lists of FerrisPass,
/// which everybody can read. So "add two or three words" is always enough.
const ENOUGH: f64 = 1e11;

/// Says no to a master password that is easy to guess, and why. `about` is
/// what somebody who knows the person tries first: the name of the vault and
/// that of the person.
///
/// An estimate can only tell what is bad. Passing here is no promise that a
/// password is good.
pub fn judge_master_password(password: &str, about: &[&str]) -> Result<(), TooEasy> {
    let known = known_words(about);
    // Three words seem to be worth much more with a space between them,
    // although a space is the first thing a program tries there.
    let mut joined = Zeroizing::new(String::with_capacity(password.len()));
    joined.extend(password.chars().filter(|c| !stands_between(*c)));
    let easiest = [password, &joined]
        .map(|password| zxcvbn::zxcvbn(password, &known))
        .into_iter()
        .min_by(|a, b| guesses(a).total_cmp(&guesses(b)))
        .expect("there are two");
    let from_our_lists = guesses_with_our_lists(&joined).unwrap_or(f64::MAX);
    match guesses(&easiest).min(from_our_lists) {
        enough if enough >= ENOUGH => Ok(()),
        _ => Err(reason(password, &easiest, &known)),
    }
}

fn stands_between(character: char) -> bool {
    character.is_whitespace() || matches!(character, '-' | '_' | '.' | ',' | '+' | '/')
}

/// If all letters are words of one of our lists: what somebody needs who has
/// that list. `joined` has nothing between the words. No word of a list is the
/// beginning of another, so there is one way at most to take them apart.
fn guesses_with_our_lists(joined: &str) -> Option<f64> {
    let mut letters = Zeroizing::new(String::with_capacity(joined.len() * 3));
    letters.extend(
        joined
            .chars()
            .filter(|c| c.is_alphabetic())
            .flat_map(char::to_lowercase),
    );
    let signs = joined.chars().filter(|c| !c.is_alphabetic()).count();
    [WordLanguage::German, WordLanguage::English]
        .iter()
        .filter_map(|language| {
            let mut rest: &str = &letters;
            let mut guesses = 10_f64.powi(signs as i32);
            while !rest.is_empty() {
                let word = language.list().lines().find(|word| {
                    let start = rest.get(..word.len());
                    start.is_some_and(|start| start.eq_ignore_ascii_case(word))
                })?;
                rest = &rest[word.len()..];
                guesses *= 2048.0;
            }
            Some(guesses)
        })
        .reduce(f64::min)
}

/// What somebody would need who knows the parts but not their order.
///
/// The library's own number assumes ten thousand tries for every part but the
/// first, whatever it is, and four short parts would always be enough.
fn guesses(estimate: &Entropy) -> f64 {
    let mut guesses = 1.0;
    for (n, part) in estimate.sequence().iter().enumerate() {
        let tries = match &part.pattern {
            MatchPattern::Dictionary(found) => {
                // Our lists are public, and none of their words comes before
                // the others.
                let rank = found.base_guesses as f64;
                let listed = [WordLanguage::German, WordLanguage::English]
                    .iter()
                    .any(|language| {
                        let mut words = language.list().lines();
                        words.any(|word| word.eq_ignore_ascii_case(&found.matched_word))
                    });
                let common = COMMON_GERMAN.lines().any(|word| word == found.matched_word);
                let base = if listed && !common { 2048.0 } else { rank };
                let variants = (found.uppercase_variations * found.l33t_variations) as f64;
                let reversed = if found.reversed { 2.0 } else { 1.0 };
                (base * variants * reversed).max(part.guesses.unwrap_or(1).min(50) as f64)
            }
            _ => part.guesses.unwrap_or(1) as f64,
        };
        guesses *= tries * (n + 1) as f64;
    }
    guesses
}

/// What the estimate doesn't know by itself: it speaks English only. What
/// comes first is tried first.
fn known_words<'a>(about: &[&'a str]) -> Vec<&'a str> {
    let names = about
        .iter()
        .flat_map(|name| name.split(|c: char| !c.is_alphanumeric()))
        .filter(|name| name.chars().count() > 1);
    let lists = [
        ROWS,
        COMMON_GERMAN,
        WordLanguage::German.list(),
        WordLanguage::English.list(),
    ];
    names
        .chain(lists.into_iter().flat_map(str::lines))
        .collect()
}

/// Rows of the German and the English keyboard.
const ROWS: &str = include_str!("master_password/rows.txt");
/// What people in German speaking countries take first: names, months,
/// places, and the words for a password.
const COMMON_GERMAN: &str = include_str!("master_password/german.txt");

fn reason(password: &str, estimate: &Entropy, known: &[&str]) -> TooEasy {
    let warning = estimate.feedback().and_then(|it| it.warning());
    if estimate.sequence().len() == 1
        && !is_digits(password)
        && !is_row(password)
        && matches!(
            warning,
            Some(
                Warning::ThisIsATop10Password
                    | Warning::ThisIsATop100Password
                    | Warning::ThisIsACommonPassword
            )
        )
    {
        return TooEasy::OnLists;
    }
    // Trying all letters is as quick for a short word, so the estimate does
    // not always say that it is one.
    let mut at_first_sight = Found::default();
    at_first_sight.look_into(password, known);
    if let Some(reason) = at_first_sight.word() {
        return reason;
    }
    let mut found = Found::default();
    for part in estimate.sequence() {
        match &part.pattern {
            MatchPattern::Dictionary(entry) if is_row(&entry.matched_word) => found.rows += 1,
            MatchPattern::Dictionary(entry) if !is_digits(&entry.matched_word) => found.words += 1,
            MatchPattern::Spatial(_) | MatchPattern::Repeat(_) | MatchPattern::Sequence(_) => {
                found.rows += 1;
            }
            MatchPattern::Date(_) => found.dates += 1,
            _ if is_year(&part.token) => found.years += 1,
            MatchPattern::Dictionary(_) => found.rows += 1,
            _ => found.look_into(&part.token, known),
        }
    }
    if let Some(reason) = found.word() {
        return reason;
    }
    match (found.words, found.years + found.dates, found.rows) {
        (0, 1, 0) if found.others == 0 => TooEasy::Date,
        (0, 0, 1..) if found.others <= 2 => TooEasy::Rows,
        _ => TooEasy::Short,
    }
}

/// How often there is something of each kind. `others` are single characters.
#[derive(Default)]
struct Found {
    words: usize,
    years: usize,
    dates: usize,
    rows: usize,
    others: usize,
}

impl Found {
    /// One word, a year at most, and hardly anything else.
    fn word(&self) -> Option<TooEasy> {
        match (self.words, self.years + self.dates) {
            _ if self.others > 2 => None,
            (1, 0) => Some(TooEasy::OneWord),
            (1, 1) if self.rows == 0 => Some(TooEasy::WordWithYear),
            _ => None,
        }
    }

    /// Takes a token apart into letters, digits and the rest.
    fn look_into(&mut self, token: &str, known: &[&str]) {
        let kind = |c: char| (c.is_alphabetic(), c.is_ascii_digit());
        let mut rest = token;
        while let Some(first) = rest.chars().next() {
            let end = rest.find(|c| kind(c) != kind(first)).unwrap_or(rest.len());
            let (run, after) = rest.split_at(end);
            rest = after;
            if is_year(run) {
                self.years += 1;
            } else if is_row(run) {
                self.rows += 1;
            } else if run.chars().count() > 2
                && known
                    .iter()
                    .any(|word| word.to_lowercase() == run.to_lowercase())
            {
                self.words += 1;
            } else {
                self.others += run.chars().count();
            }
        }
    }
}

fn is_row(text: &str) -> bool {
    ROWS.lines().any(|row| row.eq_ignore_ascii_case(text))
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// 1998 or 98.
fn is_year(text: &str) -> bool {
    is_digits(text) && (text.len() == 2 || text.len() == 4 && ["19", "20"].contains(&&text[..2]))
}
