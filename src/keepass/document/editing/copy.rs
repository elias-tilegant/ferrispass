//! A copy of an entry, for an editor to change before it is in the vault.
//!
//! It is taken when somebody asks for it, whole and once: nothing is looked up
//! in the other entry any more when the copy is saved. A sync can have
//! changed, moved or deleted that one by then. The form shows what was copied,
//! and what no form shows belongs to that and not to something newer.

use chrono::NaiveDateTime;
use keepass::Database;
use keepass::db::{CustomIconId, EntryMut, Icon, Value, fields};
use uuid::Uuid;

use super::unsaved::{Rest, Written};
use crate::keepass::document::entry_edit::{
    EditMerge, check_names, merge_edit, write_what_changed,
};
use crate::keepass::document::files::{FileWrites, are_too_large};
use crate::keepass::document::{
    EntryDraft, EntryFile, MutationError, VaultDocument, clock, find_entry_id, find_group_id,
};
use crate::keepass::packed::{Packed, Packer, Unpacker, packed};

#[cfg(test)]
mod tests;

/// All that a copy has of the other entry: every field, tag and file, its
/// expiry and what comes with that. Not among it are its earlier versions and
/// its times, which are about the other one.
///
/// It holds secrets as the vault does, and like there the protected values are
/// wiped when it is dropped.
pub struct EntryCopy {
    written: Written,
    files: Vec<EntryFile>,
    rest: Rest,
    /// The picture itself. The vault lets go of one that no entry has any more.
    picture: Option<Picture>,
    /// The id of the folder the other entry was in.
    folder: String,
}

packed!(EntryCopy {
    written,
    files,
    rest,
    picture,
    folder
});

/// An icon that is a picture, as the vault has it.
struct Picture {
    /// Its number there.
    number: Uuid,
    data: Vec<u8>,
    name: Option<String>,
    changed: Option<NaiveDateTime>,
}

impl Packed for Picture {
    fn pack(&self, to: &mut Packer) {
        let Self {
            number,
            data,
            name,
            changed,
        } = self;
        number.to_string().pack(to);
        data.pack(to);
        name.pack(to);
        changed.pack(to);
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        Some(Self {
            number: Uuid::parse_str(&String::unpack(from)?).ok()?,
            data: Packed::unpack(from)?,
            name: Packed::unpack(from)?,
            changed: Packed::unpack(from)?,
        })
    }
}

impl Picture {
    /// The number of this picture in `vault`, if it still has it.
    fn is_in(&self, vault: &Database) -> Option<CustomIconId> {
        let mut icons = vault.iter_all_custom_icons();
        let icon = icons.find(|icon| icon.id().uuid() == self.number && icon.data == self.data);
        icon.map(|icon| icon.id())
    }
}

/// Nothing of what it holds is printed.
impl std::fmt::Debug for EntryCopy {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("EntryCopy").finish_non_exhaustive()
    }
}

impl EntryCopy {
    /// What an editor shows of it.
    pub fn fields(&self) -> EntryDraft {
        EntryDraft {
            files: self.files.clone(),
            standard_icon: match self.rest.icon {
                Some(Icon::BuiltIn(number)) => Some(number),
                _ => None,
            },
            ..self.written.draft()
        }
    }

    /// Whether its icon is a picture of its own, which it keeps.
    pub(super) fn has_a_picture(&self) -> bool {
        self.picture.is_some()
    }

    /// The folder the other entry was in.
    pub fn folder(&self) -> String {
        self.folder.clone()
    }
}

/// The picture of a copy as its icon. Where the vault still has it the two
/// entries share it, so that it is there only once.
fn put_picture(entry: &mut EntryMut<'_>, picture: &Picture, there: Option<CustomIconId>) {
    if there.is_some_and(|number| entry.set_icon_custom(number).is_ok()) {
        return;
    }
    let mut icon = entry.set_icon_custom_new(picture.data.clone());
    icon.name.clone_from(&picture.name);
    icon.last_modification_time = picture.changed;
}

