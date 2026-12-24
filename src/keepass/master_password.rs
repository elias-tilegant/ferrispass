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
use std::sync::LazyLock;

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
const ENOUGH: f64 = 1e11;

/// Says no to a master password that is easy to guess, and why. `about` is
/// what somebody who knows the person tries first: the name of the vault and
/// that of the person.
///
/// An estimate can only tell what is bad. Passing here is no promise that a
/// password is good.
pub fn judge_master_password(password: &str, about: &[&str]) -> Result<(), TooEasy> {
    let known = known_words(about);
    let easiest = easiest_way(password, &known);
    if easiest.tries >= ENOUGH {
        return Ok(());
    }
    // These two never grow, so no copy of a part of them stays behind.
    let mut looked_at = Zeroizing::new(String::with_capacity(LOOKED_AT * 4));
    looked_at.extend(password.chars().take(LOOKED_AT));
    let mut joined = Zeroizing::new(String::with_capacity(looked_at.len()));
    joined.extend(looked_at.chars().filter(|c| !stands_between(*c)));
    let estimate = [&looked_at, &joined]
        .map(|text| zxcvbn::zxcvbn(text, &known))
        .into_iter()
        .min_by_key(Entropy::guesses)
        .expect("there are two");
    Err(match reason(&looked_at, &estimate, &known) {
        TooEasy::Short if easiest.common > 1 => TooEasy::CommonWords,
        reason => reason,
    })
}

fn easiest_way(password: &str, known: &[&str]) -> Way {
    Typed::new(password).easiest_way(&Words::new(known))
}

/// Nobody types a longer one by hand each day, and the library stops here as
/// well.
const LOOKED_AT: usize = 100;

/// These are tried first between two words.
fn stands_between(character: char) -> bool {
    character.is_whitespace() || matches!(character, '-' | '_' | '.' | ',' | '+' | '/')
}

/// Words, each [by its letters](by_letters), and how many tries they take.
struct Words {
    /// Names, rows of the keyboard and what everybody takes, by their place.
    /// Also backwards, which takes twice as long, and with "ue" for "ü".
    common: HashMap<String, f64>,
    longest: usize,
}

/// The lists of FerrisPass. None of these words comes before another one.
static OUR_LISTS: LazyLock<HashSet<String>> = LazyLock::new(|| {
    let lists = [WordLanguage::German, WordLanguage::English].map(WordLanguage::list);
    let words = lists.into_iter().flat_map(str::lines);
    words.map(by_letters).collect()
});

/// What comes one after the other: days, months, numbers and the columns of
/// the keyboard. Each line forwards and backwards, each word [by its
/// letters](by_letters) in the ways it is written.
static ORDERS: LazyLock<Vec<Vec<[String; 2]>>> = LazyLock::new(|| {
    let written = |word| [by_letters(word), by_letters(&spelled_out(word))];
    let lines = include_str!("master_password/orders.txt").lines();
    let orders = lines.map(|line| line.split(' ').map(written).collect::<Vec<_>>());
    orders
        .flat_map(|order| [order.iter().rev().cloned().collect(), order])
        .collect()
});

impl Words {
    fn new(known: &[&str]) -> Self {
        let mut common = HashMap::new();
        let known = known.iter().take(LISTED as usize - 1).enumerate();
        for (n, word) in known.filter(|(_, word)| !word.is_empty()) {
            for word in [by_letters(word), by_letters(&spelled_out(word))] {
                let backwards = word.chars().rev().collect();
                for (word, tries) in [(word, n + 1), (backwards, 2 * (n + 1))] {
                    let least = common.entry(word).or_insert(f64::INFINITY);
                    *least = least.min(tries as f64);
                }
            }
        }
        let words = common.keys().chain(&*OUR_LISTS);
        let longest = words.map(|word| word.chars().count()).max();
        Self {
            common,
            longest: longest.unwrap_or(0),
        }
    }
}

/// A word with letters for the signs that stand for them. In `M1ch431` the `1`
/// is an `i` and then an `l`, so these two are the same here.
fn by_letters(word: &str) -> String {
    let letters = plain_letters(word).map(|(letter, _)| letter);
    letters
        .map(|letter| stands_for(letter, 'i'))
        .map(i_for_l)
        .collect()
}

