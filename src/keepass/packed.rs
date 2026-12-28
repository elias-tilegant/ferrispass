//! An entry that is being edited, as bytes and back.
//!
//! These bytes are never in a file and never meet another version of
//! FerrisPass: they are sealed at the lock and opened again after it, see
//! [`super::draft_key`]. So there is no format to keep, only two rules.
//!
//! - Nothing is left behind. How long the bytes get is counted first, so they
//!   are written into one piece of memory that never grows. One that grew would
//!   be copied, and nobody wipes the old one.
//! - Nothing is forgotten. [`packed!`] names every field of a type, so a new
//!   one does not compile before somebody has put it in.
//!
//! Reading gives `None` for bytes that are not whole, and never panics.

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, NaiveDateTime};
use keepass::db::{AutoType, AutoTypeAssociation, Color, CustomDataItem, CustomDataValue, Value};
use zeroize::{Zeroize, Zeroizing};

use crate::domain::CustomField;

#[cfg(test)]
pub(crate) mod tests;

/// What can be written into bytes and read back as the same.
pub(crate) trait Packed: Sized {
    fn pack(&self, to: &mut Packer);
    fn unpack(from: &mut Unpacker<'_>) -> Option<Self>;
}

/// The contents of a file. An editor has the same one several times, as it is in
/// the form, in the vault and in the file, and they share it.
pub(crate) type Shared = Arc<Zeroizing<Vec<u8>>>;

enum Room {
    /// Only counts how much there will be.
    Counted(usize),
    Made(Zeroizing<Vec<u8>>),
}

pub(crate) struct Packer {
    room: Room,
    /// The contents that are written already, by where they are in memory.
    shared: HashMap<*const Zeroizing<Vec<u8>>, u64>,
}

pub(crate) struct Unpacker<'a> {
    left: &'a [u8],
    shared: Vec<Shared>,
}

/// All that `writes_it` writes, as bytes, which are wiped when they are dropped.
/// It is asked twice and has to write the same both times.
pub(crate) fn pack_all(writes_it: impl Fn(&mut Packer)) -> Zeroizing<Vec<u8>> {
    let mut counts = Packer::new(Room::Counted(0));
    writes_it(&mut counts);
    let size = match counts.room {
        Room::Counted(size) => size,
        Room::Made(_) => 0,
    };
    let mut writes = Packer::new(Room::Made(Zeroizing::new(Vec::with_capacity(size))));
    writes_it(&mut writes);
    match writes.room {
        Room::Made(bytes) => {
            debug_assert_eq!(bytes.len(), size, "counted and written differ");
            bytes
        }
        Room::Counted(_) => Zeroizing::default(),
    }
}

/// `None` if the bytes are not exactly one of these.
pub(crate) fn unpack<T: Packed>(bytes: &[u8]) -> Option<T> {
    let mut from = Unpacker {
        left: bytes,
        shared: Vec::new(),
    };
    let it = T::unpack(&mut from)?;
    from.left.is_empty().then_some(it)
}

impl Packer {
    fn new(room: Room) -> Self {
        Self {
            room,
            shared: HashMap::new(),
        }
    }

    fn put(&mut self, bytes: &[u8]) {
        match &mut self.room {
            Room::Counted(size) => *size += bytes.len(),
            Room::Made(made) => made.extend_from_slice(bytes),
        }
    }

    fn put_with_length(&mut self, bytes: &[u8]) {
        (bytes.len() as u64).pack(self);
        self.put(bytes);
    }

    /// Contents that are there already are only pointed to. An entry can have a
    /// hundred megabytes of them.
    pub(crate) fn put_shared(&mut self, contents: &Shared) {
        let next = self.shared.len() as u64;
        let known = *self.shared.entry(Arc::as_ptr(contents)).or_insert(next);
        known.pack(self);
        if known == next {
            self.put_with_length(contents);
        }
    }
}

impl<'a> Unpacker<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, left) = self.left.split_at_checked(count)?;
        self.left = left;
        Some(taken)
    }

    fn take_with_length(&mut self) -> Option<&'a [u8]> {
        let length = usize::unpack(self)?;
        self.take(length)
    }

    pub(crate) fn take_shared(&mut self) -> Option<Shared> {
        let number = usize::unpack(self)?;
        if number == self.shared.len() {
            let contents = self.take_with_length()?.to_vec();
            self.shared.push(Arc::new(Zeroizing::new(contents)));
        }
        self.shared.get(number).cloned()
    }
}

/// Packs a type as all of its fields, one after the other. The type is taken
/// apart by name, so that a field that is missing here does not compile.
macro_rules! packed {
    ($type:ty { $($field:ident),* $(,)? }) => {
        impl $crate::keepass::packed::Packed for $type {
            fn pack(&self, to: &mut $crate::keepass::packed::Packer) {
                let Self { $($field),* } = self;
                $($crate::keepass::packed::Packed::pack($field, to);)*
            }

            fn unpack(from: &mut $crate::keepass::packed::Unpacker<'_>) -> Option<Self> {
                Some(Self {
                    $($field: $crate::keepass::packed::Packed::unpack(from)?),*
                })
            }
        }
    };
}
pub(crate) use packed;

