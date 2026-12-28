use super::*;
use crate::keepass::{EntryDraft, EntryField, EntryFile};

/// Always the same numbers for the same run.
pub(crate) struct Dice(pub(crate) u64);

impl Dice {
    pub(crate) fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % limit as u64) as usize
    }
}

fn pack(it: &impl Packed) -> Zeroizing<Vec<u8>> {
    pack_all(|to| it.pack(to))
}

fn a_file(name: &str, size: usize) -> EntryFile {
    EntryFile::new(name, Zeroizing::new(vec![7; size])).expect("a small file")
}

fn a_draft() -> EntryDraft {
    EntryDraft {
        title: "Büro".into(),
        username: "mia".into(),
        password: Zeroizing::new("p\u{0}w".into()),
        tags: vec!["a".into(), String::new()],
        expires: DateTime::from_timestamp(1_900_000_000, 5).map(|time| time.naive_utc()),
        custom_fields: vec![CustomField {
            key: "PIN".into(),
            value: "1234".into(),
            protected: true,
        }],
        files: vec![a_file("a.pdf", 10), a_file("b.pdf", 0)],
        standard_icon: Some(3),
        ..EntryDraft::default()
    }
}

#[test]
fn what_is_read_is_what_was_written() {
    let draft = a_draft();

    let read: EntryDraft = unpack(&pack(&draft)).expect("the same");

    assert!(read == draft);
}

#[test]
fn every_field_has_a_number_of_its_own() {
    let mut fields = EntryField::OF_EVERY_ENTRY.to_vec();
    fields.extend([
        EntryField::Folder,
        EntryField::Extra(String::new()),
        EntryField::Extra("Title".into()),
    ]);

    assert_eq!(unpack(&pack(&fields)), Some(fields));
}

/// Memory that grew would leave a copy of the draft behind that nobody wipes.
#[test]
fn the_bytes_never_have_to_move() {
    let bytes = pack(&a_draft());

    assert_eq!(bytes.capacity(), bytes.len());
}

/// An editor holds a file as the form, the vault and the file on the disk have
/// it, and all of them share the contents.
#[test]
fn a_file_is_there_once_however_often_it_is_held() {
    let file = a_file("a.pdf", 5_000);
    let held = vec![file.clone(), file.clone(), file];

    let bytes = pack(&held);

    assert!(bytes.len() < 6_000, "{} bytes", bytes.len());
    let read: Vec<EntryFile> = unpack(&bytes).expect("the same");
    assert!(read == held);
    let places: Vec<_> = read.iter().map(|file| file.contents().as_ptr()).collect();
    assert!(places.iter().all(|place| *place == places[0]));
}

#[test]
fn bytes_that_are_not_whole_are_nothing() {
    let bytes = pack(&a_draft());

    for size in 0..bytes.len() {
        assert!(unpack::<EntryDraft>(&bytes[..size]).is_none(), "{size}");
    }
    let mut longer = bytes.to_vec();
    longer.push(0);
    assert!(unpack::<EntryDraft>(&longer).is_none());
}

/// The seal keeps such bytes from ever being read. This only must not panic, or
/// ask for more memory than there is.
#[test]
fn damaged_bytes_do_no_harm() {
    let bytes = pack(&a_draft());
    let mut dice = Dice(3);
    for _ in 0..5_000 {
        let mut damaged = bytes.to_vec();
        for _ in 0..=dice.below(4) {
            let at = dice.below(damaged.len());
            damaged[at] = dice.below(256) as u8;
        }
        let _ = unpack::<EntryDraft>(&damaged);
    }
}

/// How many there are is read from the bytes as well, and nobody has to believe
/// it.
#[test]
fn a_list_takes_no_more_room_than_there_are_bytes() {
    assert_eq!(room_for::<[u64; 4]>(1_000_000, 640), 20);
    assert_eq!(room_for::<u8>(1_000_000, 640), 640);
    assert_eq!(room_for::<u8>(640, 1_000_000), 640, "a file moves nowhere");
}