/// "Mueller" for "Müller" and "Strauss" for "Strauß".
fn spelled_out(word: &str) -> String {
    let apart = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd();
    let mut word = apart.normalize(&word.to_lowercase()).into_owned();
    for (letter, letters) in [
        ("a\u{308}", "ae"),
        ("o\u{308}", "oe"),
        ("u\u{308}", "ue"),
        ("ß", "ss"),
    ] {
        word = word.replace(letter, letters);
    }
    word
}

/// A mark above or below a letter, as a character of its own.
fn is_mark(character: char) -> bool {
    ('\u{300}'..='\u{36F}').contains(&character)
}

fn i_for_l(letter: char) -> char {
    if letter == 'l' { 'i' } else { letter }
}

/// Small letters without the marks above and below them, and whether each was
/// a capital. The marks come with the letter or as a character of their own,
/// and "Muller" is the first thing to try for "Müller".
fn plain_letters(text: &str) -> impl Iterator<Item = (char, bool)> {
    icu_normalizer::DecomposingNormalizerBorrowed::new_nfkd()
        .normalize_iter(text.chars())
        .flat_map(|c| c.to_lowercase().map(move |small| (small, c.is_uppercase())))
        .filter(|(c, _)| !is_mark(*c))
}

/// Signs that people type for a letter. A `1` is an `i` or an `l`.
fn stands_for(sign: char, one: char) -> char {
    match sign {
        '4' | '@' => 'a',
        '8' => 'b',
        '(' | '<' => 'c',
        '3' | '€' => 'e',
        '6' | '9' => 'g',
        '1' | '!' | '|' => one,
        '0' => 'o',
        '5' | '$' => 's',
        '7' | '+' => 't',
        '2' => 'z',
        _ => sign,
    }
}

/// A text of which each character can be reached by its number.
struct Text {
    text: Zeroizing<String>,
    at: Vec<usize>,
}

impl Text {
    fn new(characters: impl Iterator<Item = char>) -> Self {
        // Never grows, so no copy of a part of it stays behind.
        let mut text = Zeroizing::new(String::with_capacity(LOOKED_AT * 4));
        text.extend(characters);
        let at = text.char_indices().map(|(at, _)| at).collect();
        Self { text, at }
    }

    fn slice(&self, part: Range<usize>) -> &str {
        let at = |n: usize| self.at.get(n).copied().unwrap_or(self.text.len());
        &self.text[at(part.start)..at(part.end)]
    }
}

/// A password as somebody sees it who wants to guess it.
struct Typed {
    signs: Zeroizing<Vec<char>>,
    capitals: Vec<bool>,
    by_letters: Text,
    /// For the library: as typed, and twice with letters for the signs that
    /// stand for them.
    texts: [Text; 3],
}

/// Marks do not count, but no text may have so many that it takes long to leave
/// them out.
fn beginning(password: &str) -> &str {
    let end = password.char_indices().nth(LOOKED_AT * 8);
    &password[..end.map_or(password.len(), |(at, _)| at)]
}

impl Typed {
    fn new(password: &str) -> Self {
        Self::from_letters(plain_letters(beginning(password)).take(LOOKED_AT))
    }

    fn from_letters(letters: impl Iterator<Item = (char, bool)>) -> Self {
        let mut signs = Zeroizing::new(Vec::with_capacity(LOOKED_AT));
        let mut capitals = Vec::with_capacity(LOOKED_AT);
        for (letter, is_capital) in letters {
            signs.push(letter);
            capitals.push(is_capital);
        }
        let by_letters = signs.iter().map(|sign| i_for_l(stands_for(*sign, 'i')));
        let by_letters = Text::new(by_letters);
        let texts = [
            Text::new(signs.iter().copied()),
            Text::new(signs.iter().map(|sign| stands_for(*sign, 'i'))),
            Text::new(signs.iter().map(|sign| stands_for(*sign, 'l'))),
        ];
        Self {
            signs,
            capitals,
            by_letters,
            texts,
        }
    }

