//! The step that gives a vault another master password: what stands next to
//! the fields, and how it went.
//!
//! `AppState::change_master_password` does it, and
//! `AppState::password_change` says how it stands. The reason why a password is
//! too easy comes from whoever judges it, with its own words.

use gpui::SharedString;

use super::say;
use crate::app::{PasswordChange, PasswordRefused, TouchIdAfterwards};
use crate::tr;
use crate::ui::vm::save::not_saved;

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
/// it is about none of them. `too_easy` words the reason of the judge.
pub fn refused<R>(
    why: PasswordRefused<R>,
    too_easy: impl FnOnce(R) -> SharedString,
) -> (Option<Field>, SharedString) {
    match why {
        PasswordRefused::WrongPassword => {
            (Some(Field::Current), tr!("vault_settings.touch_id.wrong"))
        }
        PasswordRefused::Empty => (Some(Field::New), tr!("vault_settings.new_password.empty")),
        PasswordRefused::TheSame => (
            Some(Field::New),
            tr!("vault_settings.new_password.the_same"),
        ),
        PasswordRefused::TooEasy(reason) => (Some(Field::New), too_easy(reason)),
        PasswordRefused::Running => (None, tr!("vault_settings.new_password.saving")),
        PasswordRefused::Locked => (None, tr!("vault_settings.new_password.locked")),
    }
}

/// How it went, in a sentence or two. What it says about Touch ID is what
/// became of it, and not what was planned.
pub fn outcome(change: PasswordChange) -> SharedString {
    match change {
        PasswordChange::Running => tr!("vault_settings.new_password.saving"),
        PasswordChange::Failed(trouble) => say([
            not_saved(trouble, false).said,
            tr!("vault_settings.new_password.unchanged"),
        ]),
        PasswordChange::Done { touch_id } => {
            let touch_id = match touch_id {
                TouchIdAfterwards::NotUsed => None,
                TouchIdAfterwards::GoesOn => {
                    Some(tr!("vault_settings.new_password.touch_id_goes_on"))
                }
                TouchIdAfterwards::TurnedOff => {
                    Some(tr!("vault_settings.new_password.touch_id_off"))
                }
                TouchIdAfterwards::KeepsTheOld => {
                    Some(tr!("vault_settings.new_password.touch_id_has_the_old"))
                }
            };
            say([tr!("vault_settings.new_password.done")]
                .into_iter()
                .chain(touch_id))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keepass::SaveTrouble;

    #[test]
    fn every_error_stands_at_its_field() {
        let refused = |why| refused::<&str>(why, |reason| reason.into());
        let cases = [
            (PasswordRefused::WrongPassword, Some(Field::Current)),
            (PasswordRefused::Empty, Some(Field::New)),
            (PasswordRefused::TheSame, Some(Field::New)),
            (PasswordRefused::TooEasy("On every list."), Some(Field::New)),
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
        assert!(said.contains(&"On every list.".into()));
        assert!(typed_twice("a", "a").is_ok());
        assert_eq!(typed_twice("a", "b").unwrap_err().0, Field::Again);
    }

    /// Touch ID is promised only where it goes on, and a failure says that
    /// the password is what it was.
    #[test]
    fn the_outcome_says_what_became_of_touch_id() {
        let done = |touch_id| outcome(PasswordChange::Done { touch_id });
        let not_used = done(TouchIdAfterwards::NotUsed);
        assert!(!not_used.contains("Touch ID"), "{not_used}");
        assert_eq!(
            done(TouchIdAfterwards::GoesOn),
            "The new master password applies now. Touch ID works as before."
        );
        for (touch_id, words) in [
            (TouchIdAfterwards::TurnedOff, "Touch ID is off now."),
            (
                TouchIdAfterwards::KeepsTheOld,
                "still in your login keychain",
            ),
        ] {
            let said = done(touch_id);
            assert!(
                said.contains(words) && !said.contains("as before"),
                "{said}"
            );
        }
        let failed = outcome(PasswordChange::Failed(SaveTrouble::NoRoom));
        assert_eq!(
            failed,
            "Not saved. The disk is full. The password has not changed."
        );
    }
}
