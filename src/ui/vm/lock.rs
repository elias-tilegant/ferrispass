//! What the lock screen of the main window shows for the vault it guards.
//!
//! The screen has one sentence, one button and a quiet second way, and this
//! module decides which. [`Facts`] is what the app and the screen know,
//! [`Facts::stage`] what follows from it. Nothing here draws or starts
//! anything, so the rules can be read in the tests:
//!
//! - The one copper button is the way that works right now: Touch ID, the
//!   Mac password when Touch ID cannot be reached and the setting allows it,
//!   and otherwise the master password. Its label says which, and never
//!   "Touch ID" when macOS will ask for a password.
//! - Without either of the first two, the password field is there at once.
//!   With one of them it waits behind the second way, until it is asked for,
//!   holds focus or text, or something typed into it went wrong.
//! - Below the field stands one quiet button: the other way in, or, on a
//!   vault without one, the way with a key file.
//! - When no password and no finger can open the vault, because its file is
//!   gone or FerrisPass does not read it, there is neither a field nor a way
//!   in, only the button that chooses another vault.
//! - A vault that takes long to unlock is asked about first. Every button
//!   that unlocks it then says that it allows it as well.
//! - What went wrong is one sentence of the catalogue, chosen here from the
//!   typed failure. No text of macOS or of a library reaches the screen.

use gpui::SharedString;

use crate::app::unlock::failure::UnlockFailure;
use crate::biometric::BiometricError;
use crate::i18n::{self, fmt};
use crate::keepass::limits::{Argon2Variant, KdfCost, LimitExceeded};
use crate::{tp, tr};

/// From this wrong password on, the screen says that nobody can look the
/// master password up.
pub const WRONG_PASSWORDS_BEFORE_HINT: u32 = 3;

/// A way to unlock the vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    TouchId,
    /// The password of the macOS account, in the dialog macOS shows when
    /// Touch ID cannot be reached.
    MacPassword,
    MasterPassword,
}

/// Touch ID on this Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sensor {
    Ready,
    /// The Mac has it, and it cannot be reached: the lid is closed.
    OutOfReach,
    Missing,
}

/// What is under way on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Nothing: the screen waits for the person.
    Idle,
    /// macOS shows its dialog.
    Confirm,
    /// The vault's file is being decrypted.
    Opening,
}

/// Everything the screen depends on.
#[derive(Clone, Debug)]
pub struct Facts {
    pub progress: Progress,
    /// The vault's file is not where it was.
    pub file_missing: bool,
    /// Whether the vault's master password is stored for Touch ID.
    pub enrolled: bool,
    pub sensor: Sensor,
    /// Whether the settings let macOS ask for the Mac password instead.
    pub mac_password_allowed: bool,
    pub cost: Option<KdfCost>,
    pub failure: Option<UnlockFailure>,
    pub touch_id_failure: Option<BiometricError>,
    /// "Forget Touch ID" was pressed, and the keychain still has the
    /// password.
    pub touch_id_kept: bool,
    /// Touch ID gave a password that no longer fits since the screen came
    /// up. Asking for it again gives the same one.
    pub saved_password_outdated: bool,
    /// The name of the vault, as the screen shows it.
    pub vault: SharedString,
    /// How many wrong passwords were typed since the screen came up.
    pub wrong_passwords: u32,
    /// The password field was asked for, has focus or holds text.
    pub password_wanted: bool,
    /// The same for the key file.
    pub key_file_wanted: bool,
    /// A key file lies next to the vault, one is set, or Touch ID uses one.
    pub key_file_known: bool,
    pub password_focused: bool,
    pub caps_lock: bool,
}

/// What the screen shows below the vault's name.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// macOS asks for this, and the screen offers nothing.
    Confirm(Way),
    Opening,
    /// Nothing the person types or touches opens this vault. All there is to
    /// do is choose another.
    Unusable {
        why: SharedString,
        /// What went wrong with something else on the screen.
        error: Option<SharedString>,
    },
    Ask(Ask),
}

