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

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use zeroize::Zeroizing;
use zxcvbn::Entropy;
use zxcvbn::feedback::Warning;
use zxcvbn::matching::Match;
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
    /// Five different ones. The same word twice is easier to guess and looks
    /// like a mistake.
    pub fn roll(language: WordLanguage) -> Self {
        let rule = PasswordRule::new(RuleKind::Words).with_length(WORDS);
        let rolled = loop {
            let rolled = rule.roll(language);
            if rolled.split('-').collect::<HashSet<_>>().len() == WORDS {
                break rolled;
            }
        };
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
    /// Several names or words that everybody takes.
    CommonWords,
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
/// which everybody can read. So "add two or three words" is the right advice.
/// Four fail once in a few hundred times, if most of them are words that
/// everybody takes. Five rolled ones had twenty times what they need in the
/// worst of 400,000 tries.
const ENOUGH: f64 = 1e11;

/// Says no to a master password that is easy to guess, and why. `about` is
/// what somebody who knows the person tries first: the name of the vault and
/// that of the person.
///
/// An estimate can only tell what is bad. Passing here is no promise that a
/// password is good.
pub fn judge_master_password(password: &str, about: &[&str]) -> Result<(), TooEasy> {
    let known = known_words(about);
    let as_typed = zxcvbn::zxcvbn(password, &known);
    // Three words seem to be worth much more with a space between them,
    // although a space is the first thing a program tries there.
    let mut joined = Zeroizing::new(String::with_capacity(password.len()));
    joined.extend(password.chars().filter(|c| !stands_between(*c)));
    let without = zxcvbn::zxcvbn(&joined, &known);
    let tries = guesses(&as_typed);
    let tries_without = guesses(&without) * guesses_between(password, &without);
    let in_words = word_by_word(password, &known);
    if tries.min(tries_without).min(in_words.guesses) >= ENOUGH {
        return Ok(());
    }
    let easiest = if tries_without < tries {
        without
    } else {
        as_typed
    };
    Err(match reason(password, &easiest, &known) {
        TooEasy::Short if in_words.guesses < ENOUGH && in_words.common > 1 => TooEasy::CommonWords,
        reason => reason,
    })
}

/// What the signs are worth that `joined` is an estimate without. Next to a
/// word they are nothing to guess. In the middle of `k9-m2_x7` they are
/// characters like the others.
fn guesses_between(password: &str, joined: &Entropy) -> f64 {
    let is_known = |at: usize| {
        let mut parts = joined.sequence().iter();
        // Beyond its first hundred characters there is no estimate.
        parts
            .find(|part| (part.i..=part.j).contains(&at))
            .is_none_or(is_word)
    };
    let length = password.chars().filter(|c| !stands_between(*c)).count();
    let mut before = 0;
    let mut guesses = 1.0;
    for character in password.chars() {
        if !stands_between(character) {
            before += 1;
        } else if !(before > 0 && is_known(before - 1) || before < length && is_known(before)) {
            guesses *= 10.0;
        }
    }
    guesses
}

/// Also a row or a date, but not two letters that happen to be in some list.
fn is_word(part: &Match) -> bool {
    !matches!(part.pattern, MatchPattern::BruteForce) && part.token.chars().count() > 2
}

fn stands_between(character: char) -> bool {
    character.is_whitespace() || matches!(character, '-' | '_' | '.' | ',' | '+' | '/')
}

/// What it takes somebody who puts passwords together from words.
struct WordByWord {
    guesses: f64,
    /// How many parts are names, years and words that everybody takes.
    common: usize,
}

/// Goes through all ways to take a password apart into words, years and single
/// signs. The library doesn't: it prefers a few long parts to many short ones,
/// and after a name it takes "king home" for nine signs nobody knows.
fn word_by_word(password: &str, known: &[&str]) -> WordByWord {
    /// More words than this are never cheap.
    const PARTS: usize = 12;
    /// As many characters as the library looks at.
    const LOOKED_AT: usize = 100;
    const YEARS: f64 = 100.0;

    let text = Zeroizing::new(password.to_lowercase());
    // Never grows, so no copy of a part of it stays behind.
    let mut characters = Zeroizing::new(Vec::with_capacity(LOOKED_AT));
    characters.extend(text.char_indices().take(LOOKED_AT));
    let end = characters.len();
    let slice = |from: usize, to: usize| {
        let at = |n: usize| characters.get(n).map(|(at, _)| *at);
        &text[at(from).unwrap_or(text.len())..at(to).unwrap_or(text.len())]
    };
    // What separates a word from the next one is nothing to guess.
    let after = |word: usize| {
        let signs = characters[word..].iter();
        word + signs.take_while(|(_, c)| stands_between(*c)).count()
    };

    let behind_our_lists = LISTED as usize - 1;
    let common: HashMap<String, usize> = (known.iter().take(behind_our_lists).enumerate())
        .map(|(n, word)| (word.to_lowercase(), n + 1))
        .collect();
    let lists = [WordLanguage::German, WordLanguage::English].map(WordLanguage::list);
    let listed: HashSet<String> = (lists.into_iter().flat_map(str::lines))
        .map(str::to_lowercase)
        .collect();
    let longest = (common.keys().chain(&listed)).map(String::len).max();
    let runs = common_runs(&characters, slice);

    // The cheapest way to the first characters, by how many parts it has and
    // how many of them are on our lists.
    let mut best = vec![[[None::<Tries>; PARTS + 1]; PARTS + 1]; end + 1];
    best[0][0][0] = Some(Tries::NONE);
    for from in 0..end {
        let mut words: Vec<(usize, f64, bool)> = Vec::new();
        for to in from + 1..=end.min(from + longest.unwrap_or(0)) {
            let word = slice(from, to);
            let rank = common.get(word).map(|rank| *rank as f64);
            words.extend(rank.map(|rank| (after(to), rank, false)));
            if listed.contains(word) {
                words.push((after(to), LISTED, true));
            }
            if to == from + 4 && is_year(word) {
                words.push((after(to), YEARS, false));
            }
        }
        let run = runs.iter().filter(|run| run.0.start == from);
        words.extend(run.map(|(run, rank)| (after(run.end), *rank, false)));
        for parts in 0..=PARTS {
            for on_lists in 0..=parts {
                let Some(so_far) = best[from][parts][on_lists] else {
                    continue;
                };
                let mut reach = |to: usize, tries: Tries| {
                    let least = &mut best[to][tries.parts()][tries.listed];
                    if least.is_none_or(|least| tries.product() < least.product()) {
                        *least = Some(tries);
                    }
                };
                reach(from + 1, so_far.and_a_sign());
                if parts == PARTS {
                    continue;
                }
                for &(to, tries, is_listed) in &words {
                    reach(to, so_far.and(tries, is_listed));
                }
            }
        }
    }
    let ways = best[end].iter().flatten().flatten().map(|way| WordByWord {
        guesses: way.in_any_order(),
        common: way.common,
    });
    ways.min_by(|a, b| a.guesses.total_cmp(&b.guesses))
        .expect("signs alone are one way")
}

/// The parts of a password and how many tries they take.
#[derive(Clone, Copy)]
struct Tries {
    /// The signs that are in no part, ten tries each.
    signs: f64,
    /// How many parts are words that are only on our lists. No such word comes
    /// before another one.
    listed: usize,
    /// How many others there are, and their tries multiplied.
    common: usize,
    places: f64,
}

impl Tries {
    const NONE: Self = Self {
        signs: 1.0,
        listed: 0,
        common: 0,
        places: 1.0,
    };

    fn and_a_sign(mut self) -> Self {
        self.signs *= 10.0;
        self
    }

    fn and(mut self, tries: f64, is_listed: bool) -> Self {
        if is_listed {
            self.listed += 1;
        } else {
            self.common += 1;
            self.places *= tries;
        }
        self
    }

    fn parts(&self) -> usize {
        self.listed + self.common
    }

    fn product(&self) -> f64 {
        self.signs * self.places * LISTED.powi(self.listed as i32)
    }

    /// What it takes somebody who tries the likely ones first and does not
    /// know the order.
    ///
    /// The place of a word is how many words are tried before it. Whoever
    /// puts `n` of them together goes by the product of the places, and about
    /// `x * ln(x)^(n-1) / (n-1)!` rows of them come up to a product of `x`.
    /// That counts each order. For small numbers it is too few, and then it
    /// is all orders of these words.
    fn in_any_order(&self) -> f64 {
        let (mut rows, mut orders) = (1.0, 1.0);
        for n in 1..self.common {
            rows *= self.places.ln() / n as f64;
            orders *= (n + 1) as f64;
        }
        // Where the words from our lists stand among them.
        for n in 1..=self.common {
            let between = (self.listed + n) as f64 / n as f64;
            (rows, orders) = (rows * between, orders * between);
        }
        self.product() * rows.max(orders)
    }
}

/// The letters between other signs that are one word for the library, such as
/// "dragon", and how many tries that word takes.
fn common_runs<'a>(
    characters: &[(usize, char)],
    slice: impl Fn(usize, usize) -> &'a str,
) -> Vec<(Range<usize>, f64)> {
    let mut runs = Vec::new();
    let mut from = 0;
    for run in characters.chunk_by(|a, b| a.1.is_alphabetic() == b.1.is_alphabetic()) {
        let to = from + run.len();
        if run[0].1.is_alphabetic() && run.len() > 1 {
            let estimate = zxcvbn::zxcvbn(slice(from, to), &[]);
            if let [word] = estimate.sequence()
                && let MatchPattern::Dictionary(found) = &word.pattern
            {
                runs.push((from..to, found.base_guesses as f64));
            }
        }
        from = to;
    }
    runs
}

