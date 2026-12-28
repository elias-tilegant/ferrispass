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
//! - Nobody has to write a password down. Where no save can work, the way out
//!   is an encrypted copy of the vault, and it is the button for Return. Where
//!   one still may, the copy stands apart, as something to have.
//! - A copy is no save. It changes what to do next and nothing else. What is
//!   typed into an entry and not saved there is not in it, and wherever the copy
//!   is named over the open vault, that is said too.
//! - If the file has another password by now or is another vault, an entry with
//!   changes that are not saved does not come back after the changes were
//!   discarded. So the entry is saved first and a new copy after it, and only
//!   then anything is discarded.
//! - Behind the lock nobody can copy the vault, delete an entry or choose
//!   between two, so where that is needed the screen says to unlock the vault
//!   first.
//! - That the changes are only in FerrisPass is said wherever they are.
//! - The status bar has room for a few words and a button, and nothing in it
//!   may be cut off. Everything else stands in the sheet the button opens.

use gpui::SharedString;

use crate::app::{NotWritten, SavedCopy};
use crate::keepass::SaveTrouble;
use crate::ui::vm::panel::display_untrusted;
use crate::{tp, tr};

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
    /// What is not in the copy that has them.
    pub left_out: Option<SharedString>,
    /// What FerrisPass does, or what the person can do.
    pub next: SharedString,
}

impl NotSaved {
    /// All of it, for a place with room for it.
    pub fn in_full(&self) -> SharedString {
        self.after(&self.said)
    }

    /// The same once all of the changes are in an encrypted copy, too. Where a
    /// save may still work that changes nothing. `an_entry_is_unsaved`: it has
    /// changes the vault does not have. With `an_entry_goes`, a discard loses
    /// them.
    pub fn once_copied(
        mut self,
        trouble: SaveTrouble,
        an_entry_is_unsaved: bool,
        an_entry_goes: bool,
    ) -> Self {
        if only_a_copy_helps(trouble) {
            self.still_here = Some(tp!("save.copy.have_it", 1));
            self.left_out = an_entry_is_unsaved.then(|| tr!("save.copy.without_the_form"));
            self.next = after_the_copy(trouble, an_entry_goes);
        }
        self
    }

    /// The same behind the lock, before there is a copy. A discard there loses
    /// `entries` that wait as well.
    pub fn with_entries_that_go(mut self, trouble: SaveTrouble, entries: usize) -> Self {
        if only_a_copy_helps(trouble) && entries > 0 {
            let entry = tp!("save.next.discarding_takes_the_entry", entries);
            self.next = format!("{} {entry}", self.next).into();
        }
        self
    }

    /// The same behind the lock, where `vaults` wait and each has its copy. One
    /// of them may have `another_key` in its file by now, and a discard may lose
    /// `entries` that wait as well.
    pub fn once_all_are_copied(
        mut self,
        trouble: SaveTrouble,
        vaults: usize,
        another_key: bool,
        entries: usize,
    ) -> Self {
        if only_a_copy_helps(trouble) {
            self.still_here = Some(tp!("save.copy.have_it", vaults));
            self.next = match another_key {
                _ if entries > 0 && vaults > 1 => {
                    tp!("save.next.unlock_one_to_save_the_entry", entries)
                }
                _ if entries > 0 => tp!("save.next.unlock_to_save_the_entry", entries),
                true => tp!("save.next.discard_copied_other_key", vaults),
                false => tp!("save.next.discard_copied", vaults),
            };
        }
        self
    }

    /// The same under a title that says already that it is not saved.
    pub fn under_the_news(&self) -> SharedString {
        self.after(&self.why)
    }