/// The screen while it waits.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    /// The way of the one copper button.
    pub way: Way,
    /// The other way, as a quiet button.
    pub second: Option<Way>,
    /// Shown next to the password field only.
    pub password: Option<PasswordField>,
    pub cost: Option<CostQuestion>,
    /// Why the button offers the Mac password or the master password on a
    /// Mac that has Touch ID and a vault that uses it. It explains and asks
    /// for nothing, so it gives way to an error and to a cost question.
    pub sensor_out_of_reach: bool,
    /// What went wrong, next to the button or the field.
    pub error: Option<SharedString>,
}

/// The password field and what stands below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PasswordField {
    /// The error is about what was typed: the field's edge shows it too.
    pub wrong: bool,
    pub caps_lock: bool,
    /// Several wrong passwords in a row.
    pub written_down: bool,
    pub key_file: KeyFile,
    /// The switch that stores the password for Touch ID.
    pub offers_touch_id: bool,
}

/// How the key file shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyFile {
    /// Not at all: the one quiet button is another way in. A vault that
    /// opened with Touch ID and no key file needs none, and once it does,
    /// Touch ID is no way in any more.
    Hidden,
    /// As a quiet button that brings up the field.
    Offered,
    Field,
}

/// A vault that takes longer to unlock than FerrisPass accepts on its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CostQuestion {
    pub sentence: SharedString,
    /// What exactly is allowed, and that a change asks again.
    pub exact: SharedString,
    /// The four values that are remembered.
    pub settings: SharedString,
}

impl Facts {
    /// The way that works right now without typing the master password, or
    /// the master password.
    fn way(&self) -> Way {
        match (self.enrolled && !self.saved_password_outdated, self.sensor) {
            (true, Sensor::Ready) => Way::TouchId,
            (true, _) if self.mac_password_allowed => Way::MacPassword,
            _ => Way::MasterPassword,
        }
    }

    pub fn stage(&self) -> Stage {
        let way = self.way();
        match self.progress {
            Progress::Confirm => {
                return Stage::Confirm(match way {
                    // The settings changed under the dialog; it is still
                    // one of macOS.
                    Way::MasterPassword => Way::MacPassword,
                    way => way,
                });
            }
            Progress::Opening => return Stage::Opening,
            Progress::Idle => {}
        }
        let kept = self.touch_id_kept.then(|| tr!("lock.error.touch_id_kept"));
        if let Some(why) = self.unusable() {
            return Stage::Unusable { why, error: kept };
        }

        let about_typing = self.failure.is_some_and(is_about_what_was_typed);
        // A key file that is only known to lie next to the vault does not
        // bring up the fields: Touch ID uses it without them.
        let password = way == Way::MasterPassword
            || self.password_wanted
            || self.key_file_wanted
            || about_typing;
        // The last thing that was pressed comes first.
        let error = kept.or_else(|| match (&self.failure, &self.touch_id_failure) {
            (Some(failure), _) => failure_sentence(*failure),
            (None, Some(failure)) => touch_id_sentence(failure),
            (None, None) => None,
        });
        let second = match (password, way) {
            (true, Way::MasterPassword) => None,
            (true, way) => Some(way),
            (false, _) => Some(Way::MasterPassword),
        };
        Stage::Ask(Ask {
            way: if password { Way::MasterPassword } else { way },
            second,
            password: password.then(|| PasswordField {
                wrong: about_typing && !self.touch_id_kept,
                caps_lock: self.caps_lock && self.password_focused,
                written_down: self.wrong_passwords >= WRONG_PASSWORDS_BEFORE_HINT
                    && self.failure.is_some_and(UnlockFailure::is_wrong_password),
                key_file: if self.key_file_known
                    || self.key_file_wanted
                    || self.failure == Some(UnlockFailure::KeyFile)
                {
                    KeyFile::Field
                } else if second.is_some() {
                    KeyFile::Hidden
                } else {
                    KeyFile::Offered
                },
                offers_touch_id: !self.enrolled && self.sensor != Sensor::Missing,
            }),
            sensor_out_of_reach: self.enrolled
                && self.sensor == Sensor::OutOfReach
                && error.is_none()
                && self.cost.is_none(),
            cost: self.cost.as_ref().map(cost_question),
            error,
        })
    }