/// What somebody would need who knows the parts but not their order.
///
/// The library's own number assumes ten thousand tries for every part but the
/// first, whatever it is, and four short parts would always be enough.
fn guesses(estimate: &Entropy) -> f64 {
    let mut all = Tries::NONE;
    for part in estimate.sequence() {
        let tries = match &part.pattern {
            MatchPattern::Dictionary(found) => {
                // Our lists are public, so a word that is on one takes 2048
                // tries at most. A name or a common word takes fewer.
                let rank = found.base_guesses as f64;
                let listed = [WordLanguage::German, WordLanguage::English]
                    .iter()
                    .any(|language| {
                        let mut words = language.list().lines();
                        words.any(|word| word.eq_ignore_ascii_case(&found.matched_word))
                    });
                let base = if listed { rank.min(LISTED) } else { rank };
                let variants = (found.uppercase_variations * found.l33t_variations) as f64;
                let reversed = if found.reversed { 2.0 } else { 1.0 };
                (base * variants * reversed).max(part.guesses.unwrap_or(1).min(50) as f64)
            }
            _ => part.guesses.unwrap_or(1) as f64,
        };
        all = all.and(tries, false);
    }
    all.in_any_order()
}

/// How many words there are in each of our lists.
const LISTED: f64 = 2048.0;

/// What the estimate doesn't know by itself: it speaks English only. The place
/// in here is how many tries a word takes. The library keeps the last place of
/// a word that is there twice, so each one is there once, at its first.
///
/// None of the words on our lists comes before the others. They all begin
/// behind the place that [`guesses`] gives them, so that a lower number, from
/// here or from the lists of the library, is always about something that is
/// tried earlier.
fn known_words<'a>(about: &[&'a str]) -> Vec<&'a str> {
    let names = about
        .iter()
        .flat_map(|name| name.split(|c: char| !c.is_alphanumeric()))
        .filter(|name| name.chars().count() > 1);
    let mut seen = HashSet::new();
    let mut is_new = |word: &&str| seen.insert(word.to_lowercase());
    let mut known: Vec<&str> = names
        .chain(ROWS.lines())
        .chain(COMMON_GERMAN.lines())
        .filter(&mut is_new)
        .collect();
    known.resize(known.len().max(LISTED as usize - 1), "");
    let listed = [WordLanguage::German, WordLanguage::English].map(WordLanguage::list);
    known.extend(listed.into_iter().flat_map(str::lines).filter(is_new));
    known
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