    fn after(&self, first: &SharedString) -> SharedString {
        let sentences = [
            Some(first),
            self.still_here.as_ref(),
            self.left_out.as_ref(),
            Some(&self.next),
        ];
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
                left_out: None,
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
        _ if only_a_copy_helps(trouble) => tr!("save.next.unlock_to_copy"),
        _ => tr!("save.next.unlock_to_see"),
    };
    NotSaved {
        in_short: in_short(trouble),
        shortest: tr!("main.sync.not_saved"),
        said: tr!("save.not_saved", why = &why),
        why,
        still_here: Some(tr!("save.still_here")),
        left_out: None,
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

/// Whether nothing in the vault or in its file can make the save work, so that
/// the changes can only leave FerrisPass in a copy.
pub fn only_a_copy_helps(trouble: SaveTrouble) -> bool {
    match trouble {
        SaveTrouble::ChangedElsewhere | SaveTrouble::OtherKey => true,
        SaveTrouble::NoRoom
        | SaveTrouble::InUse
        | SaveTrouble::Unconfirmed
        | SaveTrouble::Other
        | SaveTrouble::NotAllowed
        | SaveTrouble::Missing
        | SaveTrouble::JustChanged
        | SaveTrouble::BothChanged
        | SaveTrouble::NoVault
        | SaveTrouble::CostQuestion
        | SaveTrouble::TooLarge
        | SaveTrouble::TooMuch
        | SaveTrouble::FileTooLarge
        | SaveTrouble::FileTooMuch
        | SaveTrouble::FileTooDeep
        | SaveTrouble::FileTooCostly
        | SaveTrouble::SecondName
        | SaveTrouble::OldFormat => false,
    }
}

/// Whether the way out is not another save but somewhere else: the question
/// about two versions, or the sheet with the encrypted copy.
pub fn leads_on(trouble: SaveTrouble) -> bool {
    InTheBar::of(trouble) == InTheBar::Choose || only_a_copy_helps(trouble)
}

/// Whether the sheet offers a copy. There is none of a vault that FerrisPass
/// could not open again or cannot write, none where the file has everything
/// already, and with two versions of the same thing somebody only has to choose.
fn offers_a_copy(trouble: SaveTrouble) -> bool {
    !matches!(
        trouble,
        SaveTrouble::Unconfirmed
            | SaveTrouble::BothChanged
            | SaveTrouble::TooLarge
            | SaveTrouble::TooMuch
            | SaveTrouble::OldFormat
    )
}

/// `an_entry_goes`: it has changes that are not saved, and a discard loses them.
fn after_the_copy(trouble: SaveTrouble, an_entry_goes: bool) -> SharedString {
    match trouble {
        _ if an_entry_goes => tr!("save.next.save_the_entry_first"),
        SaveTrouble::OtherKey => tr!("save.next.copied_other_key"),
        _ => tr!("save.next.copied"),
    }
}

/// What opens a copy of a vault that is not saved because of `trouble`. It has
/// the key the vault was opened with.
fn opens(trouble: SaveTrouble) -> SharedString {
    match trouble {
        SaveTrouble::OtherKey => tr!("save.copy.opens_as_before"),
        _ => tr!("save.copy.opens_like_this"),
    }
}

/// What stands in the panel of macOS that asks for its place.
pub fn over_the_name_of_a_copy(trouble: SaveTrouble) -> SharedString {
    tr!("save.copy.message", opens = opens(trouble))
}

/// Where the copy at `place` went, for whoever has just asked for it. `folder`
/// is the end of that sentence.
pub fn the_copy_is(copy: &SavedCopy) -> SharedString {
    let file = copy.place.file_name().unwrap_or_default();
    let file = display_untrusted(&file.to_string_lossy());
    tr!("save.copy.saved", file = file, place = copy.folder)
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
    /// What came of the last copy somebody asked for in this sheet, if it is
    /// not there.
    pub copy_failed: Option<SharedString>,
    pub action: Option<SharedString>,
    /// The button that makes the file again in its old place.
    pub create_again: Option<SharedString>,
    /// The button for an encrypted copy of the vault.
    pub copy: Option<CopyButton>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyButton {
    /// The one thing to do, so Return does it.
    IsTheWay,
    /// It stands in the row of the others, and Return does not press it: the
    /// copy is there.
    WasTheWay,
    /// It stands by itself, away from the button that may solve it.
    Besides,
}

/// What the sheet has to know about a copy of the vault.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AboutTheCopy {
    pub saved: Option<SavedCopy>,
    /// Why the last one is not there.
    pub failed: Option<SharedString>,
    /// Something is typed into the open entry that the vault does not have.
    pub something_is_typed: bool,
    /// An entry with such changes waits for its editor, as after a lock.
    pub an_entry_waits: bool,
}

pub fn sheet(why: &NotWritten, copy: &AboutTheCopy) -> Sheet {
    let text = not_saved(why.trouble, false);
    let creates_it = why.the_file_can_be_made_again();
    let only_a_copy = only_a_copy_helps(why.trouble);
    let offers_a_copy = offers_a_copy(why.trouble);
    let saved = copy.saved.as_ref().filter(|_| offers_a_copy);
    let has_all = saved.is_some_and(|copy| copy.is_current);
    let an_entry_is_unsaved = copy.something_is_typed || copy.an_entry_waits;
    let next = match creates_it {
        true => tr!("save.next.only_the_file"),
        false if only_a_copy && has_all => {
            let goes = an_entry_is_unsaved && why.a_discard_takes_the_entry();
            after_the_copy(why.trouble, goes)
        }
        false => text.next,
    };
    // Whatever is typed there, no copy has it.
    let leaves_out = an_entry_is_unsaved && (saved.is_some() || only_a_copy);
    let sentences = [
        Some(text.why),
        text.still_here,
        saved.map(|copy| about_the_copy(copy, why.trouble)),
        leaves_out.then(|| tr!("save.copy.without_the_form")),
        Some(next),
    ];
    Sheet {
        title: text.in_short,
        sentences: sentences.into_iter().flatten().collect(),
        exactly: (why.exactly()).map(|error| tr!("save.exactly", error = error)),
        copy_failed: copy.failed.clone().filter(|_| offers_a_copy),
        action: action(why.trouble),
        create_again: creates_it.then(|| tr!("save.create_again")),
        copy: offers_a_copy.then_some(match (only_a_copy, has_all) {
            (true, false) => CopyButton::IsTheWay,
            (true, true) => CopyButton::WasTheWay,
            (false, _) => CopyButton::Besides,
        }),
    }
}

/// Where the copy is, what opens it, and what it is good for.
fn about_the_copy(copy: &SavedCopy, trouble: SaveTrouble) -> SharedString {
    let so = if !copy.is_current {
        Some(tr!("save.copy.changed_since"))
    } else if only_a_copy_helps(trouble) {
        // The next sentence says what to do with it.
        None
    } else {
        Some(tr!("save.copy.if_needed"))
    };
    let sentences = [Some(the_copy_is(copy)), Some(opens(trouble)), so];
    let sentences: Vec<SharedString> = sentences.into_iter().flatten().collect();
    sentences.join(" ").into()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::i18n::{Language, shown_in};
    use crate::keepass::Remedy;
    use crate::keepass::merge::ApplyError;
    use crate::ui::vm::main::Unsaved;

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

    /// The sheet before anybody has asked for a copy.
    fn sheet_of(why: &NotWritten) -> Sheet {
        sheet(why, &AboutTheCopy::default())
    }

    /// The words of the system are English. They stand there only where
    /// FerrisPass has none of its own.
    #[test]
    fn the_exact_error_is_quoted_where_nothing_else_names_it() {
        for trouble in ALL {
            let sheet = sheet_of(&NotWritten::new(trouble, "os error 5"));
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
            assert_eq!(sheet_of(&trouble.into()).create_again, None, "{trouble:?}");
        }
        let nowhere = sheet_of(&SaveTrouble::Missing.into());
        let here = sheet_of(&NotWritten::only_the_file_is_missing());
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

    /// Copying the vault, deleting an entry and choosing between two versions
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
                    let text = not_saved(trouble, false);
                    let copied = text.clone().once_copied(trouble, false, false);
                    for advice in [text.next, copied.next] {
                        assert!(advice.contains(&*button), "{language:?}: {advice}");
                    }
                }
            });
        }
    }

    /// Nobody writes down what they have changed, least of all a password.
    /// Where no save can work, the copy is named instead, and the sheet has the
    /// button for it.
    #[test]
    fn nobody_is_asked_to_write_anything_down() {
        for language in Language::ALL {
            shown_in::with(language, || {
                let copy = match language {
                    Language::English => "encrypted copy",
                    Language::German => "verschlüsselten Kopie",
                };
                for (trouble, locked) in ALL.iter().flat_map(|it| [(*it, false), (*it, true)]) {
                    let text = not_saved(trouble, locked);
                    let copied = match locked {
                        true => text.clone().once_all_are_copied(trouble, 1, false, 0),
                        false => text.clone().once_copied(trouble, false, false),
                    };
                    let copied = copied.in_full();
                    let said = text.in_full();
                    for said in [&said, &copied] {
                        let small = said.to_lowercase();
                        for word in [
                            "note what",
                            "write down",
                            "notier",
                            "schreib dir",
                            "merk dir",
                        ] {
                            assert!(!small.contains(word), "{language:?} {word}: {said}");
                        }
                    }
                    assert_eq!(said.contains(copy), only_a_copy_helps(trouble), "{said}");
                    assert_eq!(said != copied, only_a_copy_helps(trouble), "{copied}");
                }
            });
        }
    }

    /// Everywhere but where the copy could not be opened or is not needed. It
    /// is for Return only where there is nothing else to press for it.
    #[test]
    fn the_sheet_has_a_copy_where_changes_can_be_lost() {
        for trouble in ALL {
            let sheet = sheet_of(&trouble.into());
            let expected = match trouble {
                SaveTrouble::Unconfirmed
                | SaveTrouble::BothChanged
                | SaveTrouble::TooLarge
                | SaveTrouble::TooMuch
                | SaveTrouble::OldFormat => None,
                SaveTrouble::ChangedElsewhere | SaveTrouble::OtherKey => Some(CopyButton::IsTheWay),
                _ => Some(CopyButton::Besides),
            };
            assert_eq!(sheet.copy, expected, "{trouble:?}");
            let for_return = [
                sheet.action.is_some(),
                sheet.copy == Some(CopyButton::IsTheWay),
            ];
            assert_ne!(for_return, [true, true], "{trouble:?}");
        }
    }

    fn there(is_current: bool) -> AboutTheCopy {
        AboutTheCopy {
            saved: Some(SavedCopy {
                place: "/Users/anna/Documents/Haushalt 2026-12-28.kdbx".into(),
                folder: "im Ordner „Dokumente“".into(),
                is_current,
            }),
            ..AboutTheCopy::default()
        }
    }

    /// Where the copy is, what opens it and what comes next. The vault is as
    /// little saved as before, and the title still says so.
    #[test]
    fn the_sheet_says_where_the_copy_is_and_what_to_do_with_it() {
        shown_in::with(Language::German, || {
            let why = NotWritten::from(SaveTrouble::ChangedElsewhere);
            let sheet = |copy: &AboutTheCopy| super::sheet(&why, copy);
            let is_there = "Die Kopie „Haushalt 2026-12-28.kdbx“ liegt im Ordner „Dokumente“. Du \
                            entsperrst sie wie diesen Tresor.";
            let has_all = sheet(&there(true));
            assert_eq!(has_all.title, sheet(&AboutTheCopy::default()).title);
            assert_eq!(has_all.copy, Some(CopyButton::WasTheWay));
            assert_eq!(
                has_all.sentences[1..],
                [
                    "FerrisPass hat deine Änderungen noch.",
                    is_there,
                    "Sperr jetzt den Tresor, wähl auf dem Sperrbildschirm „Änderungen verwerfen“ \
                     und entsperre ihn neu. Trag dann aus der Kopie nach, was im Tresor fehlt.",
                ]
            );
            // Something was changed since, so the next copy is the way again.
            let lacks_some = sheet(&there(false));
            assert_eq!(lacks_some.copy, Some(CopyButton::IsTheWay));
            assert_eq!(
                lacks_some.sentences[2],
                format!(
                    "{is_there} Danach hast du noch etwas geändert, und das ist nicht in der Kopie."
                )
            );
            assert_eq!(
                lacks_some.sentences.last(),
                sheet(&AboutTheCopy::default()).sentences.last()
            );
            // The key of the copy is not the one the file has by now.
            let other_key = super::sheet(&SaveTrouble::OtherKey.into(), &there(true));
            assert!(other_key.sentences[2].contains("noch mit dem alten Passwort"));
            assert!(other_key.sentences[3].contains("mit dem neuen Passwort"));
            // Where a save may still work, the advice stays.
            let no_room = super::sheet(&SaveTrouble::NoRoom.into(), &there(true));
            assert_eq!(no_room.copy, Some(CopyButton::Besides));
            assert_eq!(no_room.sentences.last(), Some(&tr!("save.next.no_room")));
            assert!(no_room.sentences[2].ends_with("nicht mehr sichern lässt."));
        });
    }

    /// The panel says before the copy is made what the sheet says after it. With
    /// another password in the vault's file, the one that opens the vault next is
    /// not the one that opens the copy.
    #[test]
    fn the_panel_and_the_sheet_name_the_same_key() {
        for language in Language::ALL {
            shown_in::with(language, || {
                for trouble in ALL.into_iter().filter(|it| offers_a_copy(*it)) {
                    let panel = over_the_name_of_a_copy(trouble);
                    let sheet = super::sheet(&trouble.into(), &there(true));
                    let opens = opens(trouble);
                    assert!(panel.ends_with(&*opens), "{trouble:?}: {panel}");
                    assert!(sheet.sentences[2].contains(&*opens), "{trouble:?}");
                }
            });
        }
        assert_eq!(
            over_the_name_of_a_copy(SaveTrouble::OtherKey),
            "The copy is encrypted. You still unlock it with the old password or key file."
        );
        assert_eq!(
            over_the_name_of_a_copy(SaveTrouble::NoRoom),
            "The copy is encrypted. You unlock it like this vault."
        );
    }

    /// The vault does not have what somebody has typed into an entry, so no copy
    /// has it. It is all the same whether the entry is open or waits.
    #[test]
    fn the_sheet_says_what_does_not_go_into_the_copy() {
        let left_out = tr!("save.copy.without_the_form");
        let says = |trouble: SaveTrouble, copy: AboutTheCopy| {
            let sentences = sheet(&trouble.into(), &copy).sentences;
            sentences.contains(&left_out)
        };
        let none = AboutTheCopy::default;
        assert!(!says(SaveTrouble::ChangedElsewhere, none()));
        for (typed, waits) in [(true, false), (false, true), (true, true)] {
            let unsaved = |copy: AboutTheCopy| AboutTheCopy {
                something_is_typed: typed,
                an_entry_waits: waits,
                ..copy
            };
            assert!(says(SaveTrouble::ChangedElsewhere, unsaved(none())));
            assert!(says(SaveTrouble::NoRoom, unsaved(there(true))));
            // Nobody has asked for a copy there.
            assert!(!says(SaveTrouble::NoRoom, unsaved(none())));
        }
    }

    /// An entry that waits is not open, and nobody is editing it. The words have
    /// to be true of it as well, so they name neither.
    #[test]
    fn the_words_are_true_of_an_entry_that_waits() {
        let waits = AboutTheCopy {
            an_entry_waits: true,
            ..there(true)
        };
        let says = |language| {
            shown_in::with(language, || {
                let sheet = sheet(&SaveTrouble::OtherKey.into(), &waits);
                sheet.sentences[3..].join(" ")
            })
        };
        assert_eq!(
            says(Language::English),
            "What you typed into an entry and haven\u{2019}t saved there doesn\u{2019}t go into the \
             copy. First save what you typed, and then another encrypted copy. Only after that lock \
             the vault and discard the changes there, or it is lost."
        );
        assert_eq!(
            says(Language::German),
            "Was du in einen Eintrag getippt und dort noch nicht gesichert hast, kommt nicht in \
             die Kopie. Sichere zuerst, was du getippt hast, und dann noch eine verschlüsselte \
             Kopie. Sperr den Tresor und verwirf die Änderungen erst danach, sonst ist es verloren."
        );
    }

    /// Only where the file has another key by now or is another vault, and only if
    /// there is such an entry, open or not. Everywhere else it comes back by
    /// itself.
    #[test]
    fn the_entry_comes_first_where_discarding_would_lose_it() {
        for language in Language::ALL {
            shown_in::with(language, || {
                let entry_first = tr!("save.next.save_the_entry_first");
                let another_vault = NotWritten::not_merged(&ApplyError::DifferentRoots);
                let whys = ALL.map(NotWritten::from).into_iter();
                for (why, [typed, waits]) in whys.chain([another_vault.clone()]).flat_map(|why| {
                    let entry = [[false, false], [true, false], [false, true], [true, true]];
                    entry.map(|entry| (why.clone(), entry))
                }) {
                    let trouble = why.trouble;
                    let goes = trouble == SaveTrouble::OtherKey || why == another_vault;
                    let copy = AboutTheCopy {
                        something_is_typed: typed,
                        an_entry_waits: waits,
                        ..there(true)
                    };
                    let is_first = goes && (typed || waits);
                    let sheet = sheet(&why, &copy);
                    let next = sheet.sentences.last();
                    assert_eq!(next == Some(&entry_first), is_first, "{why:?}");
                    let on_the_page = Unsaved {
                        trouble,
                        trying: false,
                        can_make_the_file_again: false,
                        copied: true,
                        something_is_typed: typed,
                        an_entry_waits: waits,
                        a_discard_takes_the_entry: why.a_discard_takes_the_entry(),
                    };
                    let says = on_the_page.in_full();
                    assert_eq!(says.ends_with(&*entry_first), is_first, "{why:?}");
                    let is_left_out = only_a_copy_helps(trouble) && (typed || waits);
                    let left_out = tr!("save.copy.without_the_form");
                    assert_eq!(says.contains(&*left_out), is_left_out, "{why:?}");
                }
                // Without a copy the way begins with one.
                let typed = AboutTheCopy {
                    something_is_typed: true,
                    ..AboutTheCopy::default()
                };
                let sheet = sheet(&SaveTrouble::OtherKey.into(), &typed);
                assert_eq!(sheet.sentences.last(), Some(&tr!("save.next.other_key")));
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
