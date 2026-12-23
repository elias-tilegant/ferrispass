//! What a window says about a save that did not reach the file.
//!
//! - What happened is one sentence, from the typed failure. No text of macOS
//!   or of a library is in it.
//! - "FerrisPass keeps trying" stands only where trying can help. Elsewhere
//!   stands what to do: a folder nobody may write to doesn't open by waiting.
//! - "Save again" is offered only where the same save can ever work.
//! - Behind the lock nobody can look at an entry, delete one or choose between
//!   two, so where that is needed the screen says to unlock the vault first.
//! - That the changes are only in FerrisPass is said wherever they are.

use gpui::SharedString;

use crate::keepass::SaveTrouble;
use crate::tr;

/// The sentences about a failed save, for a window to place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotSaved {
    /// What happened.
    pub said: SharedString,
    /// Where the changes are, unless they are in the file as well.
    pub still_here: Option<SharedString>,
    /// What FerrisPass does, or what the person can do.
    pub next: SharedString,
}

impl NotSaved {
    /// All of it, for a place with room for it.
    pub fn in_full(&self) -> SharedString {
        let sentences = [Some(&self.said), self.still_here.as_ref(), Some(&self.next)];
        let sentences: Vec<&str> = sentences.into_iter().flatten().map(|it| &**it).collect();
        sentences.join(" ").into()
    }
}