    /// Why this vault cannot be opened, whatever is typed or touched.
    fn unusable(&self) -> Option<SharedString> {
        if let Some(failure) = self.failure.filter(|failure| failure.is_about_the_vault()) {
            return failure_sentence(failure);
        }
        // Never a field away from under someone who types into it: sending it
        // finds out about the file as well.
        (self.file_missing && !self.password_wanted && !self.key_file_wanted)
            .then(|| tr!("quick.locked.file_missing", vault = &self.vault))
    }
}

/// Whether `failure` is about the password or the key file, rather than
/// about the vault's file.
fn is_about_what_was_typed(failure: UnlockFailure) -> bool {
    matches!(
        failure,
        UnlockFailure::NothingEntered
            | UnlockFailure::WrongPassword { .. }
            | UnlockFailure::SavedPassword
            | UnlockFailure::KeyFile
    )
}

/// What went wrong, or `None` when the screen already asks about it.
fn failure_sentence(failure: UnlockFailure) -> Option<SharedString> {
    Some(match failure {
        UnlockFailure::NothingEntered => tr!("lock.error.nothing_entered"),
        UnlockFailure::WrongPassword { key_file: false } => tr!("msg.wrong_master_password"),
        UnlockFailure::WrongPassword { key_file: true } => tr!("lock.error.with_key_file"),
        UnlockFailure::SavedPassword => tr!("lock.error.saved_password"),
        UnlockFailure::KeyFile => tr!("lock.error.key_file"),
        UnlockFailure::NotAllowed => tr!("lock.error.not_allowed"),
        UnlockFailure::Incomplete => tr!("msg.file_incomplete"),
        UnlockFailure::Format => tr!("lock.error.format"),
        UnlockFailure::NotAVault => tr!("lock.error.not_a_vault"),
        UnlockFailure::Unreadable => tr!("lock.error.unreadable"),
        UnlockFailure::Limit(limit) => match limit {
            LimitExceeded::Memory => tr!("lock.error.memory", limit = "1 GB"),
            LimitExceeded::FileSize => tr!("lock.error.too_large", limit = "250 MB"),
            LimitExceeded::Work
            | LimitExceeded::Iterations
            | LimitExceeded::Lanes
            | LimitExceeded::AesRounds => tr!("lock.error.too_long"),
        },
        // The question is on the screen. A file that was missing is back, or
        // the screen would say so instead of this.
        UnlockFailure::CostQuestion | UnlockFailure::FileMissing => return None,
    })
}

/// Cancelling is an answer and an interruption none; neither is an error.
fn touch_id_sentence(failure: &BiometricError) -> Option<SharedString> {
    Some(match failure {
        BiometricError::UserCancelled | BiometricError::Interrupted => return None,
        BiometricError::AuthFailed => tr!("lock.error.not_recognized"),
        BiometricError::Invalidated | BiometricError::NotFound => {
            tr!("lock.error.touch_id_gone")
        }
        // The text of the error is for the log.
        BiometricError::Unsupported | BiometricError::Backend(_) => {
            tr!("lock.error.touch_id_failed")
        }
    })
}

