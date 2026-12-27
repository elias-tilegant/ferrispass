//! What the editor says about the values in it: which are wrong, which have a
//! consequence, and what signing in still needs.
//!
//! Only what was changed in this edit is judged. An odd value from an old file
//! never stops saving something else.

use std::collections::BTreeMap;

use chrono::{NaiveDateTime, Utc};

use super::{EditKind, EditSession, FormField};
use crate::app::kinds::KEY_NETWORK_TYPE;
use crate::domain::{CustomField, can_be_read};
use crate::keepass::{EntryField, OneTimeKey, check_one_time_key};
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
    /// A card is valid until a month.
    Month,
}

/// Something worth saying about a value that can be saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remark {
    KeyRecognized,
    /// SAP GUI can't be started with this password.
    LaunchFile,
    /// Nor with this value, and there is no other way for it.
    LaunchValue,
    /// Most networks don't take a password this short or this long.
    NetworkPassword,
}

impl Wrong {
    /// The sentence under the field.
    pub fn text(self) -> String {
        match self {
            Self::SystemNumber => tr!("editor.check.system_number"),
            Self::CodeNotKey => tr!("editor.check.code_not_key"),
            Self::NoKey => tr!("editor.check.no_key"),
            Self::Month => tr!("editor.check.month"),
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
            Self::LaunchValue => tr!("editor.check.launch_value"),
            Self::NetworkPassword => tr!("editor.check.network_password"),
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

/// What to say under a new password of an entry whose date is over. The date
/// stays until somebody changes it, and nothing else would tell them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StillExpired {
    pub text: String,
    /// The button for another day, see [`EditSession::set_valid_until`].
    pub new_date: String,
    /// The button for none at all.
    pub no_expiry: String,
}

impl EditSession {
    /// Whether the entry goes on counting as expired with the new password
    /// that is in the form.
    pub fn still_expired(&self) -> Option<StillExpired> {
        self.still_expired_at(Utc::now().naive_utc())
    }

    fn still_expired_at(&self, now: NaiveDateTime) -> Option<StillExpired> {
        let password = EntryField::Password;
        let is_over = self.fields().expires.is_some_and(|expires| expires <= now);
        let has_another = !self.text(&password).is_empty() && self.is_changed(&password.into());
        // A new entry has only a day that somebody has just typed, and a copy
        // has that of the other one.
        let was_there = !self.is_new() || self.is_new_copy();
        (is_over && has_another && was_there).then(|| StillExpired {
            text: tr!("editor.expired.text").to_string(),
            new_date: tr!("editor.expired.new_date").to_string(),
            no_expiry: tr!("editor.expired.no_expiry").to_string(),
        })
    }

    /// What is wrong with this field, if it was changed.
    pub fn wrong(&self, field: &EntryField) -> Option<Wrong> {
        let wrong = self.wrong_with(field)?;
        self.is_changed(&field.into()).then_some(wrong)
    }

    /// What is worth saying about this field, if it was changed and is not
    /// wrong.
    pub fn remark(&self, field: &EntryField) -> Option<Remark> {
        let text = self.text(field);
        let is_password = *field == EntryField::Password;
        let remark = if is_password && self.is_a_network() && !self.fits_the_network(&text) {
            Remark::NetworkPassword
        } else {
            remark(self.is_a_system(), field, &text)?
        };
        let is_worth_it = self.wrong_with(field).is_none();
        (is_worth_it && self.is_changed(&field.into())).then_some(remark)
    }

    fn wrong_with(&self, field: &EntryField) -> Option<Wrong> {
        if *field == EntryField::Expires {
            return self.has_no_month().then_some(Wrong::Month);
        }
        wrong(self.is_a_system(), field, &self.text(field))
    }

    fn is_a_network(&self) -> bool {
        self.kind() == EditKind::Wifi || self.kind_after_saving() == EditKind::Wifi
    }

    /// WPA takes 8 to 63 characters, or a key of 64 hexadecimal digits. WEP is
    /// older and has other lengths. A network can also be open.
    fn fits_the_network(&self, password: &str) -> bool {
        let is_wep = self
            .text(extra(KEY_NETWORK_TYPE))
            .to_lowercase()
            .contains("wep");
        let is_key = password.len() == 64 && password.bytes().all(|sign| sign.is_ascii_hexdigit());
        let length = password.chars().count();
        is_wep || is_key || matches!(length, 0 | 8..=63)
    }

    /// A system stays one while its fields are there, whatever kind the form
    /// shows.
    fn is_a_system(&self) -> bool {
        self.kind() == EditKind::Sap || self.kind_after_saving() == EditKind::Sap
    }

    /// The extra fields that need a name and that the entry has neither in the
    /// file nor in the vault.
    pub fn nameless(&self) -> impl Iterator<Item = usize> {
        let rows = &self.fields().custom_fields;
        (0..rows.len()).filter(|&at| {
            let is_new = self.is_from_here(at) && self.is_not_among(self.extras_in_vault(), at);
            is_new && needs_a_name(&rows[at])
        })
    }

    /// Whether the file does not have the extra field in this row.
    fn is_from_here(&self, at: usize) -> bool {
        self.is_not_among(self.fields_in_file().custom_fields.iter(), at)
    }

    /// Whether `others` don't have the extra field in this row. The same one
    /// can be there once and here twice.
    fn is_not_among<'a>(&self, others: impl Iterator<Item = &'a CustomField>, at: usize) -> bool {
        let rows = &self.fields().custom_fields;
        let is_it = |other: &&CustomField| **other == rows[at];
        rows[..=at].iter().filter(is_it).count() > others.filter(is_it).count()
    }

    /// How many extra fields somebody has begun that are none of the
    /// [`Self::changes`]. No save would take them along: they have no name, or
    /// one that another field has as well.
    pub fn left_out(&self) -> usize {
        let rows = &self.fields().custom_fields;
        let has_no_name = |at: &usize| rows[*at].key.trim().is_empty();
        self.nameless().filter(has_no_name).count() + self.under_one_name()
    }

    /// Of several fields with one name the changes know only the last.
    fn under_one_name(&self) -> usize {
        let mut names = BTreeMap::<&str, Vec<usize>>::new();
        for (at, row) in self.fields().custom_fields.iter().enumerate() {
            names.entry(row.key.trim()).or_default().push(at);
        }
        names.retain(|name, rows| !name.is_empty() && rows.len() > 1);
        if names.is_empty() {
            return 0;
        }
        let changes = self.changes();
        let known = |name: &str| {
            let is_it = |change: &&FormField| match change {
                FormField::Entry(EntryField::Extra(key)) => key.trim() == name,
                _ => false,
            };
            changes.iter().filter(is_it).count()
        };
        let left_out = names.iter().map(|(name, rows)| {
            let from_here = rows.iter().filter(|at| self.is_from_here(**at)).count();
            from_here.saturating_sub(known(name))
        });
        left_out.sum()
    }

    /// The first thing that has to be put right before this can be saved.
    pub fn unready(&self) -> Option<Unready> {
        let changes = self.changes();
        let no_name = !can_be_read(&self.to_save().title);
        if no_name && (self.is_new() || changes.contains(&EntryField::Title.into())) {
            return Some(Unready::NoName);
        }
        if let Some(row) = self.nameless().next() {
            return Some(Unready::NoFieldName(row));
        }
        changes.into_iter().find_map(|change| {
            let FormField::Entry(field) = change else {
                return None;
            };
            let wrong = self.wrong_with(&field)?;
            Some(Unready::Wrong(field, wrong))
        })
    }

    /// The line about signing in: what is missing for it, or that everything
    /// is there. `None` for an entry nobody signs in to from here, and while
    /// there is something in the way that is said elsewhere: a wrong value,
    /// or a new password the system doesn't know yet.
    pub fn sign_in_line(&self) -> Option<Vec<LinePart>> {
        if self.kind() != EditKind::Sap {
            return None;
        }
        let needed = [extra(KEY_INSTANCE), extra(KEY_HOST), EntryField::Password];
        let is_empty = |field: &EntryField| self.text(field).trim().is_empty();
        let missing: Vec<EntryField> = needed.into_iter().filter(is_empty).collect();
        if !missing.is_empty() {
            return Some(missing_line(&missing));
        }
        let number = extra(KEY_INSTANCE);
        let ready = !self.replaces_password()
            && wrong(true, &number, &self.text(&number)).is_none()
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

/// Whether somebody has begun to fill this field, and nobody could see what it
/// is called. A name of signs that do not show would be saved like any other.
pub fn needs_a_name(field: &CustomField) -> bool {
    !can_be_read(&field.key) && (!field.value.is_empty() || !field.key.trim().is_empty())
}

fn extra(key: &str) -> EntryField {
    EntryField::Extra(key.to_string())
}

fn wrong(is_a_system: bool, field: &EntryField, text: &str) -> Option<Wrong> {
    match field {
        EntryField::OneTimeCode => match check_one_time_key(text)? {
            OneTimeKey::Usable => None,
            OneTimeKey::IsACode => Some(Wrong::CodeNotKey),
            OneTimeKey::Unusable => Some(Wrong::NoKey),
        },
        EntryField::Extra(key) if is_a_system && key == KEY_INSTANCE => {
            let text = text.trim();
            let is_number = text.bytes().all(|sign| sign.is_ascii_digit());
            let fits = is_number && matches!(text.len(), 0 | 2 | 4);
            (!fits).then_some(Wrong::SystemNumber)
        }
        _ => None,
    }
}

fn remark(is_a_system: bool, field: &EntryField, text: &str) -> Option<Remark> {
    if *field == EntryField::OneTimeCode {
        let is_key = check_one_time_key(text) == Some(OneTimeKey::Usable);
        return is_key.then_some(Remark::KeyRecognized);
    }
    if !is_a_system || !launch_values().contains(field) || fits_launch_file(text) {
        return None;
    }
    Some(match field {
        EntryField::Password => Remark::LaunchFile,
        _ => Remark::LaunchValue,
    })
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