/// `locked` says that the vault waits behind the lock.
pub fn not_saved(trouble: SaveTrouble, locked: bool) -> NotSaved {
    let (why, next) = match trouble {
        SaveTrouble::Unconfirmed => {
            return NotSaved {
                said: tr!("save.unconfirmed"),
                still_here: None,
                next: tr!("save.next.keeps_trying"),
            };
        }
        SaveTrouble::NoRoom => (tr!("save.why.no_room"), tr!("save.next.no_room")),
        SaveTrouble::InUse => (tr!("save.why.in_use"), tr!("save.next.keeps_trying")),
        SaveTrouble::Other => (tr!("save.why.not_written"), tr!("save.next.keeps_trying")),
        SaveTrouble::NotAllowed => (tr!("save.why.not_allowed"), tr!("save.next.not_allowed")),
        SaveTrouble::Missing => (tr!("save.why.missing"), tr!("save.next.missing")),
        SaveTrouble::ChangedElsewhere => (
            tr!("save.why.changed_elsewhere"),
            tr!("save.next.changed_elsewhere"),
        ),
        SaveTrouble::JustChanged => (tr!("save.why.just_changed"), tr!("save.next.keeps_trying")),
        SaveTrouble::BothChanged => (tr!("save.why.both_changed"), tr!("save.next.both_changed")),
        SaveTrouble::OtherKey => (tr!("save.why.other_key"), tr!("save.next.other_key")),
        SaveTrouble::NoVault => (tr!("save.why.no_vault"), tr!("save.next.no_vault")),
        SaveTrouble::CostQuestion => (
            tr!("save.why.cost_question"),
            tr!("save.next.cost_question"),
        ),
        SaveTrouble::TooLarge => (
            tr!("save.why.too_large", limit = "250 MB"),
            tr!("save.next.too_large"),
        ),
        SaveTrouble::FileTooLarge => (
            tr!("save.why.file_too_large", limit = "250 MB"),
            tr!("save.next.file_too_large"),
        ),
        SaveTrouble::FileTooCostly => (
            tr!("save.why.file_too_costly"),
            tr!("save.next.file_too_costly"),
        ),
        SaveTrouble::SecondName => (tr!("save.why.second_name"), tr!("save.next.second_name")),
        SaveTrouble::OldFormat => (tr!("save.why.old_format"), tr!("save.next.old_format")),
    };
    // What helps there is something to do in the unlocked vault.
    let next = match trouble {
        _ if !locked || trouble.remedy().saving_again_helps() => next,
        SaveTrouble::BothChanged => tr!("save.next.unlock_to_choose"),
        SaveTrouble::CostQuestion => tr!("save.next.unlock_to_allow"),
        _ => tr!("save.next.unlock_to_see"),
    };
    NotSaved {
        said: tr!("save.not_saved", why = why),
        still_here: Some(tr!("save.still_here")),
        next,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keepass::Remedy;

    const ALL: [SaveTrouble; 17] = [
        SaveTrouble::NoRoom,
        SaveTrouble::InUse,
        SaveTrouble::Unconfirmed,
        SaveTrouble::Other,
        SaveTrouble::NotAllowed,
        SaveTrouble::Missing,
        SaveTrouble::ChangedElsewhere,
        SaveTrouble::JustChanged,
        SaveTrouble::BothChanged,
        SaveTrouble::OtherKey,
        SaveTrouble::NoVault,
        SaveTrouble::CostQuestion,
        SaveTrouble::TooLarge,
        SaveTrouble::FileTooLarge,
        SaveTrouble::FileTooCostly,
        SaveTrouble::SecondName,
        SaveTrouble::OldFormat,
    ];

    #[test]
    fn only_a_failure_that_can_pass_gets_a_promise() {
        for (trouble, locked) in ALL.iter().flat_map(|it| [(*it, false), (*it, true)]) {
            let shown = not_saved(trouble, locked).in_full();
            let promises = [
                tr!("save.next.keeps_trying"),
                tr!("save.next.no_room"),
                tr!("save.next.no_vault"),
            ];
            let promise = promises.iter().any(|promise| shown.contains(&**promise));
            let passes = trouble.remedy() == Remedy::Time;
            assert_eq!(promise, passes, "{trouble:?}: {shown}");
            // Nobody is sent to a button that is not there, or that can't help.
            let again = shown.contains("save again");
            assert_eq!(again, trouble.remedy() == Remedy::AHand, "{shown}");
        }
    }

    /// Noting a change, deleting an entry and choosing between two versions
    /// all need the vault unlocked. What Finder or KeePassXC can solve is the
    /// same on both sides.
    #[test]
    fn a_locked_vault_gets_no_advice_that_needs_it_unlocked() {
        for trouble in ALL {
            let needs_the_vault = [
                tr!("save.next.changed_elsewhere"),
                tr!("save.next.both_changed"),
                tr!("save.next.other_key"),
                tr!("save.next.cost_question"),
                tr!("save.next.too_large"),
            ]
            .contains(&not_saved(trouble, false).next);
            let locked = not_saved(trouble, true);
            assert_eq!(
                locked.next.starts_with("Unlock the vault"),
                needs_the_vault,
                "{trouble:?}"
            );
            // The button next to it is the one for that.
            assert_ne!(needs_the_vault, trouble.remedy().saving_again_helps());
            assert_eq!(locked.said, not_saved(trouble, false).said);
        }
    }

    #[test]
    fn every_failure_says_what_happened_and_where_the_changes_are() {
        assert_eq!(
            not_saved(SaveTrouble::NoRoom, false).in_full(),
            "Not saved. The disk is full. Your changes are still in FerrisPass, but not in the \
             file. Make some room, and FerrisPass saves by itself."
        );
        assert_eq!(
            not_saved(SaveTrouble::TooLarge, false).said,
            "Not saved. The vault has grown larger than 250 MB."
        );
        assert_eq!(
            not_saved(SaveTrouble::FileTooLarge, false).in_full(),
            "Not saved. The file is now larger than 250 MB. Your changes are still in \
             FerrisPass, but not in the file. Make it smaller in the program that changed it, \
             then save again."
        );
        assert_eq!(crate::keepass::limits::MAX_KDBX_BYTES, 250_000_000);
        let mut said: Vec<SharedString> =
            ALL.map(|trouble| not_saved(trouble, false).said).to_vec();
        said.sort();
        said.dedup();
        assert_eq!(said.len(), ALL.len(), "two failures sound the same");
        for trouble in ALL {
            assert_eq!(
                not_saved(trouble, false).still_here.is_none(),
                trouble == SaveTrouble::Unconfirmed,
                "{trouble:?}"
            );
        }
    }
}
