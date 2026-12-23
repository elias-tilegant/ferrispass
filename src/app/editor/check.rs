//! What the editor says about the values in it: which are wrong, which have a
//! consequence, and what signing in still needs.
//!
//! Only what was changed in this edit is judged. An odd value from an old file
//! never stops saving something else.

use super::{EditKind, EditSession, FormField};
use crate::keepass::{EntryDraft, EntryField, OneTimeKey, check_one_time_key};
use crate::launch::sap::{
    KEY_CLIENT, KEY_HOST, KEY_INSTANCE, KEY_LANG, KEY_USER, fits_launch_file,
};
use crate::tr;

#[cfg(test)]
mod tests;

/// Why an entry can't be saved yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unready {
    /// It has no name. No error, only a reason.
    NoName,
    /// The extra field in this row has a value and no name. It would be lost.
    NoFieldName(usize),
    Wrong(EntryField, Wrong),
}

/// A value that can't be right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrong {
    SystemNumber,
    /// Somebody pasted a one-time code where its key belongs.
    CodeNotKey,
    NoKey,
}

/// Something worth saying about a value that can be saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remark {
    KeyRecognized,
    /// SAP GUI can't be started with this value.
    LaunchFile,
}

impl Wrong {
    /// The sentence under the field.
    pub fn text(self) -> String {
        match self {
            Self::SystemNumber => tr!("editor.check.system_number"),
            Self::CodeNotKey => tr!("editor.check.code_not_key"),
            Self::NoKey => tr!("editor.check.no_key"),
        }
        .to_string()
    }
}

impl Remark {
    /// The sentence under the field.
    pub fn text(self) -> String {
        match self {
            Self::KeyRecognized => tr!("editor.check.key_recognized"),
            Self::LaunchFile => tr!("editor.check.launch_file"),
        }
        .to_string()
    }
}

/// A piece of a sentence. One with a field is a button that goes there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinePart {
    pub text: String,
    pub field: Option<EntryField>,
}

impl EditSession {
    /// What is wrong with this field, if it was changed.
    pub fn wrong(&self, field: &EntryField) -> Option<Wrong> {
        let wrong = wrong(self.kind(), field, &self.text(field))?;
        self.is_changed(&field.clone().into()).then_some(wrong)
    }

    /// What is worth saying about this field, if it was changed.
    pub fn remark(&self, field: &EntryField) -> Option<Remark> {
        let remark = remark(self.kind(), field, self.fields())?;
        self.is_changed(&field.clone().into()).then_some(remark)
    }

    /// The first thing that has to be put right before this can be saved.
    pub fn unready(&self) -> Option<Unready> {
        let changes = self.changes();
        let no_name = self.fields().title.trim().is_empty();
        if no_name && (self.is_new() || changes.contains(&EntryField::Title.into())) {
            return Some(Unready::NoName);
        }
        let mut rows = self.fields().custom_fields.iter();
        let unnamed = rows.position(|row| row.key.trim().is_empty() && !row.value.is_empty());
        if let Some(row) = unnamed {
            return Some(Unready::NoFieldName(row));
        }
        changes.into_iter().find_map(|change| {
            let FormField::Entry(field) = change else {
                return None;
            };
            let wrong = wrong(self.kind(), &field, &self.text(&field))?;
            Some(Unready::Wrong(field, wrong))
        })
    }

    /// The line about signing in: what is missing for it, or that everything
    /// is there. `None` for an entry nobody signs in to from here, and while
    /// there is something in the way that is said elsewhere: a wrong value,
    /// or a new password the system doesn't know yet.
    pub fn sign_in_line(&self) -> Option<Vec<LinePart>> {
        let missing = missing_to_sign_in(self.kind(), self.fields())?;
        if !missing.is_empty() {
            return Some(missing_line(&missing));
        }
        let ready = !self.is_changed(&EntryField::Password.into())
            && wrong(
                self.kind(),
                &extra(KEY_INSTANCE),
                &self.text(&extra(KEY_INSTANCE)),
            )
            .is_none()
            && launch_values()
                .iter()
                .all(|field| fits_launch_file(&self.text(field)));
        ready.then(|| {
            vec![LinePart {
                text: tr!("editor.check.all_there").to_string(),
                field: None,
            }]
        })
    }
}