impl VaultDocument {
    /// Copies an entry for an editor, with `ending` after its title so that
    /// the two are told apart in the list. The vault stays as it is.
    ///
    /// There is no copy of an entry in the Trash: it would be deleted on
    /// arrival. Nor is there one of an entry that no editor could show.
    pub fn copy_of(&self, entry_id: &str, ending: &str) -> Result<EntryCopy, MutationError> {
        let id = find_entry_id(&self.database, entry_id).ok_or(MutationError::EntryNotFound)?;
        let entry = self
            .database
            .entry(id)
            .ok_or(MutationError::EntryNotFound)?;
        let folder = entry.parent().id();
        if self.is_in_trash(folder) {
            return Err(MutationError::EntryInRecycleBin);
        }
        let sizes = entry.named_attachments();
        if are_too_large(sizes.map(|(_, file)| file.data.get().len() as u64)) {
            return Err(MutationError::FilesTooLarge);
        }
        let opened = self.open_entry(entry_id);
        let opened = opened.ok_or(MutationError::EntryNotFound)?;
        if opened.is_too_much_to_edit() {
            return Err(MutationError::TooMuchToEdit);
        }

        let mut written = Written::of(&entry);
        let title = written.fields.get(fields::TITLE);
        let is_protected = title.is_some_and(Value::is_protected);
        let title = title.map_or("", |title| title.get());
        let title = format!("{title}{ending}");
        let title = if is_protected {
            Value::protected(title)
        } else {
            Value::unprotected(title)
        };
        written.fields.insert(fields::TITLE.to_string(), title);
        let rest = Rest::of(&entry).for_a_copy();
        // A number the vault has no picture for is none.
        let picture = match rest.icon {
            Some(Icon::Custom(number)) => self.database.custom_icon(number),
            _ => None,
        };
        let picture = picture.map(|icon| Picture {
            number: icon.id().uuid(),
            data: icon.data.clone(),
            name: icon.name.clone(),
            changed: icon.last_modification_time,
        });
        Ok(EntryCopy {
            written,
            files: opened.fields().files.clone(),
            rest,
            picture,
            folder: folder.to_string(),
        })
    }

    /// Puts a copy into a folder, with `mine` written over it. That is all of
    /// it or nothing: what can go wrong is settled before there is an entry.
    pub(super) fn add_copy(
        &mut self,
        copy: &EntryCopy,
        folder: &str,
        mine: &EntryDraft,
    ) -> Result<String, MutationError> {
        let folder = find_group_id(&self.database, folder).ok_or(MutationError::GroupNotFound)?;
        let copied = copy.fields();
        let mine = &mine.as_in_a_file(&copied);
        check_names(&mine.custom_fields, &[&copied.custom_fields])?;
        let changed = EditMerge {
            // The form has all of them. They are written once, below.
            files: FileWrites::default(),
            ..merge_edit(&copied, mine, &copied)
        };
        let picture = copy.picture.as_ref();
        let there = picture.and_then(|picture| picture.is_in(&self.database));
        let mut group = self
            .database
            .group_mut(folder)
            .ok_or(MutationError::GroupNotFound)?;
        let mut entry = group.add_entry();
        entry.fields.clone_from(&copy.written.fields);
        entry.tags.clone_from(&copy.written.tags);
        (entry.times.expires, entry.times.expiry) = copy.written.expiry;
        copy.rest.put_into(&mut entry);
        write_what_changed(&mut entry, &changed);
        for file in &mine.files {
            entry.add_attachment(file.name(), file.value());
        }
        match (&copy.picture, mine.standard_icon) {
            (Some(picture), _) => put_picture(&mut entry, picture, there),
            (None, Some(number)) => entry.set_icon_builtin(number),
            (None, None) => {}
        }
        entry.times.last_modification = Some(clock::now());
        Ok(entry.id().to_string())
    }
}
