//! What the window shows while FerrisPass is locked and a change is not in the
//! vault's file yet.
//!
//! No entry can be seen any more by then. What is left to say is what becomes
//! of the change, and this module decides that:
//!
//! - While the save runs, one line says so. There is nothing to press.
//! - Once it has failed, one button does the one thing that can help: save
//!   again, or unlock the vault where somebody has to look at it. The reason
//!   stands above the button, since nobody presses one before they know what it
//!   is about. The title says that the changes are not saved. That FerrisPass
//!   is locked is the title of every other day.
//! - Where that is saving again, unlocking is the quiet second way, whatever
//!   the reason is. A file that is gone for good never takes a save, and
//!   without a way in nobody would see these changes again.
//! - FerrisPass tries again by itself while somebody looks at this. A try
//!   changes no button and moves none, it only dims what cannot be pressed
//!   for the moment.
//! - Giving the changes up is the other way out. It is quiet, stands away from
//!   the button and asks first, because nothing brings the changes back. Where
//!   an encrypted copy has all of them, the question says so.

use gpui::SharedString;

use crate::keepass::SaveTrouble;
use crate::ui::vm::{lock, save};
use crate::{tp, tr};

/// Everything the screen depends on.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// Why the save of the vault the screen speaks of failed, as far as there
    /// is something to say about it.
    pub trouble: Option<SaveTrouble>,
    /// The save, or a repeat of it, is running.
    pub saving: bool,
    /// It takes longer than any save should.
    pub is_slow: bool,
    /// The changes can be given up: every save has failed, or one takes far
    /// too long.
    pub may_discard: bool,
    /// Somebody has asked to give the changes up.
    pub discards: bool,
    /// A save has begun to replace the file and cannot be stopped any more.
    pub publishing: bool,
    /// Every change that waits is in its file already, and only macOS has not
    /// confirmed that yet.
    pub written: bool,
    /// How many vaults wait with changes.
    pub vaults: usize,
    /// The names of the copies, if every vault that waits has one with all of
    /// its changes in it.
    pub copies: Vec<SharedString>,
    /// The file of one of the vaults has another password or key file by now.
    pub another_key: bool,
    /// How many entries with changes that are not saved wait for such a vault.
    /// Its new key brings none of them back.
    pub entries: usize,
}

/// What stands below the name of the vault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// One line: the save is running.
    Saving {
        /// It takes longer than any save should.
        slow: Option<SharedString>,
    },
    /// The save has failed.
    Failed {
        way: Way,
        /// A dimmed button keeps its place.
        can_press: bool,
        /// The other way, as a quiet button. It can always be pressed.
        second: Option<Way>,
        why: SharedString,
    },
    /// Whether the changes really are to go.
    Question {
        can_press: bool,
        warns: SharedString,
        /// Why nothing can be given up for the moment.
        not_now: Option<SharedString>,
    },
}

/// The one thing that can help.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    SaveAgain,
    /// Somebody has to choose, allow or copy something in the vault.
    Unlock,
}

impl Way {
    pub fn button(self) -> SharedString {
        match self {
            Self::SaveAgain => tr!("save.again"),
            Self::Unlock => tr!("save.unlock"),
        }
    }
}

impl Facts {
    /// What stands over the name of the vault.
    pub fn title(&self) -> SharedString {
        match self.stage() {
            Stage::Failed { .. } | Stage::Question { .. } if !self.written => {
                tr!("lock.waiting.not_saved_title")
            }
            _ => lock::title(false),
        }
    }

    pub fn stage(&self) -> Stage {
        if self.discards && self.may_discard {
            return Stage::Question {
                can_press: !self.publishing,
                warns: self.warns(),
                not_now: self.publishing.then(|| tr!("lock.waiting.publishing")),
            };
        }
        let Some(trouble) = self.trouble else {
            return Stage::Saving {
                slow: self.is_slow.then(|| tr!("lock.waiting.slow")),
            };
        };
        let way = if trouble.remedy().saving_again_helps() {
            Way::SaveAgain
        } else {
            Way::Unlock
        };
        Stage::Failed {
            way,
            can_press: way == Way::Unlock || !self.saving,
            second: (way == Way::SaveAgain).then_some(Way::Unlock),
            why: {
                let text = save::not_saved(trouble, true);
                let text = match self.copies.is_empty() {
                    true => text,
                    false => {
                        let vaults = self.vaults.max(1);
                        text.once_all_are_copied(trouble, vaults, self.another_key, self.entries)
                    }
                };
                text.under_the_news()
            },
        }
    }

    /// What goes with the changes.
    fn warns(&self) -> SharedString {
        let vaults = self.vaults.max(1);
        match self.copies.first() {
            Some(file) => tp!("lock.waiting.copied", vaults, file = file),
            None => tp!("lock.waiting.lost", vaults),
        }
    }

