//! The step that gives a vault another master password: what stands next to
//! the fields, and how it went.
//!
//! `AppState::change_master_password` does it, and
//! `AppState::password_change` says how it stands. Why a password is too easy is
//! said as in the first start.

use gpui::SharedString;

use super::{Note, Tone, say, touch_id};
use crate::app::{PasswordChange, PasswordRefused, TouchIdAfterwards};
use crate::keepass::SaveTrouble;
use crate::keepass::master_password::TooEasy;
use crate::tr;
use crate::ui::vm::save::{not_saved, not_saved_with_a_page};
use crate::ui::vm::start::too_easy;

/// The field an error belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Current,
    New,
    Again,
}

impl Field {
    pub fn label(self) -> SharedString {
        match self {
            Self::Current => tr!("vault_settings.new_password.current"),
            Self::New => tr!("vault_settings.new_password.new"),
            Self::Again => tr!("vault_settings.new_password.again"),
        }
    }
}

/// The button below the fields.
pub fn change() -> SharedString {
    tr!("vault_settings.new_password.change")
}

/// The two new passwords are the same, or this is what to say.
pub fn typed_twice(new: &str, again: &str) -> Result<(), (Field, SharedString)> {
    if new == again {
        Ok(())
    } else {
        Err((Field::Again, tr!("vault_settings.new_password.differs")))
    }
}

/// Why nothing was changed, and where that stands. `None` for the field when
/// it is about none of them.
pub fn refused(why: PasswordRefused<TooEasy>) -> (Option<Field>, SharedString) {
    match why {
        PasswordRefused::WrongPassword => {
            (Some(Field::Current), tr!("vault_settings.touch_id.wrong"))
        }
        PasswordRefused::Empty => (Some(Field::New), tr!("vault_settings.new_password.empty")),
        PasswordRefused::TheSame => (
            Some(Field::New),
            tr!("vault_settings.new_password.the_same"),
        ),
        PasswordRefused::TooEasy(reason) => (
            Some(Field::New),
            say([too_easy(reason), tr!("start.own.add_words")]),
        ),
        PasswordRefused::Running => (None, tr!("vault_settings.new_password.saving")),
        PasswordRefused::Locked => (
            None,
            say([
                tr!("vault_settings.new_password.locked"),
                tr!("vault_settings.new_password.unchanged"),
                tr!("vault_settings.new_password.unlock"),
            ]),
        ),
    }
}

/// What is true by now of what a change can have left behind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Now {
    /// Whether the vault is locked.
    pub locked: bool,
    /// It is, and changes to it that are not in its file wait there.
    pub unsaved_behind_the_lock: bool,
    /// The main window asks about the file of the vault, and the change waits
    /// for the answer.
    pub asks_elsewhere: bool,
    /// The main window has the page "Differences". There no change waits for
    /// an answer: it fails.
    pub has_a_page: bool,
    /// Something waits on that page.
    pub decides: bool,
    pub touch_id: bool,
    pub touch_id_is_outdated: bool,
    /// Without a sensor Touch ID can only be turned off.
    pub sensor: bool,
    /// Where a copy is that may still have the password from before.
    pub old_copy: Option<&'static str>,
}

/// How it went, in a sentence or two. Of what became of Touch ID and of the
/// copy it says only what is still so.
pub fn outcome(change: PasswordChange, now: &Now) -> Note {
    let touch_id = match change {
        // The question may be behind this window.
        PasswordChange::Running if now.asks_elsewhere => {
            return Note::of(Tone::Attention, tr!("vault_settings.new_password.asks"));
        }
        PasswordChange::Running => {
            return Note::plain(tr!("vault_settings.new_password.saving"));
        }
        PasswordChange::Failed(trouble) => return Note::bad(failed(trouble, now)),
        PasswordChange::Done { touch_id } => touch_id,
    };
    let mut tone = Tone::Good;
    let touch_id = match touch_id {
        TouchIdAfterwards::GoesOn if now.touch_id && !now.touch_id_is_outdated => {
            Some(tr!("vault_settings.new_password.touch_id_goes_on"))
        }
        TouchIdAfterwards::TurnedOff if !now.touch_id => {
            tone = Tone::Attention;
            let off = tr!("vault_settings.new_password.touch_id_off");
            let again = || tr!("vault_settings.new_password.touch_id_again");
            Some(say([off].into_iter().chain(now.sensor.then(again))))
        }
        TouchIdAfterwards::KeepsTheOld if now.touch_id_is_outdated => {
            tone = Tone::Attention;
            Some(touch_id::outdated(now.sensor))
        }
        _ => None,
    };
    let copy = now
        .old_copy
        .map(|place| tr!("vault_settings.new_password.old_copy", place = place));
    let done = Some(tr!("vault_settings.new_password.done"));
    // Nobody but the user knows whether there is one: `Act::PrintSheet`.
    let sheet = Some(tr!("vault_settings.new_password.old_sheet"));
    Note::of(
        tone,
        say([done, copy, touch_id, sheet].into_iter().flatten()),
    )
}

