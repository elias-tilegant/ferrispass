//! The step that gives a vault another master password: what stands next to
//! the fields, and how it went.
//!
//! `AppState::change_master_password` does it, and
//! `AppState::password_change` says how it stands. Why a password is too easy is
//! said as in the first start.

use gpui::SharedString;

use super::{Note, Tone, say, touch_id};
use crate::app::{PasswordChange, PasswordRefused, TouchIdAfterwards};
use crate::keepass::master_password::TooEasy;
use crate::tr;
use crate::ui::vm::save::not_saved;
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
        PasswordChange::Running => {
            return Note::plain(tr!("vault_settings.new_password.saving"));
        }
        PasswordChange::Failed(trouble) => {
            return Note::bad(say([
                not_saved(trouble, false).said,
                tr!("vault_settings.new_password.unchanged"),
            ]));
        }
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

/// Whether [`outcome`] says that already, so that the row above need not.
pub(super) fn says_that_touch_id_has_the_old(change: Option<PasswordChange>) -> bool {
    let touch_id = TouchIdAfterwards::KeepsTheOld;
    change == Some(PasswordChange::Done { touch_id })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keepass::SaveTrouble;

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
}
