//! The rules for new passwords, by kind of entry, and what the line under the
//! password field says.

use std::collections::BTreeMap;

use gpui::SharedString;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use zeroize::Zeroizing;

use super::EditKind;
use crate::app::health::reads_like_a_code;
use crate::i18n::{Language, current_language};
use crate::keepass::password_rule::{PasswordRule, RuleKind, WordLanguage};
use crate::keepass::{EntryDraft, Guess, is_reference};
use crate::{tp, tr};

/// The rules an entry of this kind offers, in the order of the list. The first
/// one is what it starts with. The rule for SAP GUI is only there for an SAP
/// system: nobody else knows what it means.
pub fn rule_kinds(kind: EditKind) -> &'static [RuleKind] {
    match kind {
        EditKind::Sap => &RuleKind::ALL,
        // It gets read out to guests, and typed on a television. Six digits
        // are too short for a network.
        EditKind::Wifi => &[RuleKind::Words, RuleKind::EasyToType, RuleKind::Mixed],
        EditKind::Login | EditKind::Note | EditKind::Card | EditKind::Server | EditKind::Remote => {
            &RuleKind::ALL[1..]
        }
    }
}

/// A new password by `rule`.
pub fn roll(rule: PasswordRule) -> Zeroizing<String> {
    rule.roll(word_language())
}

/// The words of a new password are in the language the app is shown in.
fn word_language() -> WordLanguage {
    match current_language() {
        Language::German => WordLanguage::German,
        Language::English => WordLanguage::English,
    }
}

/// The rule somebody last used, for each kind of entry. Part of the settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PasswordRules(BTreeMap<EditKind, PasswordRule>);

impl PasswordRules {
    /// The rule for the next password of an entry of this kind.
    pub fn get(&self, kind: EditKind) -> PasswordRule {
        let kinds = rule_kinds(kind);
        let kept = self.0.get(&kind).copied();
        kept.filter(|rule| kinds.contains(&rule.kind()))
            .unwrap_or_else(|| PasswordRule::new(kinds[0]))
    }

    pub fn remember(&mut self, kind: EditKind, rule: PasswordRule) {
        self.0.insert(kind, rule);
    }
}

impl Serialize for PasswordRules {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(kind, rule)| (kind.key(), rule)))
    }
}

/// What cannot be read is left out. One field that does not parse would
/// otherwise set all of the user's settings back to the defaults, also in a
/// build that is older than a kind or a rule.
impl<'de> Deserialize<'de> for PasswordRules {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let serde_json::Value::Object(stored) = Deserialize::deserialize(deserializer)? else {
            return Ok(Self::default());
        };
        let rules = stored.into_iter().filter_map(|(kind, rule)| {
            let rule = serde_json::from_value(rule).ok()?;
            Some((EditKind::from_key(&kind)?, rule))
        });
        Ok(Self(rules.collect()))
    }
}

/// How hard a password is to guess, in the words that the form, the page of an
/// entry and "Security" share.
pub fn guess_words(guess: Guess) -> SharedString {
    match guess {
        Guess::Easy => tr!("security.reason.guessable.name"),
        Guess::CouldBeHarder => tr!("editor.password.could_be_harder"),
        Guess::Hard => tr!("editor.password.hard"),
    }
}

/// What stands under the field after `password` was rolled by `rule`.
pub fn rolled_text(rule: PasswordRule, password: &str) -> String {
    let guess = Guess::of(password);
    let strength = guess_words(guess);
    let length = rule.length();
    let text = match rule.kind() {
        RuleKind::Mixed => tp!("editor.password.mixed", length, strength = strength),
        RuleKind::EasyToType => tp!("editor.password.easy", length, strength = strength),
        RuleKind::SapGui => tp!("editor.password.characters", length, strength = strength),
        RuleKind::Words => tp!("editor.password.words", length, strength = strength),
        RuleKind::Digits => tp!("editor.password.digits", length, strength = strength),
    };
    if rule.kind() == RuleKind::Digits && guess == Guess::Easy {
        // The one that has its place: a PIN.
        return tr!("editor.password.few_tries", what = text).to_string();
    }
    text.to_string()
}