/// Why the new password is not in the file, and what to do where trying again
/// is not enough.
fn failed(trouble: SaveTrouble, now: &Now) -> SharedString {
    let unchanged = tr!("vault_settings.new_password.unchanged");
    if trouble == SaveTrouble::BothChanged && now.has_a_page {
        let not_saved = not_saved_with_a_page(trouble, now.locked);
        let again = tr!("vault_settings.new_password.then_again");
        return match now.locked {
            false if now.decides => {
                let decide = tr!("vault_settings.new_password.decide");
                say([not_saved.said, unchanged, decide, again])
            }
            // It is decided by now.
            false => say([not_saved.said, unchanged]),
            // The changes come back with the vault, and so does the question.
            true if now.unsaved_behind_the_lock => {
                say([not_saved.said, unchanged, not_saved.next, again])
            }
            true => {
                let unlocked = tr!("vault_settings.new_password.choose_locked");
                say([not_saved.said, unchanged, unlocked])
            }
        };
    }
    let not_saved = not_saved(trouble, now.locked);
    match (trouble, now.locked) {
        (SaveTrouble::BothChanged, false) => {
            let choose = tr!("vault_settings.new_password.choose");
            say([not_saved.said, unchanged, choose])
        }
        (SaveTrouble::BothChanged, true) => {
            let choose = tr!("vault_settings.new_password.choose_locked");
            say([not_saved.said, unchanged, choose])
        }
        // The file has another password, only not this one.
        (SaveTrouble::OtherKey, false) => {
            let unlock = tr!("vault_settings.new_password.other_key");
            say([not_saved.said, unlock])
        }
        // Changes that wait behind the lock come back with the key from
        // before, and only then can somebody give them up. The lock screen
        // says it in the same words.
        (SaveTrouble::OtherKey, true) if now.unsaved_behind_the_lock => {
            say([not_saved.said, not_saved.next])
        }
        (SaveTrouble::OtherKey, true) => {
            let unlock = tr!("vault_settings.new_password.other_key_locked");
            say([not_saved.said, unlock])
        }
        (SaveTrouble::CostQuestion, _) => say([not_saved.said, unchanged, not_saved.next]),
        _ => say([not_saved.said, unchanged]),
    }
}

