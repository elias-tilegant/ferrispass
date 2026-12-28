//! What a window says about a save that did not reach the file.
//!
//! - What happened is one sentence, from the typed failure. No text of macOS
//!   or of a library is in it.
//! - "FerrisPass keeps trying" stands only where trying can help. Elsewhere
//!   stands what to do: a folder nobody may write to doesn't open by waiting.
//! - "Save again" is offered only where the same save can ever work.
//! - A file that is gone can be made again where its folder still is, but not by
//!   itself and not as the first thing to press: it may only have been moved.
//!   The sentence says both. Behind the lock there is no such button, and the
//!   way to it is to unlock the vault.
//! - Behind the lock nobody can look at an entry, delete one or choose between
//!   two, so where that is needed the screen says to unlock the vault first.
//! - That the changes are only in FerrisPass is said wherever they are.
//! - The status bar has room for a few words and a button, and nothing in it
//!   may be cut off. Everything else stands in the sheet the button opens.

use gpui::SharedString;

use crate::app::NotWritten;
use crate::keepass::SaveTrouble;
use crate::tr;

/// The sentences about a failed save, for a window to place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotSaved {
    /// What happened, in a few words.
    pub in_short: SharedString,
    /// That it is not saved, for a line without room for what happened.
    pub shortest: SharedString,
    /// What happened, without a word about the save.
    pub why: SharedString,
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

    /// The same under a title that says already that it is not saved.
    pub fn under_the_news(&self) -> SharedString {
        let sentences = [Some(&self.why), self.still_here.as_ref(), Some(&self.next)];
        let sentences: Vec<&str> = sentences.into_iter().flatten().map(|it| &**it).collect();
        sentences.join(" ").into()
    }
}