    /// The least it takes, whichever habit somebody expects.
    fn easiest_way(&self, words: &Words) -> Way {
        let parts = self.parts(words);
        let mut easiest = self.way(&parts, None);
        // All of a word in capitals or only its first letter is a habit, and
        // not another one with each word.
        if self.capitals.contains(&true) {
            easiest.tries *= 2.0;
        }
        // The same sign after each word, or after every second or third
        // letter. It is one of about ten. In other places it is not free.
        let mut between = self.signs.clone();
        between.retain(|sign| !sign.is_alphanumeric());
        between.sort_unstable();
        for same in between.chunk_by(|a, b| a == b) {
            let times = same.len();
            if times == 1 {
                continue;
            }
            easiest = easiest.or(self.way(&parts, Some(same[0])), 10.0);
            let ways = if self.is_evenly_spaced(same[0]) {
                10.0
            } else {
                10.0 * choose(self.signs.len(), times)
            };
            // What is left takes at least one try.
            if ways >= easiest.tries {
                continue;
            }
            let letters = self.signs.iter().copied();
            let letters = letters.zip(self.capitals.iter().copied());
            let without = Self::from_letters(letters.filter(|(letter, _)| *letter != same[0]));
            easiest = easiest.or(without.way(&without.parts(words), None), ways);
        }
        easiest
    }

    /// Three times or more, always with the same number of signs in between.
    fn is_evenly_spaced(&self, sign: char) -> bool {
        let places = (0..self.signs.len()).filter(|n| self.signs[*n] == sign);
        let places: Vec<usize> = places.collect();
        let mut three = places.windows(3);
        places.len() > 2 && three.all(|it| it[1] - it[0] == it[2] - it[1])
    }

    /// Digits and other signs that would make a word if they stood for
    /// letters are none. Random ones do that all the time.
    fn has_a_letter(&self, at: Range<usize>) -> bool {
        self.signs[at].iter().any(|sign| sign.is_alphabetic())
    }

    /// Every word, row, year and repetition in it.
    fn parts(&self, words: &Words) -> Vec<Part> {
        let mut parts = Vec::new();
        let end = self.signs.len();
        for from in 0..end {
            self.what_follows(from, &mut parts);
            // What was there before, once more.
            for to in from + 3..=end.min(2 * from) {
                let before = self.by_letters.slice(0..from);
                if !before.contains(self.by_letters.slice(from..to)) {
                    break;
                }
                parts.push(Part::other(from..to, from as f64));
            }
            for to in from + 1..=end.min(from + words.longest) {
                if !self.has_a_letter(from..to) {
                    continue;
                }
                let word = self.by_letters.slice(from..to);
                if let Some(tries) = words.common.get(word) {
                    parts.push(self.word(from..to, *tries, false));
                }
                if OUR_LISTS.contains(word) {
                    parts.push(self.word(from..to, LISTED, true));
                }
            }
            let digits = |to: usize| (to <= end).then(|| self.texts[0].slice(from..to));
            if digits(from + 4).is_some_and(is_year) {
                parts.push(Part::other(from..from + 4, 100.0));
            }
            // The one number with three digits that everybody takes.
            if digits(from + 3) == Some("007") {
                parts.push(Part::other(from..from + 3, 10.0));
            }
            // The number of a mobile phone begins like that.
            if digits(from + 4).is_some_and(|it| is_digits(it) && is_mobile(it)) {
                parts.push(Part::other(from..from + 4, 30.0));
            }
        }
        for (n, text) in self.texts.iter().enumerate() {
            if self.texts[..n].iter().any(|other| other.text == text.text) {
                continue;
            }
            self.ask_library(0..end, text, &mut parts);
            // The library prefers a few long parts to many short ones, and
            // after a name it takes "king home" for nine signs nobody knows.
            let kind = |n: &usize| {
                let sign = text.slice(*n..*n + 1).chars().next();
                sign.map(|sign| (sign.is_alphabetic(), sign.is_ascii_digit()))
            };
            let numbers: Vec<usize> = (0..end).collect();
            let runs = numbers.chunk_by(|a, b| kind(a) == kind(b));
            for run in runs.filter(|run| run.len() < end) {
                self.ask_library(run[0]..run[0] + run.len(), text, &mut parts);
            }
        }
        parts
    }