/// Whether [`outcome`] says that already, so that the row above need not.
pub(super) fn says_that_touch_id_has_the_old(change: Option<PasswordChange>) -> bool {
    let touch_id = TouchIdAfterwards::KeepsTheOld;
    change == Some(PasswordChange::Done { touch_id })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_stands_at_its_field() {
        let cases = [
            (PasswordRefused::WrongPassword, Some(Field::Current)),
            (PasswordRefused::Empty, Some(Field::New)),
            (PasswordRefused::TheSame, Some(Field::New)),
            (PasswordRefused::TooEasy(TooEasy::Short), Some(Field::New)),
            (PasswordRefused::Running, None),
            (PasswordRefused::Locked, None),
        ];
        let mut said = Vec::new();
        for (why, field) in cases {
            let (at, sentence) = refused(why);
            assert_eq!(at, field, "{sentence}");
            assert!(!said.contains(&sentence), "{sentence}");
            said.push(sentence);
        }
        // Why, and what helps.
        let easy = "It is still short. Add two or three words that do not belong together.";
        assert!(said.contains(&easy.into()));
        assert!(typed_twice("a", "a").is_ok());
        assert_eq!(typed_twice("a", "b").unwrap_err().0, Field::Again);
    }

    /// It says what became of Touch ID and of the copy, and only for as long as
    /// it is so. A failure says that the password is what it was.
    #[test]
    fn the_outcome_says_what_is_still_so() {
        use TouchIdAfterwards::{GoesOn, KeepsTheOld, NotUsed, TurnedOff};
        let done = |touch_id, now: Now| outcome(PasswordChange::Done { touch_id }, &now);
        let off = Now {
            sensor: true,
            ..Now::default()
        };
        let on = Now {
            touch_id: true,
            ..off
        };
        let outdated = Now {
            touch_id_is_outdated: true,
            ..on
        };
        let is_active = "The new master password is active now.";
        let sheet = "An emergency sheet with the old password no longer unlocks this vault. \
                     If you have one, make a new one.";
        for (touch_id, now, words) in [
            (NotUsed, off, ""),
            (GoesOn, on, " Touch ID works as before."),
            (
                TurnedOff,
                off,
                " Touch ID is off now. Turn it on again if you want to keep using it.",
            ),
            (
                KeepsTheOld,
                outdated,
                " Your login keychain still has the old master password. \
                 Turn Touch ID off and on again.",
            ),
            // Without a sensor nobody can turn it on again.
            (TurnedOff, Now::default(), " Touch ID is off now."),
            (
                KeepsTheOld,
                Now {
                    sensor: false,
                    ..outdated
                },
                " The old master password is still in your login keychain. Turn Touch ID off.",
            ),
            // Since then somebody has turned it on or off.
            (GoesOn, off, ""),
            (TurnedOff, on, ""),
            (KeepsTheOld, off, ""),
            (KeepsTheOld, on, ""),
        ] {
            let said = done(touch_id, now);
            assert_eq!(said.text, format!("{is_active}{words} {sheet}"));
            // Touch ID is not what it was, and that is the user's to change.
            let tone = if matches!(touch_id, TurnedOff | KeepsTheOld) && !words.is_empty() {
                Tone::Attention
            } else {
                Tone::Good
            };
            assert_eq!(said.tone, tone, "{said:?}");
        }
        let old_copy = Now {
            old_copy: Some("SharePoint"),
            ..off
        };
        assert_eq!(
            done(NotUsed, old_copy).text,
            format!(
                "{is_active} Until the next sync the copy in SharePoint still has the old one. {sheet}"
            )
        );
        let failed = outcome(PasswordChange::Failed(SaveTrouble::NoRoom), &old_copy);
        assert_eq!(
            failed,
            Note::bad("Not saved. The disk is full. The password has not changed.".into())
        );
    }

    /// While the main window asks which version stays, nothing is being saved.
    #[test]
    fn a_change_that_waits_for_an_answer_says_where() {
        let running = |asks_elsewhere| {
            let now = Now {
                asks_elsewhere,
                ..Now::default()
            };
            outcome(PasswordChange::Running, &now)
        };
        let saving = running(false);
        assert_eq!(saving.tone, Tone::Plain);
        assert_eq!(saving.text, "Saving the new master password…");
        let asks = running(true);
        assert_eq!(asks.tone, Tone::Attention);
        assert!(asks.text.starts_with("In the main window"), "{asks:?}");
    }

    /// Where trying again is not enough, a change that failed says what to do,
    /// in the unlocked vault and behind the lock. A password that somebody has
    /// changed elsewhere is not said to be what it was.
    #[test]
    fn a_failed_change_says_what_to_do_next() {
        let failed = |trouble, locked| {
            let now = Now {
                locked,
                ..Now::default()
            };
            String::from(outcome(PasswordChange::Failed(trouble), &now).text)
        };
        let both = "Not saved. The same thing was changed here and in the file. \
                    The password has not changed.";
        assert_eq!(
            failed(SaveTrouble::BothChanged, false),
            format!(
                "{both} Bring the vault to the front in the main window and try again. \
                 FerrisPass may ask there which version stays."
            )
        );
        assert_eq!(
            failed(SaveTrouble::BothChanged, true),
            format!("{both} Try again once the vault is unlocked.")
        );
        // With the page the same try fails until everything there is decided.
        let on_the_page = |locked, unsaved_behind_the_lock, decides| {
            let now = Now {
                locked,
                unsaved_behind_the_lock,
                decides,
                has_a_page: true,
                ..Now::default()
            };
            let failed = PasswordChange::Failed(SaveTrouble::BothChanged);
            String::from(outcome(failed, &now).text)
        };
        assert_eq!(
            on_the_page(false, false, true),
            format!(
                "{both} First decide under “Differences” in the main window what stays. \
                 Then try again."
            )
        );
        assert_eq!(on_the_page(false, false, false), both);
        assert_eq!(
            on_the_page(true, true, false),
            format!(
                "{both} Unlock the vault and decide under “Differences” what stays. \
                 Then try again."
            )
        );
        assert_eq!(
            on_the_page(true, false, false),
            format!("{both} Try again once the vault is unlocked.")
        );
        let other = "Not saved. The file’s password or key file was changed elsewhere.";
        assert_eq!(
            failed(SaveTrouble::OtherKey, false),
            format!(
                "{other} Lock the vault, then unlock it with the password or key file it has now."
            )
        );
        assert_eq!(
            failed(SaveTrouble::OtherKey, true),
            format!("{other} Unlock the vault with the password or key file it has now.")
        );
        // With that one it would not open.
        let unsaved = Now {
            locked: true,
            unsaved_behind_the_lock: true,
            ..Now::default()
        };
        assert_eq!(
            outcome(PasswordChange::Failed(SaveTrouble::OtherKey), &unsaved).text,
            format!("{other} Unlock the vault to see your changes, or discard them.")
        );
    }
}
