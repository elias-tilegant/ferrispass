//! Domain errors turned into sentences a user can act on.
//!
//! The `thiserror` `Display` strings stay in the lowercase, no-period style
//! the CLI prints them in. The UI needs whole sentences and its own
//! vocabulary, and it needs both to be identical wherever the same failure
//! surfaces, so the mapping lives here rather than at each call site.
//!
//! Why a vault would not open is `app::unlock::failure`, and the words for
//! it are the lock screen's, in `ui::vm::lock`.

use crate::keepass::MutationError;
use crate::tr;

/// Why the vault did not do what somebody wanted.
pub fn mutation_message(error: &MutationError) -> String {
    let words = match error {
        MutationError::GroupNotFound => tr!("refused.no_folder"),
        MutationError::EntryNotFound => tr!("refused.no_entry"),
        MutationError::RecycleBinUnavailable => tr!("refused.no_trash"),
        MutationError::GroupNameEmpty => tr!("refused.folder_without_a_name"),
        MutationError::CannotDeleteRoot => tr!("refused.top_level.delete"),
        MutationError::CannotMoveRoot => tr!("refused.top_level.move"),
        MutationError::CannotDeleteRecycleBin => tr!("refused.trash.delete"),
        MutationError::CannotMoveRecycleBin => tr!("refused.trash.move"),
        MutationError::WouldCreateCycle => tr!("refused.into_itself"),
        MutationError::EntryInRecycleBin => tr!("main.action.restore_first"),
        MutationError::GroupInRecycleBin => tr!("refused.folder_in_trash"),
        MutationError::GroupNotInRecycleBin => tr!("main.folder.not_in_trash"),
        MutationError::BuiltInFieldName(field) => tr!("editor.field_name.built_in", field = field),
        MutationError::GroupTooDeep => tr!("refused.too_deep"),
        MutationError::GroupTooDeepForRecycleBin => tr!("refused.too_deep_for_the_trash"),
        MutationError::FilesTooLarge => tr!("editor.files_too_large"),
        MutationError::TooMuchToEdit => tr!("editor.too_much"),
        MutationError::FieldNameTwice => tr!("refused.same_name_twice"),
    };
    words.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, shown_in};

    /// Every message is a sentence in the language of the window. None of
    /// them has a word of KeePass in it: a group is a folder, and the Recycle
    /// Bin is the trash.
    #[test]
    fn every_mutation_message_is_a_sentence_in_the_words_of_the_window() {
        for error in [
            MutationError::GroupNotFound,
            MutationError::EntryNotFound,
            MutationError::RecycleBinUnavailable,
            MutationError::GroupNameEmpty,
            MutationError::CannotDeleteRoot,
            MutationError::CannotDeleteRecycleBin,
            MutationError::CannotMoveRoot,
            MutationError::CannotMoveRecycleBin,
            MutationError::WouldCreateCycle,
            MutationError::EntryInRecycleBin,
            MutationError::GroupInRecycleBin,
            MutationError::GroupNotInRecycleBin,
            MutationError::BuiltInFieldName("Password"),
            MutationError::FieldNameTwice,
            MutationError::GroupTooDeep,
            MutationError::GroupTooDeepForRecycleBin,
            MutationError::FilesTooLarge,
            MutationError::TooMuchToEdit,
        ] {
            let [english, german] = [Language::English, Language::German]
                .map(|language| shown_in::with(language, || mutation_message(&error)));
            assert_ne!(english, german, "{error:?} has one language");
            for message in [english, german] {
                assert!(message.ends_with('.'), "{error:?} is not a sentence");
                assert!(
                    message.starts_with(|c: char| c.is_uppercase()),
                    "{error:?} does not start a sentence"
                );
                for word in ["Recycle Bin", "roup", "Gruppe", "database", "oot"] {
                    assert!(!message.contains(word), "{error:?} says {word:?}");
                }
            }
        }
    }
}
