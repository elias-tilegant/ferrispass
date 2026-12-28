//! What an editor held at the lock, for the time until its vault is unlocked.
//!
//! It is all of the [`EditSession`]: what is in the form and in what kind, the
//! rows that were added and are still empty, the files, the rule a password was
//! rolled with, and the entry as the editor found it. The last one matters most.
//! The vault can be read from its file again by then, and another Mac can have
//! changed the entry or deleted it, so a save has to compare as before.
//!
//! Not among it are the questions that stood over the form. They were about a
//! moment that is over, and the next save asks what is to be asked then.

use keepass::db::GroupId;
use zeroize::Zeroizing;

use super::{EditSession, Form, FormField, Typed};
use crate::app::state::VaultSessionId;
use crate::keepass::EntryField;
use crate::keepass::packed::{Packed, Packer, Unpacker, pack_all, packed, unpack};

#[cfg(test)]
mod tests;

/// What comes back.
pub struct Draft {
    pub session: EditSession,
    /// A date nobody can read, which is in no form.
    pub odd_date: Option<Zeroizing<String>>,
}

/// Why bytes are no draft for the vault that is open now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum NoDraft {
    Damaged,
    /// Another vault is where the draft's own was.
    OfAnotherVault,
}

impl Draft {
    /// Everything as bytes, to be sealed. They are wiped with the piece of
    /// memory they are in. `root` is the first folder of the vault. It is made
    /// with the vault and stays the same through every save, every merge and
    /// every new master password, so it tells one vault from another.
    pub(in crate::app) fn bytes_of(
        session: &EditSession,
        odd_date: &Option<Zeroizing<String>>,
        root: GroupId,
    ) -> Zeroizing<Vec<u8>> {
        pack_all(|to| {
            root.uuid().as_u64_pair().pack(to);
            session.pack(to);
            odd_date.pack(to);
        })
    }

    /// The same again, for the vault with this `root` that was unlocked as
    /// `vault`. One that waited behind the lock with a save is the one it was.
    /// Any other was read from its file.
    pub(in crate::app) fn of_bytes(
        bytes: &[u8],
        vault: VaultSessionId,
        root: GroupId,
    ) -> Result<Self, NoDraft> {
        type All = ((u64, u64), (EditSession, Option<Zeroizing<String>>));
        let (of, (mut session, odd_date)): All = unpack(bytes).ok_or(NoDraft::Damaged)?;
        if of != root.uuid().as_u64_pair() {
            return Err(NoDraft::OfAnotherVault);
        }
        if session.vault != vault {
            session.vault = vault;
            session.editing.is_of_another_document();
        }
        Ok(Self { session, odd_date })
    }
}

packed!(EditSession {
    vault,
    editing,
    blank,
    form,
    kind,
    blank_kind,
    icon,
    icon_of_its_kind,
    kinds_before,
    opened,
    named_here,
    server,
    month,
    rolled
});

packed!(Form { fields, folder });

impl Packed for Typed {
    fn pack(&self, to: &mut Packer) {
        self.0.pack(to);
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        String::unpack(from).map(Self)
    }
}

impl Packed for FormField {
    fn pack(&self, to: &mut Packer) {
        let number: u8 = match self {
            Self::Kind => 0,
            Self::Tags => 1,
            Self::Address => 2,
            Self::ConnectWith => 3,
            Self::Port => 4,
            Self::File(_) => 5,
            Self::Entry(_) => 6,
        };
        number.pack(to);
        match self {
            Self::File(name) => name.pack(to),
            Self::Entry(field) => field.pack(to),
            Self::Kind | Self::Tags | Self::Address | Self::ConnectWith | Self::Port => {}
        }
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        Some(match u8::unpack(from)? {
            0 => Self::Kind,
            1 => Self::Tags,
            2 => Self::Address,
            3 => Self::ConnectWith,
            4 => Self::Port,
            5 => Self::File(String::unpack(from)?),
            6 => Self::Entry(EntryField::unpack(from)?),
            _ => return None,
        })
    }
}
