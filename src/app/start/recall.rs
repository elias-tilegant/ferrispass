//! Typing the new master password once from memory: five fields for the
//! words, or one for an own password.
//!
//! - A space goes on to the next word, and after the fifth it checks. In a
//!   field that is still empty it does nothing.
//! - Backspace in an empty field goes back to the word before.
//! - The words are compared one by one, so that a wrong one can be named.
//!   The others keep their tick, and the button waits until something has
//!   changed.
//! - They have to be typed the way they unlock the vault, also in capitals
//!   and small letters. Anything else would only show at the next unlock.

use zeroize::Zeroizing;

use crate::keepass::master_password::WORDS;

/// No word of the lists is half as long. A field never grows beyond it, so
/// no copy of a part of a word stays behind in memory.
const LONGEST_WORD: usize = 64;

/// What is known about one of the five fields.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    None,
    Right,
    Wrong,
}

/// What a key has done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    Here,
    /// The space after the fifth word: the same as Return.
    Check,
}

pub struct Recall {
    words: [Zeroizing<String>; WORDS],
    marks: [Mark; WORDS],
    at: usize,
    own: Zeroizing<String>,
    own_was_wrong: bool,
    /// Something was wrong, and nothing has changed since.
    waits: bool,
}

impl Default for Recall {
    fn default() -> Self {
        Self {
            words: std::array::from_fn(|_| empty_word()),
            marks: [Mark::None; WORDS],
            at: 0,
            own: Zeroizing::default(),
            own_was_wrong: false,
            waits: false,
        }
    }
}

impl Recall {
    pub(super) fn is_empty(&self) -> bool {
        self.own.is_empty() && self.words.iter().all(|word| word.is_empty())
    }

    /// The field with the cursor, counted from 0.
    pub fn at(&self) -> usize {
        self.at
    }

    pub fn word(&self, n: usize) -> &str {
        &self.words[n]
    }

    pub fn mark(&self, n: usize) -> Mark {
        self.marks[n]
    }

    /// The fields with a wrong word, counted from 0.
    pub fn wrong(&self) -> Vec<usize> {
        (0..WORDS)
            .filter(|n| self.marks[*n] == Mark::Wrong)
            .collect()
    }

    pub fn own_was_wrong(&self) -> bool {
        self.own_was_wrong
    }

    /// Whether the button does anything: all is typed, and it was not just
    /// found to be wrong.
    pub fn is_complete(&self) -> bool {
        !self.waits && (!self.own.is_empty() || self.words.iter().all(|word| !word.is_empty()))
    }

    /// Puts the cursor into a field, after a click or Tab.
    pub fn go_to(&mut self, n: usize) {
        self.at = n.min(WORDS - 1);
    }

    /// What the keyboard typed. Not for what comes from the clipboard: this
    /// is about remembering.
    pub fn type_text(&mut self, text: &str) -> Typed {
        for character in text.chars() {
            if !character.is_whitespace() {
                let word = &mut self.words[self.at];
                if !character.is_control() && word.len() + character.len_utf8() <= LONGEST_WORD {
                    word.push(character);
                    self.changed();
                }
            } else if self.words[self.at].is_empty() {
                // Two spaces in a row are one.
            } else if self.at + 1 < WORDS {
                self.at += 1;
            } else {
                return Typed::Check;
            }
        }
        Typed::Here
    }

    pub fn backspace(&mut self) {
        if self.words[self.at].pop().is_some() {
            self.changed();
        } else {
            self.at = self.at.saturating_sub(1);
        }
    }

    /// Command and Backspace, or Option and Backspace.
    pub fn clear_word(&mut self) {
        if !self.words[self.at].is_empty() {
            self.words[self.at] = empty_word();
            self.changed();
        }
    }

    fn changed(&mut self) {
        self.marks[self.at] = Mark::None;
        self.waits = false;
    }

    /// The field for an own password holds this now.
    pub fn type_own(&mut self, password: &str) {
        self.own = Zeroizing::new(password.to_owned());
        if !password.is_empty() {
            self.own_was_wrong = false;
            self.waits = false;
        }
    }

    pub(super) fn check_words(&mut self, password: &str) -> bool {
        if !self.is_complete() {
            return false;
        }
        for (n, word) in password.split(' ').enumerate() {
            self.marks[n] = match *self.words[n] == word {
                true => Mark::Right,
                false => Mark::Wrong,
            };
        }
        let first_wrong = self.marks.iter().position(|mark| *mark == Mark::Wrong);
        if let Some(n) = first_wrong {
            self.at = n;
            self.waits = true;
        }
        first_wrong.is_none()
    }

    /// A wrong one is emptied, as on the lock screen.
    pub(super) fn check_own(&mut self, password: &str) -> bool {
        if !self.is_complete() {
            return false;
        }
        let right = *self.own == password;
        if !right {
            self.own = Zeroizing::default();
            self.own_was_wrong = true;
            self.waits = true;
        }
        right
    }
}

fn empty_word() -> Zeroizing<String> {
    Zeroizing::new(String::with_capacity(LONGEST_WORD))
}

impl std::fmt::Debug for Recall {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Recall(..)")
    }
}

#[cfg(test)]
mod tests;