fn cost_question(cost: &KdfCost) -> CostQuestion {
    let language = i18n::current_language();
    let variant = match cost.variant {
        Argon2Variant::Argon2d => "Argon2d",
        Argon2Variant::Argon2id => "Argon2id",
    };
    CostQuestion {
        // Past a minute the exact figure is noise.
        sentence: match cost.estimated_seconds() {
            seconds @ ..60 => tp!("lock.cost.seconds", seconds as usize),
            _ => tr!("lock.cost.long"),
        },
        exact: tr!("lock.cost.exact"),
        settings: tr!(
            "lock.tech.settings",
            variant = variant,
            memory = memory(cost.memory, language),
            iterations = fmt::integer(cost.iterations, language),
            threads = tp!("lock.tech.threads", cost.parallelism as usize),
        ),
    }
}

/// Exact, because exactly this is allowed: whole MiB when it is one, as
/// every setting KeePassXC offers is, else KiB or bytes.
fn memory(bytes: u64, language: i18n::Language) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    let (count, unit) = if bytes.is_multiple_of(MIB) {
        (bytes / MIB, "MiB")
    } else if bytes.is_multiple_of(KIB) {
        (bytes / KIB, "KiB")
    } else {
        (bytes, "B")
    };
    format!("{} {unit}", fmt::integer(count, language))
}

impl Way {
    /// The label of the button for this way. With a cost question on the
    /// screen the button is also the answer to it, and says so.
    pub fn button(self, allows_cost: bool) -> SharedString {
        match (self, allows_cost) {
            (Self::TouchId, false) => tr!("quick.locked.unlock_touch_id"),
            (Self::TouchId, true) => tr!("lock.cost.allow_touch_id"),
            (Self::MacPassword, false) => tr!("quick.locked.unlock_mac_password"),
            (Self::MacPassword, true) => tr!("lock.cost.allow_mac_password"),
            (Self::MasterPassword, false) => tr!("lock.unlock"),
            (Self::MasterPassword, true) => tr!("lock.cost.allow"),
        }
    }