    /// Days, months, numbers or columns of the keyboard in their order.
    fn what_follows(&self, from: usize, parts: &mut Vec<Part>) {
        let end = self.signs.len();
        for order in &*ORDERS {
            for first in 0..order.len() - 1 {
                let mut at = from;
                for (n, written) in order[first..].iter().enumerate() {
                    let begins = |at: usize| {
                        let rest = self.by_letters.slice(at..end);
                        let word = written.iter().find(|word| rest.starts_with(*word));
                        word.map(|word| at + word.chars().count())
                    };
                    let between = self.signs[at..].iter();
                    let between = between.take_while(|sign| n > 0 && stands_between(**sign));
                    let Some(to) = begins(at).or_else(|| begins(at + between.count())) else {
                        break;
                    };
                    at = to;
                    if n > 0 {
                        parts.push(Part::other(from..to, IN_ORDER));
                    }
                }
            }
        }
    }

    /// What the library knows in a stretch. It speaks English.
    fn ask_library(&self, stretch: Range<usize>, text: &Text, parts: &mut Vec<Part>) {
        let start = stretch.start;
        for part in zxcvbn::zxcvbn(text.slice(stretch), &[]).sequence() {
            let found = start + part.i..start + part.j + 1;
            // Two letters are in some list more often than not.
            if found.len() < 3 {
                continue;
            }
            // With letters for signs only words are of interest, and only where
            // there are letters already.
            let is_typed = std::ptr::eq(text, &self.texts[0]);
            match &part.pattern {
                MatchPattern::BruteForce => {}
                MatchPattern::Dictionary(entry)
                    if (entry.l33t || !is_typed) && !self.has_a_letter(found.clone()) => {}
                MatchPattern::Dictionary(entry) => {
                    let reversed = if entry.reversed { 2.0 } else { 1.0 };
                    let tries = entry.base_guesses as f64 * reversed;
                    parts.push(self.word(found, tries, false));
                }
                _ if !is_typed => {}
                _ => parts.push(Part::other(found, part.guesses.unwrap_or(1) as f64)),
            }
        }
    }

    /// A word takes more tries with capitals in odd places. Signs for letters
    /// are free: programs try them along with the word.
    fn word(&self, at: Range<usize>, tries: f64, is_listed: bool) -> Part {
        let letters = at.clone().filter(|n| self.signs[*n].is_alphabetic());
        let capitals = &self.capitals[at.clone()];
        let count = capitals.iter().filter(|capital| **capital).count();
        let small = letters.count().saturating_sub(count);
        let cases = match count {
            0 => 1.0,
            1 if capitals[0] => 1.0,
            _ if small == 0 => 1.0,
            // Which ones are capitals, or which ones are not.
            _ => (1..=count.min(small))
                .map(|n| choose(count + small, n))
                .sum(),
        };
        Part {
            at,
            tries: tries * cases,
            is_listed,
        }
    }

    /// The cheapest way to put it together from `parts` and single signs.
    /// What stands between is free behind a part, and so is `between`.
    fn way(&self, parts: &[Part], between: Option<char>) -> Way {
        /// More parts than this are never cheap.
        const PARTS: usize = 12;
        let end = self.signs.len();
        let after = |part: usize| {
            let signs = self.signs[part..].iter();
            let is_free = |sign: &&char| stands_between(**sign) || Some(**sign) == between;
            part + signs.take_while(is_free).count()
        };
        let mut different = self.signs.clone();
        different.sort_unstable();
        different.dedup();
        let sign = match different.len() {
            // Three signs in turn are quickly tried, however many there are.
            few @ ..6 => few as f64,
            _ => 10.0,
        };

        // The cheapest way to the first characters, by how many parts it has
        // and how many of them are common.
        let mut best = vec![[[None::<Tries>; PARTS + 1]; PARTS + 1]; end + 1];
        best[0][0][0] = Some(Tries::NONE);
        for from in 0..end {
            let here: Vec<&Part> = parts.iter().filter(|part| part.at.start == from).collect();
            for listed in 0..=PARTS {
                for common in 0..=PARTS - listed {
                    let Some(so_far) = best[from][listed][common] else {
                        continue;
                    };
                    let mut reach = |to: usize, tries: Tries| {
                        if tries.listed + tries.common > PARTS {
                            return;
                        }
                        let least = &mut best[to][tries.listed][tries.common];
                        if least.is_none_or(|least| tries.all() < least.all()) {
                            *least = Some(tries);
                        }
                    };
                    reach(from + 1, so_far.and_a_sign(sign));
                    for part in &here {
                        reach(after(part.at.end), so_far.and(part));
                    }
                }
            }
        }
        let ways = best[end].iter().flatten().flatten().map(|way| Way {
            tries: way.all(),
            common: way.common,
        });
        ways.min_by(|a, b| a.tries.total_cmp(&b.tries))
            .expect("signs alone are one way")
    }
}