/// What stands under the field for a password that was typed or pasted: how
/// hard it is to guess and how long it is. The PIN of a card and the code of a
/// door are as long as they may be, so nobody hears that they are short.
/// `None` for an empty field, and for a reference to the password of another
/// entry: how hard that one is to guess stands there.
pub fn typed_text(kind: EditKind, fields: &EntryDraft) -> Option<String> {
    let password = fields.password.as_str();
    let length = password.chars().count();
    if length == 0 || is_reference(password) {
        return None;
    }
    let is_a_code = match kind {
        EditKind::Card => true,
        EditKind::Login | EditKind::Note => {
            reads_like_a_code(password, &fields.username, &fields.url)
        }
        EditKind::Wifi | EditKind::Sap | EditKind::Server | EditKind::Remote => false,
    };
    let text = if is_a_code {
        tp!("editor.password.length", length)
    } else {
        let strength = guess_words(Guess::of(password));
        tp!("editor.password.characters", length, strength = strength)
    };
    Some(text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::AppSettings;
    use crate::i18n::shown_in;

    fn german<R>(f: impl FnOnce() -> R) -> R {
        shown_in::with(Language::German, f)
    }

    #[test]
    fn only_an_sap_system_offers_the_rule_for_sap_gui() {
        for kind in EditKind::ALL {
            let kinds = rule_kinds(kind);
            let is_sap = kind == EditKind::Sap;
            assert_eq!(kinds.contains(&RuleKind::SapGui), is_sap, "{kind:?}");
            let first = match kind {
                EditKind::Sap => RuleKind::SapGui,
                EditKind::Wifi => RuleKind::Words,
                _ => RuleKind::Mixed,
            };
            assert_eq!(kinds[0], first);
            assert_eq!(
                PasswordRules::default().get(kind),
                PasswordRule::new(first),
                "{kind:?} starts with the first"
            );
        }
    }

    /// Whatever somebody chooses for a network, WPA takes it.
    #[test]
    fn a_password_for_a_network_is_one_it_takes() {
        let offered = rule_kinds(EditKind::Wifi);
        assert_eq!(offered.len(), 3);
        for kind in offered {
            for _ in 0..50 {
                let length = roll(PasswordRule::new(*kind)).chars().count();
                assert!((8..=63).contains(&length), "{kind:?}: {length}");
            }
        }
    }

    #[test]
    fn each_kind_of_entry_remembers_its_own_rule() {
        let mut rules = PasswordRules::default();
        let words = PasswordRule::new(RuleKind::Words).with_length(8);
        rules.remember(EditKind::Login, words);
        assert_eq!(rules.get(EditKind::Login), words);
        assert_eq!(
            rules.get(EditKind::Server),
            PasswordRule::new(RuleKind::Mixed)
        );
        // It can only have come from a file somebody edited.
        rules.remember(EditKind::Login, PasswordRule::new(RuleKind::SapGui));
        assert_eq!(
            rules.get(EditKind::Login),
            PasswordRule::new(RuleKind::Mixed)
        );
    }

    #[test]
    fn the_rules_come_back_from_the_settings_file() {
        let mut settings = AppSettings::default();
        let pin = PasswordRule::new(RuleKind::Digits).with_length(8);
        let sap = PasswordRule::new(RuleKind::SapGui)
            .with_symbols(false)
            .without_look_alikes(true);
        settings.password_rules.remember(EditKind::Note, pin);
        settings.password_rules.remember(EditKind::Sap, sap);
        let written = serde_json::to_string(&settings).expect("written");
        let read: AppSettings = serde_json::from_str(&written).expect("read");
        assert_eq!(read, settings);
        assert_eq!(read.password_rules.get(EditKind::Note), pin);
        assert_eq!(read.password_rules.get(EditKind::Sap), sap);
    }

    /// The settings of a newer build, or of somebody with a text editor. The
    /// rest of the file must not be lost over it.
    #[test]
    fn a_rule_that_cannot_be_read_costs_nothing_else() {
        let stored = |rules: serde_json::Value| {
            let mut file = serde_json::to_value(AppSettings {
                auto_lock_secs: Some(77),
                ..AppSettings::default()
            })
            .expect("written");
            file["password_rules"] = rules;
            serde_json::from_value::<AppSettings>(file).expect("the file is read")
        };
        let read = stored(serde_json::json!({
            "login": {"kind": "words", "length": 7},
            "server": {"kind": "from_a_newer_build", "length": 7},
            "remote": {"kind": "words", "length": -1},
            "from_a_newer_build": {"kind": "words", "length": 7},
        }));
        assert_eq!(read.auto_lock_secs, Some(77));
        let words = PasswordRule::new(RuleKind::Words).with_length(7);
        assert_eq!(read.password_rules.get(EditKind::Login), words);
        let mixed = PasswordRule::new(RuleKind::Mixed);
        assert_eq!(read.password_rules.get(EditKind::Server), mixed);
        assert_eq!(read.password_rules.get(EditKind::Remote), mixed);
        for odd in [serde_json::json!(null), serde_json::json!([1, "two"])] {
            let read = stored(odd);
            assert_eq!(read.auto_lock_secs, Some(77));
            assert_eq!(read.password_rules, PasswordRules::default());
        }
    }

    #[test]
    fn a_rolled_password_says_what_it_is() {
        let says = |kind, password: &str| {
            let rule = PasswordRule::new(kind).with_length(match kind {
                RuleKind::Words => password.split('-').count(),
                _ => password.len(),
            });
            let german = german(|| rolled_text(rule, password));
            (rolled_text(rule, password), german)
        };
        let both = |en: &str, de: &str| (en.to_string(), de.to_string());
        assert_eq!(
            says(RuleKind::Mixed, "vT4-hq9_Rw7mLc2+Zx8d"),
            both(
                "Hard to guess, 20 characters, mixed.",
                "Schwer zu erraten, 20 Zeichen, gemischt."
            )
        );
        assert_eq!(
            says(RuleKind::SapGui, "vT4-hq9_Rw7mLc2+"),
            both(
                "Hard to guess, 16 characters.",
                "Schwer zu erraten, 16 Zeichen."
            )
        );
        assert_eq!(
            says(RuleKind::EasyToType, "vt4hq9rw7mlc2zx8"),
            both(
                "Hard to guess, 16 characters, easy to type.",
                "Schwer zu erraten, 16 Zeichen, leicht zu tippen."
            )
        );
        assert_eq!(
            says(RuleKind::Words, "garden-lamp-copper-window-seven"),
            both("Hard to guess, 5 words.", "Schwer zu erraten, 5 Wörter.")
        );
        assert_eq!(
            says(RuleKind::Digits, "724916"),
            both(
                "Easy to guess, 6 digits. Enough only where a few wrong tries lock the account.",
                "Leicht zu erraten, 6 Ziffern. Das reicht nur, wo nach wenigen falschen Versuchen gesperrt wird."
            )
        );
        assert_eq!(
            says(RuleKind::Digits, "72491605831194730286"),
            both(
                "Hard to guess, 20 digits.",
                "Schwer zu erraten, 20 Ziffern."
            )
        );
    }

    /// Whoever typed it hears the same as from "Security", whatever else is in
    /// the entry.
    #[test]
    fn a_typed_password_is_judged_like_any_other() {
        let typed = |kind, password: &str, user: &str| {
            let fields = EntryDraft {
                username: user.into(),
                password: Zeroizing::new(password.into()),
                ..EntryDraft::default()
            };
            typed_text(kind, &fields)
        };
        let login = |password| typed(EditKind::Login, password, "nora");
        assert_eq!(login(""), None);
        let of_another = "{REF:P@I:46C9B1FFBD4ABC4BBB260C6190BAD20C}";
        assert_eq!(login(of_another), None, "no password of its own");
        assert_eq!(login("a").as_deref(), Some("Easy to guess, 1 character."));
        let easy = german(|| login("sommer2026"));
        assert_eq!(easy.as_deref(), Some("Leicht zu erraten, 10 Zeichen."));
        let long = "vT4-hq9_Rw7mLc2+Zx8d";
        assert_eq!(
            login(long).as_deref(),
            Some("Hard to guess, 20 characters.")
        );
        assert_eq!(
            login("7249").as_deref(),
            Some("Easy to guess, 4 characters.")
        );
    }

    #[test]
    fn a_pin_is_not_called_short() {
        for kind in EditKind::ALL {
            let fields = EntryDraft {
                password: Zeroizing::new("7249".into()),
                ..EntryDraft::default()
            };
            let says = typed_text(kind, &fields).expect("four digits");
            let is_a_code = matches!(kind, EditKind::Card | EditKind::Login | EditKind::Note);
            assert_eq!(says == "4 characters.", is_a_code, "{kind:?}");
        }
    }

    #[test]
    fn the_words_are_in_the_language_of_the_app() {
        assert_eq!(word_language(), WordLanguage::English);
        assert_eq!(german(word_language), WordLanguage::German);
        let words = PasswordRule::new(RuleKind::Words);
        assert!(roll(words).starts_with(|c: char| c.is_ascii_lowercase()));
        assert!(german(|| roll(words)).starts_with(|c: char| c.is_ascii_uppercase()));
    }
}