/// The same for a choice without anything in it, by the name it has.
macro_rules! packed_choice {
    ($type:ident { $($name:ident),* $(,)? }) => {
        impl $crate::keepass::packed::Packed for $type {
            fn pack(&self, to: &mut $crate::keepass::packed::Packer) {
                let name = match self {
                    $(Self::$name => stringify!($name)),*
                };
                $crate::keepass::packed::Packed::pack(&name.to_string(), to);
            }

            fn unpack(from: &mut $crate::keepass::packed::Unpacker<'_>) -> Option<Self> {
                let name: String = $crate::keepass::packed::Packed::unpack(from)?;
                $(if name == stringify!($name) {
                    return Some(Self::$name);
                })*
                None
            }
        }
    };
}
pub(crate) use packed_choice;

macro_rules! packed_number {
    ($($type:ty),*) => {
        $(impl Packed for $type {
            fn pack(&self, to: &mut Packer) {
                to.put(&self.to_le_bytes());
            }

            fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
                let bytes = from.take(size_of::<Self>())?;
                Some(Self::from_le_bytes(bytes.try_into().ok()?))
            }
        })*
    };
}

packed_number!(u8, u32, u64, i64);

impl Packed for usize {
    fn pack(&self, to: &mut Packer) {
        (*self as u64).pack(to);
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        u64::unpack(from)?.try_into().ok()
    }
}

impl Packed for bool {
    fn pack(&self, to: &mut Packer) {
        u8::from(*self).pack(to);
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        match u8::unpack(from)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}

impl Packed for String {
    fn pack(&self, to: &mut Packer) {
        to.put_with_length(self.as_bytes());
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        let text = std::str::from_utf8(from.take_with_length()?).ok()?;
        Some(text.to_string())
    }
}

impl<T: Packed + Zeroize> Packed for Zeroizing<T> {
    fn pack(&self, to: &mut Packer) {
        T::pack(self, to);
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        T::unpack(from).map(Self::new)
    }
}

impl<T: Packed> Packed for Option<T> {
    fn pack(&self, to: &mut Packer) {
        self.is_some().pack(to);
        if let Some(it) = self {
            it.pack(to);
        }
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        Some(match bool::unpack(from)? {
            true => Some(T::unpack(from)?),
            false => None,
        })
    }
}

/// For how many of the `count` items that are said to follow room is made at
/// once: no more memory than there are bytes to read. A list of items that are
/// larger in memory than as bytes grows as they come.
fn room_for<T>(count: usize, left: usize) -> usize {
    count.min(left / size_of::<T>().max(1))
}

impl<T: Packed> Packed for Vec<T> {
    fn pack(&self, to: &mut Packer) {
        self.len().pack(to);
        for it in self {
            it.pack(to);
        }
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        let count = usize::unpack(from)?;
        let mut list = Self::with_capacity(room_for::<T>(count, from.left.len()));
        for _ in 0..count {
            list.push(T::unpack(from)?);
        }
        Some(list)
    }
}

impl<A: Packed, B: Packed> Packed for (A, B) {
    fn pack(&self, to: &mut Packer) {
        self.0.pack(to);
        self.1.pack(to);
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        Some((A::unpack(from)?, B::unpack(from)?))
    }
}

/// By their names, so that the same map gives the same bytes.
impl<T: Packed> Packed for HashMap<String, T> {
    fn pack(&self, to: &mut Packer) {
        let mut entries: Vec<_> = self.iter().collect();
        entries.sort_by_key(|(name, _)| *name);
        entries.len().pack(to);
        for (name, it) in entries {
            name.pack(to);
            it.pack(to);
        }
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        let entries: Vec<(String, T)> = Packed::unpack(from)?;
        Some(entries.into_iter().collect())
    }
}

impl Packed for NaiveDateTime {
    fn pack(&self, to: &mut Packer) {
        let time = self.and_utc();
        time.timestamp().pack(to);
        time.timestamp_subsec_nanos().pack(to);
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        let time = DateTime::from_timestamp(i64::unpack(from)?, u32::unpack(from)?)?;
        Some(time.naive_utc())
    }
}

/// With whether the vault keeps it unreadable in memory.
impl Packed for Value<String> {
    fn pack(&self, to: &mut Packer) {
        self.is_protected().pack(to);
        self.get().pack(to);
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        let is_protected = bool::unpack(from)?;
        let text = String::unpack(from)?;
        Some(match is_protected {
            true => Self::protected(text),
            false => Self::unprotected(text),
        })
    }
}

impl Packed for CustomDataValue {
    fn pack(&self, to: &mut Packer) {
        matches!(self, Self::String(_)).pack(to);
        match self {
            Self::String(text) => text.pack(to),
            Self::Binary(bytes) => bytes.pack(to),
        }
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        Some(match bool::unpack(from)? {
            true => Self::String(Packed::unpack(from)?),
            false => Self::Binary(Packed::unpack(from)?),
        })
    }
}

packed!(CustomDataItem {
    value,
    last_modification_time
});
packed!(Color { r, g, b });
packed!(AutoTypeAssociation { window, sequence });
packed!(AutoType {
    enabled,
    default_sequence,
    data_transfer_obfuscation,
    associations
});
packed!(CustomField {
    key,
    value,
    protected
});