    /// The label of the quiet button that offers this way next to another.
    pub fn second(self, allows_cost: bool) -> SharedString {
        match self {
            // It only brings up the field, so it allows nothing yet.
            Self::MasterPassword => tr!("lock.use_password"),
            way => way.button(allows_cost),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A vault with Touch ID set up, on a Mac whose sensor is in reach.
    fn facts() -> Facts {
        Facts {
            progress: Progress::Idle,
            file_missing: false,
            enrolled: true,
            sensor: Sensor::Ready,
            mac_password_allowed: true,
            cost: None,
            failure: None,
            touch_id_failure: None,
            touch_id_kept: false,
            saved_password_outdated: false,
            vault: "Team".into(),
            wrong_passwords: 0,
            password_wanted: false,
            key_file_wanted: false,
            key_file_known: false,
            password_focused: false,
            caps_lock: false,
        }
    }

    fn ask(facts: &Facts) -> Ask {
        match facts.stage() {
            Stage::Ask(ask) => ask,
            stage => panic!("the screen waits, but shows {stage:?}"),
        }
    }

    fn field(facts: &Facts) -> PasswordField {
        ask(facts).password.expect("the password field")
    }

    const COST: KdfCost = KdfCost {
        variant: Argon2Variant::Argon2id,
        memory: 1024 * 1024 * 1024,
        iterations: 40,
        parallelism: 4,
    };

    #[test]
    fn the_one_button_is_the_way_that_works_right_now() {
        // (enrolled, sensor, Mac password allowed) and the way in.
        for (enrolled, sensor, allowed, way) in [
            (true, Sensor::Ready, true, Way::TouchId),
            (true, Sensor::Ready, false, Way::TouchId),
            (true, Sensor::OutOfReach, true, Way::MacPassword),
            (true, Sensor::Missing, true, Way::MacPassword),
            (true, Sensor::OutOfReach, false, Way::MasterPassword),
            (true, Sensor::Missing, false, Way::MasterPassword),
            (false, Sensor::Ready, true, Way::MasterPassword),
            (false, Sensor::OutOfReach, true, Way::MasterPassword),
            (false, Sensor::Missing, false, Way::MasterPassword),
        ] {
            let ask = ask(&Facts {
                enrolled,
                sensor,
                mac_password_allowed: allowed,
                ..facts()
            });
            let case = format!("enrolled {enrolled}, {sensor:?}, allowed {allowed}");
            assert_eq!(ask.way, way, "{case}");
            if way == Way::MasterPassword {
                assert!(ask.password.is_some(), "the field at once: {case}");
                assert_eq!(ask.second, None, "{case}");
            } else {
                assert_eq!(ask.password, None, "one button, no field: {case}");
                assert_eq!(ask.second, Some(Way::MasterPassword), "{case}");
            }
        }
    }

    #[test]
    fn only_the_way_that_uses_touch_id_says_touch_id() {
        let touch_id = |label: SharedString| label.contains("Touch ID");
        for allows_cost in [false, true] {
            assert!(touch_id(Way::TouchId.button(allows_cost)));
            assert!(touch_id(Way::TouchId.second(allows_cost)));
            for way in [Way::MacPassword, Way::MasterPassword] {
                assert!(!touch_id(way.button(allows_cost)), "{way:?}");
                assert!(!touch_id(way.second(allows_cost)), "{way:?}");
            }
        }
    }

    #[test]
    fn the_password_field_takes_the_place_of_the_button_when_it_is_wanted() {
        for wanted in [
            Facts {
                password_wanted: true,
                ..facts()
            },
            Facts {
                key_file_wanted: true,
                ..facts()
            },
            Facts {
                failure: Some(UnlockFailure::SavedPassword),
                ..facts()
            },
        ] {
            let ask = ask(&wanted);
            assert_eq!(ask.way, Way::MasterPassword);
            assert!(ask.password.is_some());
            assert_eq!(ask.second, Some(Way::TouchId), "Touch ID stays in reach");
        }
        // The vault's file has a problem, and typing does not mend it.
        let unreadable = ask(&Facts {
            failure: Some(UnlockFailure::Unreadable),
            ..facts()
        });
        assert_eq!(unreadable.password, None);
        assert_eq!(unreadable.error, Some(tr!("lock.error.unreadable")));
    }

    #[test]
    fn a_key_file_next_to_the_vault_does_not_bring_up_the_fields() {
        let known = Facts {
            key_file_known: true,
            ..facts()
        };
        assert_eq!(ask(&known).password, None, "Touch ID uses it by itself");
        let typed = Facts {
            password_wanted: true,
            ..known
        };
        assert_eq!(field(&typed).key_file, KeyFile::Field);
        let unreadable = Facts {
            failure: Some(UnlockFailure::KeyFile),
            ..facts()
        };
        assert_eq!(field(&unreadable).key_file, KeyFile::Field);
    }

    /// One quiet button below the field: the other way in where there is
    /// one, the way with a key file where there is none.
    #[test]
    fn one_quiet_way_stands_below_the_field() {
        let typing = Facts {
            password_wanted: true,
            ..facts()
        };
        for (facts, second, key_file) in [
            (typing.clone(), Some(Way::TouchId), KeyFile::Hidden),
            (
                Facts {
                    sensor: Sensor::OutOfReach,
                    ..typing.clone()
                },
                Some(Way::MacPassword),
                KeyFile::Hidden,
            ),
            (
                Facts {
                    enrolled: false,
                    ..typing.clone()
                },
                None,
                KeyFile::Offered,
            ),
            (
                Facts {
                    sensor: Sensor::Missing,
                    mac_password_allowed: false,
                    ..typing
                },
                None,
                KeyFile::Offered,
            ),
        ] {
            assert_eq!(ask(&facts).second, second);
            assert_eq!(field(&facts).key_file, key_file);
        }
    }

    /// Touch ID would give the same password again, so the master password
    /// is the way until the screen goes, whatever goes wrong next.
    #[test]
    fn a_saved_password_that_no_longer_fits_is_no_way_in() {
        for failure in [
            UnlockFailure::SavedPassword,
            UnlockFailure::WrongPassword { key_file: false },
            UnlockFailure::Unreadable,
        ] {
            for sensor in [Sensor::Ready, Sensor::OutOfReach] {
                let ask = ask(&Facts {
                    failure: Some(failure),
                    saved_password_outdated: true,
                    sensor,
                    ..facts()
                });
                assert_eq!(ask.way, Way::MasterPassword);
                assert_eq!(ask.second, None);
                let field = ask.password.expect("the field");
                assert_eq!(field.key_file, KeyFile::Offered);
                assert!(!field.offers_touch_id, "it can be forgotten first");
            }
        }
    }

    /// FerrisPass does not open such a file with any password, so the screen
    /// asks for none.
    #[test]
    fn a_vault_that_no_password_opens_leaves_one_thing_to_do() {
        for failure in [
            UnlockFailure::Format,
            UnlockFailure::NotAVault,
            UnlockFailure::Limit(LimitExceeded::Memory),
            UnlockFailure::Limit(LimitExceeded::FileSize),
            UnlockFailure::Limit(LimitExceeded::Work),
        ] {
            for enrolled in [true, false] {
                let unusable = Facts {
                    failure: Some(failure),
                    enrolled,
                    password_wanted: true,
                    key_file_known: true,
                    ..facts()
                };
                let why = failure_sentence(failure).expect("a sentence");
                assert_eq!(
                    unusable.stage(),
                    Stage::Unusable {
                        why: why.clone(),
                        error: None
                    },
                );
                let kept = Facts {
                    touch_id_kept: true,
                    ..unusable
                };
                let error = Some(tr!("lock.error.touch_id_kept"));
                assert_eq!(kept.stage(), Stage::Unusable { why, error });
            }
        }
        // The next attempt at these may go better.
        for failure in [
            UnlockFailure::Incomplete,
            UnlockFailure::NotAllowed,
            UnlockFailure::Unreadable,
        ] {
            let again = ask(&Facts {
                failure: Some(failure),
                password_wanted: true,
                ..facts()
            });
            assert!(again.password.is_some(), "{failure:?}");
        }
    }

    #[test]
    fn a_dialog_of_macos_and_an_opening_vault_offer_nothing() {
        let confirm = |facts: Facts| {
            Facts {
                progress: Progress::Confirm,
                // None of this may bring a field or a button back.
                file_missing: true,
                password_wanted: true,
                cost: Some(COST),
                failure: Some(UnlockFailure::Unreadable),
                ..facts
            }
            .stage()
        };
        assert_eq!(confirm(facts()), Stage::Confirm(Way::TouchId));
        assert_eq!(
            confirm(Facts {
                sensor: Sensor::OutOfReach,
                ..facts()
            }),
            Stage::Confirm(Way::MacPassword)
        );
        assert_eq!(
            confirm(Facts {
                sensor: Sensor::OutOfReach,
                mac_password_allowed: false,
                ..facts()
            }),
            Stage::Confirm(Way::MacPassword),
            "the setting changed under the dialog"
        );
        assert_eq!(
            Facts {
                progress: Progress::Opening,
                file_missing: true,
                ..facts()
            }
            .stage(),
            Stage::Opening
        );
    }

    #[test]
    fn a_missing_file_leaves_one_thing_to_do() {
        for enrolled in [true, false] {
            let gone = Facts {
                file_missing: true,
                enrolled,
                ..facts()
            };
            let why = tr!("quick.locked.file_missing", vault = "Team");
            assert_eq!(gone.stage(), Stage::Unusable { why, error: None });
            // Not away from under someone who types.
            for typing in [
                Facts {
                    password_wanted: true,
                    ..gone.clone()
                },
                Facts {
                    key_file_wanted: true,
                    ..gone.clone()
                },
            ] {
                assert!(ask(&typing).password.is_some());
            }
        }
    }

    #[test]
    fn a_wrong_password_marks_the_field_and_the_third_adds_a_hint() {
        for typed in 1..=5 {
            let wrong = Facts {
                failure: Some(UnlockFailure::WrongPassword { key_file: false }),
                wrong_passwords: typed,
                ..facts()
            };
            assert_eq!(ask(&wrong).error, Some(tr!("msg.wrong_master_password")));
            assert!(field(&wrong).wrong);
            assert_eq!(
                field(&wrong).written_down,
                typed >= 3,
                "wrong {typed} times"
            );
        }
        // The hint is about the password, not about a file that is damaged.
        let other = Facts {
            failure: Some(UnlockFailure::Incomplete),
            wrong_passwords: 4,
            password_wanted: true,
            ..facts()
        };
        assert!(!field(&other).written_down);
        assert!(!field(&other).wrong, "nothing typed is wrong");
        assert_eq!(ask(&other).error, Some(tr!("msg.file_incomplete")));
    }

    #[test]
    fn a_cost_question_changes_every_label_that_allows_it() {
        let asked = Facts {
            cost: Some(COST),
            failure: Some(UnlockFailure::CostQuestion),
            ..facts()
        };
        let shown = ask(&asked);
        assert_eq!(shown.error, None, "a question is no error");
        let cost = shown.cost.expect("the question");
        let seconds = COST.estimated_seconds() as usize;
        assert_eq!(cost.sentence, tp!("lock.cost.seconds", seconds));
        for part in ["Argon2id", "MiB", "40", "4"] {
            assert!(cost.settings.contains(part), "{part} in {}", cost.settings);
        }
        for way in [Way::TouchId, Way::MacPassword, Way::MasterPassword] {
            assert_ne!(way.button(true), way.button(false), "{way:?}");
        }
        // This one brings up the field and allows nothing yet.
        assert_eq!(
            Way::MasterPassword.second(true),
            Way::MasterPassword.second(false)
        );
        let slow = Facts {
            cost: Some(KdfCost {
                iterations: 4000,
                ..COST
            }),
            ..facts()
        };
        assert_eq!(
            ask(&slow).cost.expect("the question").sentence,
            tr!("lock.cost.long")
        );
    }

    #[test]
    fn a_cost_that_is_allowed_is_named_exactly() {
        use i18n::Language;
        assert_eq!(memory(1024 * 1024 * 1024, Language::English), "1,024 MiB");
        assert_eq!(memory(1024 * 1024 * 1024, Language::German), "1.024 MiB");
        assert_eq!(memory(1024 * 1024 + 1024, Language::English), "1,025 KiB");
        assert_eq!(memory(1025, Language::English), "1,025 B");
    }

    #[test]
    fn a_closed_lid_is_named_only_where_touch_id_is_set_up() {
        let out = |enrolled, sensor| {
            ask(&Facts {
                enrolled,
                sensor,
                ..facts()
            })
            .sensor_out_of_reach
        };
        assert!(out(true, Sensor::OutOfReach));
        assert!(!out(true, Sensor::Ready));
        assert!(!out(true, Sensor::Missing));
        assert!(!out(false, Sensor::OutOfReach));
        // What has to be read comes first.
        for busy in [
            Facts {
                cost: Some(COST),
                ..facts()
            },
            Facts {
                failure: Some(UnlockFailure::Unreadable),
                ..facts()
            },
        ] {
            let ask = ask(&Facts {
                sensor: Sensor::OutOfReach,
                ..busy
            });
            assert!(!ask.sensor_out_of_reach);
        }
    }

    #[test]
    fn touch_id_is_offered_where_the_mac_has_it_and_the_vault_does_not_use_it() {
        let offered = |enrolled, sensor| {
            field(&Facts {
                enrolled,
                sensor,
                password_wanted: true,
                ..facts()
            })
            .offers_touch_id
        };
        assert!(offered(false, Sensor::Ready));
        assert!(offered(false, Sensor::OutOfReach));
        assert!(!offered(false, Sensor::Missing));
        assert!(!offered(true, Sensor::Ready));
    }

    #[test]
    fn caps_lock_shows_while_the_password_has_the_focus() {
        for (caps_lock, focused, shows) in [
            (true, true, true),
            (true, false, false),
            (false, true, false),
        ] {
            let facts = Facts {
                caps_lock,
                password_focused: focused,
                password_wanted: true,
                ..facts()
            };
            assert_eq!(field(&facts).caps_lock, shows);
        }
    }

    #[test]
    fn what_touch_id_answered_is_a_sentence_and_never_a_text_of_macos() {
        const TECHNICAL: &str = "errSecInteractionNotAllowed -25308";
        let said = |failure| {
            ask(&Facts {
                touch_id_failure: Some(failure),
                ..facts()
            })
            .error
        };
        assert_eq!(said(BiometricError::UserCancelled), None);
        assert_eq!(said(BiometricError::Interrupted), None);
        assert_eq!(
            said(BiometricError::AuthFailed),
            Some(tr!("lock.error.not_recognized"))
        );
        for gone in [BiometricError::Invalidated, BiometricError::NotFound] {
            assert_eq!(said(gone), Some(tr!("lock.error.touch_id_gone")));
        }
        assert_eq!(
            said(BiometricError::Backend(TECHNICAL.into())),
            Some(tr!("lock.error.touch_id_failed"))
        );
    }

    #[test]
    fn a_password_that_stays_in_the_keychain_is_said_first() {
        let kept = Facts {
            touch_id_kept: true,
            failure: Some(UnlockFailure::WrongPassword { key_file: false }),
            ..facts()
        };
        assert_eq!(ask(&kept).error, Some(tr!("lock.error.touch_id_kept")));
        assert!(!field(&kept).wrong, "nothing typed is wrong");
    }

    #[test]
    fn every_failure_has_a_sentence_of_its_own_or_a_place_on_the_screen() {
        use std::collections::HashSet;
        let limits = [
            LimitExceeded::Memory,
            LimitExceeded::FileSize,
            LimitExceeded::Work,
        ];
        let failures = [
            UnlockFailure::NothingEntered,
            UnlockFailure::WrongPassword { key_file: false },
            UnlockFailure::WrongPassword { key_file: true },
            UnlockFailure::SavedPassword,
            UnlockFailure::KeyFile,
            UnlockFailure::NotAllowed,
            UnlockFailure::Incomplete,
            UnlockFailure::Format,
            UnlockFailure::NotAVault,
            UnlockFailure::Unreadable,
        ]
        .into_iter()
        .chain(limits.map(UnlockFailure::Limit));
        let mut sentences = HashSet::new();
        for failure in failures {
            let sentence = failure_sentence(failure).expect("a sentence");
            assert!(!sentence.is_empty());
            assert!(sentences.insert(sentence), "{failure:?} reads like another");
        }
        // These two show as the question and as the screen of its own.
        assert_eq!(failure_sentence(UnlockFailure::CostQuestion), None);
        assert_eq!(failure_sentence(UnlockFailure::FileMissing), None);
    }

    /// The limits stand in the sentences as text; this holds them to the
    /// numbers the reader enforces.
    #[test]
    fn the_limits_named_are_the_limits_enforced() {
        let memory = failure_sentence(UnlockFailure::Limit(LimitExceeded::Memory)).unwrap();
        assert!(memory.contains("1 GB"), "{memory}");
        assert_eq!(
            crate::keepass::limits::MAX_ARGON2_MEMORY,
            1024 * 1024 * 1024
        );
        let size = failure_sentence(UnlockFailure::Limit(LimitExceeded::FileSize)).unwrap();
        assert!(size.contains("250 MB"), "{size}");
        assert_eq!(crate::keepass::limits::MAX_KDBX_BYTES, 250_000_000);
    }
}