    /// Whether the quiet button that gives the changes up is there.
    pub fn offers_to_discard(&self) -> bool {
        self.may_discard && !self.discards
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, shown_in};

    fn failed(trouble: SaveTrouble) -> Facts {
        Facts {
            trouble: Some(trouble),
            may_discard: true,
            vaults: 1,
            ..Facts::default()
        }
    }

    /// Every save waits here for a moment. Nothing in it is worth a word more
    /// than that it runs.
    #[test]
    fn a_save_that_runs_has_one_line_and_no_button() {
        let facts = Facts {
            saving: true,
            vaults: 1,
            ..Facts::default()
        };
        assert_eq!(facts.stage(), Stage::Saving { slow: None });
        assert!(!facts.offers_to_discard());
        // One that hangs says so and can be left.
        let hangs = Facts {
            is_slow: true,
            may_discard: true,
            ..facts.clone()
        };
        assert!(matches!(hangs.stage(), Stage::Saving { slow: Some(_) }));
        assert!(hangs.offers_to_discard());
        // So can one that comes after a save that failed, and it isn't slow.
        let comes_after = Facts {
            may_discard: true,
            ..facts
        };
        assert_eq!(comes_after.stage(), Stage::Saving { slow: None });
        assert!(comes_after.offers_to_discard());
    }

    #[test]
    fn the_button_is_the_one_thing_that_can_help() {
        for (trouble, helps) in [
            (SaveTrouble::NoRoom, Way::SaveAgain),
            (SaveTrouble::NotAllowed, Way::SaveAgain),
            (SaveTrouble::BothChanged, Way::Unlock),
            (SaveTrouble::ChangedElsewhere, Way::Unlock),
            (SaveTrouble::CostQuestion, Way::Unlock),
        ] {
            let Stage::Failed { way, why, .. } = failed(trouble).stage() else {
                panic!("{trouble:?}");
            };
            assert_eq!(way, helps, "{trouble:?}");
            assert_eq!(why, save::not_saved(trouble, true).under_the_news());
        }
    }

    /// The changes are gone from the vault all the same, so it still asks. But it
    /// says where they are, if none of them is lost.
    #[test]
    fn the_question_names_the_copy() {
        let asks = |vaults, copies: &[&'static str]| Facts {
            discards: true,
            vaults,
            copies: copies.iter().copied().map(SharedString::from).collect(),
            ..failed(SaveTrouble::ChangedElsewhere)
        };
        let warns = |facts: Facts| match facts.stage() {
            Stage::Question {
                can_press: true,
                warns,
                ..
            } => warns,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            warns(asks(1, &["Bank 2026-12-28.kdbx"])),
            "The changes disappear from this vault forever. You saved them in the copy “Bank \
             2026-12-28.kdbx”."
        );
        assert_eq!(
            warns(asks(2, &["Bank.kdbx", "Verein.kdbx"])),
            "The changes disappear from 2 vaults forever. You saved them in your encrypted copies."
        );
        assert_eq!(warns(asks(2, &[])), tp!("lock.waiting.lost", 2));
        // And the screen before it no longer sends anybody back for a copy.
        let copied = Facts {
            discards: false,
            ..asks(1, &["Bank.kdbx"])
        };
        let why = |facts: Facts| match facts.stage() {
            Stage::Failed { why, .. } => why,
            other => panic!("{other:?}"),
        };
        assert!(why(copied.clone()).ends_with(
            "Your changes are in an encrypted copy. Discard the changes here, then unlock the \
             vault again."
        ));

        // Several vaults wait, and each has one of its own.
        let several = Facts {
            vaults: 2,
            ..copied.clone()
        };
        assert!(why(several.clone()).ends_with(
            "Your changes are in encrypted copies. Discard the changes here, then unlock the \
             vaults again."
        ));
        // The password that opened the vault does not open its file any more.
        let another_key = |facts: Facts| Facts {
            another_key: true,
            ..facts
        };
        let of_this_vault = Facts {
            trouble: Some(SaveTrouble::OtherKey),
            ..another_key(copied)
        };
        assert!(why(of_this_vault.clone()).ends_with(
            "Discard the changes here, then unlock the vault with the new password or key file."
        ));
        // Nor does the new one open an entry that waits for its editor.
        for (entries, waits, them) in [
            (1, "an entry", "the entry"),
            (2, "2 entries", "the entries"),
        ] {
            let why = why(Facts {
                entries,
                ..of_this_vault.clone()
            });
            let says = format!(
                "Your changes are in an encrypted copy. What is still unsaved in {waits} waiting \
                 here is not in there, and discarding loses it. First unlock with the old \
                 password or key file, save {them}, and then save another encrypted copy."
            );
            assert!(why.ends_with(&says), "{why}");
        }
        assert!(why(another_key(several)).ends_with(
            "Discard the changes here, then unlock the vaults again. Where the password or key \
             file was changed, use the new one."
        ));
    }