/// Something in a password that is tried in one piece.
struct Part {
    at: Range<usize>,
    tries: f64,
    is_listed: bool,
}

impl Part {
    fn other(at: Range<usize>, tries: f64) -> Self {
        Self {
            at,
            tries,
            is_listed: false,
        }
    }
}

struct Way {
    tries: f64,
    /// How many parts are names, years and words that everybody takes.
    common: usize,
}

impl Way {
    /// The easier one of the two, if the other one comes after so many `tries`.
    fn or(self, mut other: Self, tries: f64) -> Self {
        other.tries *= tries;
        if other.tries < self.tries {
            other
        } else {
            self
        }
    }
}

/// The parts of a password and how many tries they take.
#[derive(Clone, Copy)]
struct Tries {
    product: f64,
    /// How often there are signs in a row that are no part.
    rows: usize,
    ends_with_a_sign: bool,
    listed: usize,
    common: usize,
}

impl Tries {
    const NONE: Self = Self {
        product: 1.0,
        rows: 0,
        ends_with_a_sign: false,
        listed: 0,
        common: 0,
    };

    fn and_a_sign(mut self, tries: f64) -> Self {
        self.product *= tries;
        self.rows += usize::from(!self.ends_with_a_sign);
        self.ends_with_a_sign = true;
        self
    }

    fn and(mut self, part: &Part) -> Self {
        self.product *= part.tries;
        self.ends_with_a_sign = false;
        if part.is_listed {
            self.listed += 1;
        } else {
            self.common += 1;
        }
        self
    }

    /// With the order, which nobody knows: that of the common parts, and
    /// where the others and the signs stand among them. Words from our lists
    /// have no order among themselves, because all of them are tried at each
    /// place anyway.
    fn all(&self) -> f64 {
        let orders: f64 = (1..=self.common).map(|n| n as f64).product();
        let words = self.common + self.listed;
        self.product * orders * choose(words, self.common) * choose(words + self.rows, words)
    }
}

/// How many ways there are to choose `some` of `all`.
fn choose(all: usize, some: usize) -> f64 {
    (1..=some)
        .map(|n| (all - some + n) as f64 / n as f64)
        .product()
}

/// A few lines with a dozen words, a first one and a last one.
const IN_ORDER: f64 = 1000.0;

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
        .flat_map(|name| name.split(|c: char| !c.is_alphanumeric() && !is_mark(c)))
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
        // No text of its own, which nobody would wipe.
        fn small(text: &str) -> impl Iterator<Item = char> {
            text.chars().flat_map(char::to_lowercase)
        }
        let mut rest = token;
        while let Some(first) = rest.chars().next() {
            let end = rest.find(|c| kind(c) != kind(first)).unwrap_or(rest.len());
            let (run, after) = rest.split_at(end);
            rest = after;
            if is_year(run) {
                self.years += 1;
            } else if is_row(run) {
                self.rows += 1;
            } else if run.chars().count() > 2 && known.iter().any(|word| small(word).eq(small(run)))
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

/// In German speaking countries, with the 0 in front.
fn is_mobile(digits: &str) -> bool {
    ["015", "016", "017"].contains(&&digits[..3])
}
