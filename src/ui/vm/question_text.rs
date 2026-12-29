//! What a person is asked about a field that was changed here and elsewhere.

use crate::keepass::{EntryField, FieldQuestion};
use crate::tr;
use crate::ui::vm::main::field_name;

pub fn question_text(question: &FieldQuestion) -> gpui::SharedString {
    match &question.field {
        EntryField::Title => tr!("editor.changed.title"),
        EntryField::Username => tr!("editor.changed.username"),
        EntryField::Password => tr!("editor.changed.password"),
        EntryField::Url => tr!("editor.changed.url"),
        EntryField::Notes => tr!("editor.changed.notes"),
        EntryField::OneTimeCode => tr!("editor.changed.one_time_code"),
        EntryField::Expires => tr!("editor.changed.expires"),
        EntryField::Folder => tr!("editor.changed.folder"),
        EntryField::Extra(key) if question.removed_here => {
            tr!("editor.changed.extra_removed_here", field = field_name(key))
        }
        EntryField::Extra(key) if question.theirs.is_none() => {
            tr!("editor.changed.extra_gone", field = field_name(key))
        }
        EntryField::Extra(key) => tr!("editor.changed.extra", field = field_name(key)),
    }
}