fn extra(key: &str) -> EntryField {
    EntryField::Extra(key.to_string())
}

fn wrong(kind: EditKind, field: &EntryField, text: &str) -> Option<Wrong> {
    match field {
        EntryField::OneTimeCode => match check_one_time_key(text)? {
            OneTimeKey::Usable => None,
            OneTimeKey::IsACode => Some(Wrong::CodeNotKey),
            OneTimeKey::Unusable => Some(Wrong::NoKey),
        },
        EntryField::Extra(key) if kind == EditKind::Sap && key == KEY_INSTANCE => {
            let text = text.trim();
            let is_number = text.bytes().all(|sign| sign.is_ascii_digit());
            let fits = is_number && matches!(text.len(), 0 | 2 | 4);
            (!fits).then_some(Wrong::SystemNumber)
        }
        _ => None,
    }
}

fn remark(kind: EditKind, field: &EntryField, fields: &EntryDraft) -> Option<Remark> {
    let text = fields.value(field)?.text;
    if *field == EntryField::OneTimeCode {
        let is_key = check_one_time_key(&text) == Some(OneTimeKey::Usable);
        return is_key.then_some(Remark::KeyRecognized);
    }
    let is_launched = kind == EditKind::Sap && launch_values().contains(field);
    (is_launched && text.contains(['&', '='])).then_some(Remark::LaunchFile)
}

/// What the launch file for SAP GUI is written from.
fn launch_values() -> [EntryField; 7] {
    [
        EntryField::Username,
        EntryField::Password,
        extra(KEY_HOST),
        extra(KEY_INSTANCE),
        extra(KEY_CLIENT),
        extra(KEY_USER),
        extra(KEY_LANG),
    ]
}

/// `None` for a kind FerrisPass can't sign in to by itself.
fn missing_to_sign_in(kind: EditKind, fields: &EntryDraft) -> Option<Vec<EntryField>> {
    if kind != EditKind::Sap {
        return None;
    }
    let is_empty = |field: &EntryField| {
        let value = fields.value(field);
        value.is_none_or(|value| value.text.trim().is_empty())
    };
    let needed = [extra(KEY_INSTANCE), extra(KEY_HOST), EntryField::Password];
    Some(needed.into_iter().filter(is_empty).collect())
}

/// Stands around each name while the sentence is put together, and is in no
/// text.
const MARK: char = '\u{1}';

fn missing_line(missing: &[EntryField]) -> Vec<LinePart> {
    let marked = |name: &str| format!("{MARK}{name}{MARK}");
    let name = |field: &EntryField| match field {
        EntryField::Password => tr!("editor.check.name.password"),
        EntryField::Extra(key) if key == KEY_HOST => tr!("editor.check.name.server"),
        _ => tr!("editor.check.name.system_number"),
    };
    let line = match missing {
        [EntryField::Password] => {
            let name = marked(&tr!("editor.check.alone.password"));
            tr!("editor.check.missing_one", field = name).to_string()
        }
        [EntryField::Extra(key)] if key == KEY_HOST => {
            let name = marked(&tr!("editor.check.alone.server"));
            tr!("editor.check.missing_one", field = name).to_string()
        }
        [field] => {
            let name = name(field);
            tr!("msg.sap_missing_sysnr").replacen(&*name, &marked(&name), 1)
        }
        [before @ .., last] => {
            let before: Vec<String> = before.iter().map(|field| marked(&name(field))).collect();
            let last = marked(&name(last));
            let names = tr!("editor.check.and", before = before.join(", "), last = last);
            tr!("editor.check.missing", fields = names).to_string()
        }
        [] => return Vec::new(),
    };
    let mut fields = missing.iter();
    line.split(MARK)
        .enumerate()
        .map(|(at, text)| LinePart {
            text: text.to_string(),
            field: (at % 2 == 1).then(|| fields.next().cloned()).flatten(),
        })
        .filter(|part| !part.text.is_empty())
        .collect()
}
