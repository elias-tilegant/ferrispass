//! What holds for every page of the first start and of joining, whatever the
//! facts are. For the tests that go through all of them.

use std::collections::BTreeSet;

use crate::i18n::Language;
use crate::i18n::shown_in::with;

/// A name as nobody wants it: it reads like a sentence of FerrisPass, and it
/// turns the line around.
pub(crate) const STRANGE: &str = "Alles kaputt. Ruf an\u{202e}";

/// What is left of [`STRANGE`] on a page.
pub(crate) const STRANGE_SHOWN: &str = "Alles kaputt. Ruf an";

/// The texts of one page.
#[derive(Debug, Default)]
pub(crate) struct Texts {
    /// Sentences of FerrisPass, in which a name can stand.
    pub(crate) said: Vec<String>,
    /// A name, an address or a place alone in its line.
    pub(crate) alone: Vec<String>,
}

impl Texts {
    pub(crate) fn say(&mut self, texts: impl IntoIterator<Item = impl ToString>) -> &mut Self {
        self.said.extend(texts.into_iter().map(|it| it.to_string()));
        self
    }

    pub(crate) fn show(&mut self, texts: impl IntoIterator<Item = impl ToString>) -> &mut Self {
        self.alone
            .extend(texts.into_iter().map(|it| it.to_string()));
        self
    }

    pub(crate) fn has(&self, what: &str) -> bool {
        self.said.iter().any(|text| text.contains(what))
    }

    /// Nothing is empty or has a hole, nothing is said twice, and `names` from
    /// outside stand in quotation marks within a sentence.
    fn check(&self, names: &[&str]) {
        for text in self.said.iter().chain(&self.alone) {
            let odd =
                |c: char| c != '\n' && c.is_control() || ('\u{202a}'..='\u{202e}').contains(&c);
            let whole = !text.is_empty()
                && text.trim() == text
                && !text.contains(odd)
                && !["%{", "  ", "“”", "„“", ", ,"]
                    .iter()
                    .any(|hole| text.contains(hole));
            assert!(whole, "{text:?} in {self:#?}");
        }
        for (text, name) in
            (self.said.iter()).flat_map(|text| names.iter().map(move |it| (text, *it)))
        {
            for (at, _) in text.match_indices(name) {
                let before = text[..at].chars().next_back();
                let closes = |c: &char| matches!(c, '”' | '“' | '„');
                let after = text[at + name.len()..].chars().find(closes);
                let quoted = matches!(
                    (before, after),
                    (Some('“'), Some('”')) | (Some('„'), Some('“'))
                );
                assert!(quoted, "{name:?} without quotation marks: {text:?}");
            }
        }
        let mut before = BTreeSet::new();
        let lines = self.said.iter().flat_map(|text| text.lines());
        for sentence in lines.flat_map(|line| line.split(". ")) {
            let sentence = sentence.trim().trim_end_matches('.');
            let twice = !sentence.is_empty() && !before.insert(sentence);
            assert!(!twice, "{sentence:?} is said twice in {self:#?}");
        }
    }
}

/// Checks the page in both languages and returns the English one, for the
/// rules about what is true.
pub(crate) fn whole(names: &[&str], page: impl Fn() -> Texts) -> Texts {
    with(Language::German, || page().check(names));
    with(Language::English, || {
        let page = page();
        page.check(names);
        page
    })
}