    /// That work can be lost is the news. A save that runs is none, and what is
    /// in its file already is not called unsaved, unless another vault waits
    /// beside it. The reason below does not say it a second time.
    #[test]
    fn the_title_says_what_is_not_saved_yet() {
        let saves = Facts {
            saving: true,
            vaults: 1,
            ..Facts::default()
        };
        for language in Language::ALL {
            shown_in::with(language, || {
                let [locked, not_saved] = [tr!("lock.title"), tr!("lock.waiting.not_saved_title")];
                assert_eq!(saves.title(), locked);
                for trouble in save::tests::ALL {
                    let written = trouble == SaveTrouble::Unconfirmed;
                    let failed = Facts {
                        written,
                        ..failed(trouble)
                    };
                    let asks = Facts {
                        discards: true,
                        ..failed.clone()
                    };
                    let tries = Facts {
                        saving: true,
                        ..failed.clone()
                    };
                    let title = if written { &locked } else { &not_saved };
                    for facts in [&failed, &asks, &tries] {
                        assert_eq!(facts.title(), *title, "{language:?} {trouble:?}");
                    }
                    let Stage::Failed { why, .. } = failed.stage() else {
                        panic!("{trouble:?}");
                    };
                    let again = tr!("save.not_saved", why = "");
                    assert!(!why.contains(again.trim()), "{language:?} {trouble:?}");
                }
                // The one that is written is spoken of, and another one waits.
                assert_eq!(failed(SaveTrouble::Unconfirmed).title(), not_saved);
            });
        }
    }

    /// Whatever the reason, and also while a try runs, which can take minutes
    /// on a share that is gone.
    #[test]
    fn there_is_always_a_way_to_the_vault() {
        for trouble in save::tests::ALL {
            for saving in [false, true] {
                let facts = Facts {
                    saving,
                    ..failed(trouble)
                };
                let Stage::Failed {
                    way,
                    can_press,
                    second,
                    ..
                } = facts.stage()
                else {
                    panic!("{trouble:?}");
                };
                let ways = [can_press.then_some(way), second];
                let unlocks = ways.iter().filter(|way| **way == Some(Way::Unlock));
                assert_eq!(unlocks.count(), 1, "{trouble:?}, saving: {saving}");
            }
        }
    }

    /// A try dims "Save again" and changes nothing else. Unlocking has nothing
    /// to do with it.
    #[test]
    fn a_try_only_dims_the_button_that_starts_one() {
        for (trouble, stays) in [
            (SaveTrouble::NoRoom, false),
            (SaveTrouble::BothChanged, true),
        ] {
            let still = failed(trouble);
            let tries = Facts {
                saving: true,
                ..still.clone()
            };
            let (Stage::Failed { why, .. }, Stage::Failed { why: before, .. }) =
                (tries.stage(), still.stage())
            else {
                panic!("{trouble:?}");
            };
            assert_eq!(why, before);
            assert!(
                matches!(tries.stage(), Stage::Failed { can_press, .. } if can_press == stays),
                "{trouble:?}"
            );
            assert!(tries.offers_to_discard());
        }
    }

    /// The question takes the place of the button, counts the vaults whose
    /// changes go, and cannot be answered while the file is being replaced.
    #[test]
    fn giving_the_changes_up_asks_first() {
        let asked = Facts {
            discards: true,
            ..failed(SaveTrouble::NoRoom)
        };
        assert!(!asked.offers_to_discard());
        let warning = |facts: &Facts| match facts.stage() {
            Stage::Question {
                can_press,
                warns,
                not_now,
            } => (can_press, warns, not_now),
            other => panic!("{other:?}"),
        };
        let (can_press, one, not_now) = warning(&asked);
        assert!(can_press && not_now.is_none());
        let several = Facts {
            vaults: 3,
            ..asked.clone()
        };
        let (_, three, _) = warning(&several);
        assert_ne!(one, three);
        assert!(three.contains('3'), "{three}");
        let publishes = Facts {
            publishing: true,
            ..asked.clone()
        };
        let (can_press, _, not_now) = warning(&publishes);
        assert!(!can_press && not_now.is_some());

        // A save that worked after all takes the question away.
        let saved = Facts {
            may_discard: false,
            trouble: None,
            ..asked
        };
        assert!(matches!(saved.stage(), Stage::Saving { .. }));
    }
}