/// `locked` says that the vault waits behind the lock.
pub fn not_saved(trouble: SaveTrouble, locked: bool) -> NotSaved {
    let (why, next) = match trouble {
        SaveTrouble::Unconfirmed => {
            return NotSaved {
                in_short: in_short(trouble),
                shortest: in_short(trouble),
                why: tr!("save.unconfirmed"),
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
        SaveTrouble::BothChanged => (tr!("save.why.both_changed"), tr!("save.next.decide")),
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
        SaveTrouble::TooMuch => (tr!("save.why.too_much"), tr!("save.next.too_much")),
        SaveTrouble::FileTooMuch => (
            tr!("save.why.file_too_much"),
            tr!("save.next.file_too_much"),
        ),
        SaveTrouble::FileTooDeep => (
            tr!("save.why.file_too_deep"),
            tr!("save.next.file_too_deep"),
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
        SaveTrouble::BothChanged => tr!("save.next.unlock_to_decide"),
        SaveTrouble::CostQuestion => tr!("save.next.unlock_to_allow"),
        _ => tr!("save.next.unlock_to_see"),
    };
    NotSaved {
        in_short: in_short(trouble),
        shortest: tr!("main.sync.not_saved"),
        said: tr!("save.not_saved", why = &why),
        why,
        still_here: Some(tr!("save.still_here")),
        next,
    }
}

fn in_short(trouble: SaveTrouble) -> SharedString {
    let why = match trouble {
        SaveTrouble::Unconfirmed => return tr!("save.short.unconfirmed"),
        SaveTrouble::NoRoom => tr!("save.short.no_room"),
        SaveTrouble::InUse => tr!("save.short.in_use"),
        SaveTrouble::Other => tr!("save.short.not_written"),
        SaveTrouble::NotAllowed => tr!("save.short.not_allowed"),
        SaveTrouble::Missing => tr!("save.short.missing"),
        SaveTrouble::ChangedElsewhere => tr!("save.short.changed_elsewhere"),
        SaveTrouble::JustChanged => tr!("save.short.just_changed"),
        SaveTrouble::BothChanged => tr!("save.short.both_changed"),
        SaveTrouble::OtherKey => tr!("save.short.other_key"),
        SaveTrouble::NoVault => tr!("save.short.no_vault"),
        SaveTrouble::CostQuestion => tr!("save.short.cost_question"),
        SaveTrouble::TooLarge => tr!("save.short.too_large"),
        SaveTrouble::TooMuch => tr!("save.short.too_much"),
        SaveTrouble::FileTooLarge => tr!("save.short.file_too_large"),
        SaveTrouble::FileTooMuch => tr!("save.short.file_too_much"),
        SaveTrouble::FileTooDeep => tr!("save.short.file_too_deep"),
        SaveTrouble::FileTooCostly => tr!("save.short.file_too_costly"),
        SaveTrouble::SecondName => tr!("save.short.second_name"),
        SaveTrouble::OldFormat => tr!("save.short.old_format"),
    };
    tr!("save.in_short", why = why)
}

/// The button next to the reason in the status bar. Behind the lock there is
/// none: the screen above the bar says all of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InTheBar {
    /// Opens the sheet with the rest.
    WhatToDo,
    /// Leads to the question about two versions, which is the sheet for that.
    Choose,
}

impl InTheBar {
    pub fn of(trouble: SaveTrouble) -> Self {
        match trouble {
            SaveTrouble::BothChanged => Self::Choose,
            _ => Self::WhatToDo,
        }
    }

    pub fn label(self) -> SharedString {
        match self {
            Self::WhatToDo => tr!("save.what_to_do"),
            Self::Choose => tr!("save.choose"),
        }
    }
}

/// The button of the sheet that does something about it, if FerrisPass can.
/// Either way it is a save: with two versions of the same thing, that finds
/// the question again and brings it up.
pub fn action(trouble: SaveTrouble) -> Option<SharedString> {
    match trouble {
        SaveTrouble::BothChanged => Some(tr!("save.choose")),
        _ if trouble.remedy().saving_again_helps() => Some(tr!("save.again")),
        _ => None,
    }
}

/// Everything there is to say about a failed save over the open vault, in the
/// order in which it is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sheet {
    pub title: SharedString,
    pub sentences: Vec<SharedString>,
    /// The error in its own words, where FerrisPass has no better name for it.
    pub exactly: Option<SharedString>,
    pub action: Option<SharedString>,
    /// The button that makes the file again in its old place.
    pub create_again: Option<SharedString>,
}

pub fn sheet(why: &NotWritten) -> Sheet {
    let text = not_saved(why.trouble, false);
    let creates_it = why.the_file_can_be_made_again();
    let next = match creates_it {
        true => tr!("save.next.only_the_file"),
        false => text.next,
    };
    Sheet {
        title: text.in_short,
        sentences: [Some(text.why), text.still_here, Some(next)]
            .into_iter()
            .flatten()
            .collect(),
        exactly: (why.exactly()).map(|error| tr!("save.exactly", error = error)),
        action: action(why.trouble),
        create_again: creates_it.then(|| tr!("save.create_again")),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::i18n::{Language, shown_in};
    use crate::keepass::Remedy;

    pub(crate) const ALL: [SaveTrouble; 20] = [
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
        SaveTrouble::TooMuch,
        SaveTrouble::FileTooLarge,
        SaveTrouble::FileTooMuch,
        SaveTrouble::FileTooDeep,
        SaveTrouble::FileTooCostly,
        SaveTrouble::SecondName,
        SaveTrouble::OldFormat,
    ];

    /// The words of the system are English. They stand there only where
    /// FerrisPass has none of its own.
    #[test]
    fn the_exact_error_is_quoted_where_nothing_else_names_it() {
        for trouble in ALL {
            let sheet = sheet(&NotWritten::new(trouble, "os error 5"));
            let quotes = sheet.exactly.is_some_and(|it| it.contains("os error 5"));
            assert_eq!(quotes, trouble == SaveTrouble::Other, "{trouble:?}");
        }
    }

    /// Only where a look at the folder has said so, and never as the button for
    /// Return. The sentence says first what to do with a file that was moved,
    /// and names no disk: that one is there.
    #[test]
    fn a_file_that_is_gone_can_be_made_again_where_its_folder_is() {
        for trouble in ALL {
            assert_eq!(sheet(&trouble.into()).create_again, None, "{trouble:?}");
        }
        let nowhere = sheet(&SaveTrouble::Missing.into());
        let here = sheet(&NotWritten::only_the_file_is_missing());
        assert_eq!(here.create_again, Some("Create it again".into()));
        assert_eq!(here.action, nowhere.action);
        let next = |sheet: &Sheet| sheet.sentences.last().cloned().expect("a sentence");
        assert_eq!(next(&nowhere), tr!("save.next.missing"));
        let next = next(&here);
        assert!(!next.contains("disk"), "{next}");
        let at = |words: &str| {
            next.find(words)
                .unwrap_or_else(|| panic!("{words}: {next}"))
        };
        assert!(at("quit") < at("moved") && at("save again") < at("create it again"));
        assert_eq!(here.sentences[..2], nowhere.sentences[..2]);
    }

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
                tr!("save.next.decide"),
                tr!("save.next.other_key"),
                tr!("save.next.cost_question"),
                tr!("save.next.too_large"),
                tr!("save.next.too_much"),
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

    /// Nothing asks by itself, so the sentence names the page as the sidebar
    /// does.
    #[test]
    fn what_was_changed_twice_waits_on_a_page() {
        for language in Language::ALL {
            shown_in::with(language, || {
                let page = tr!("differences.name");
                for (trouble, locked) in ALL.iter().flat_map(|it| [(*it, false), (*it, true)]) {
                    let names_it = not_saved(trouble, locked).next.contains(&*page);
                    assert_eq!(names_it, trouble == SaveTrouble::BothChanged, "{trouble:?}");
                }
                assert!(tr!("save.sync_waits").contains(&*page), "{language:?}");
            });
        }
        let next = |locked| not_saved(SaveTrouble::BothChanged, locked).next;
        assert_eq!(next(false), "Decide under “Differences” what stays.");
        assert!(next(true).starts_with("Unlock the vault"));
    }

    /// The advice sends people to a button of the lock screen by its name.
    #[test]
    fn the_button_on_the_lock_screen_is_called_what_the_advice_calls_it() {
        for language in Language::ALL {
            shown_in::with(language, || {
                let button = tr!("lock.waiting.discard_now");
                let opens = tr!("lock.waiting.discard");
                assert!(opens.starts_with(&*button), "{language:?}: {opens}");
                for trouble in [SaveTrouble::ChangedElsewhere, SaveTrouble::OtherKey] {
                    let advice = not_saved(trouble, false).next;
                    assert!(advice.contains(&*button), "{language:?}: {advice}");
                }
            });
        }
    }

    #[test]
    fn every_failure_says_what_happened_and_where_the_changes_are() {
        assert_eq!(
            not_saved(SaveTrouble::NoRoom, false).in_full(),
            "Not saved. The disk is full. FerrisPass still has your changes. Free up some space, \
             and FerrisPass will save automatically."
        );
        assert_eq!(
            not_saved(SaveTrouble::TooLarge, false).said,
            "Not saved. The vault has grown larger than 250 MB."
        );
        assert_eq!(
            not_saved(SaveTrouble::FileTooLarge, false).in_full(),
            "Not saved. The file is now larger than 250 MB. FerrisPass still has your changes. \
             Make it smaller in the app that changed it, then save again."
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
