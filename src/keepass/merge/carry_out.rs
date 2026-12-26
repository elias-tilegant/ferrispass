//! Does what was decided to the two copies, before the library merges them.
//!
//! The library knows one rule, that the later one replaces the other. So the
//! side that is to stay gets the later time, and the other one the epoch. Both
//! versions go behind the earlier ones of their own copy first. There their
//! attachments and pictures mean what they say, and another device that still
//! has one of them recognizes it.

use std::collections::{HashMap, HashSet};

use chrono::NaiveDateTime;
use keepass::db::{Database, EntryId, EntryMut, EntryRef, GroupId, Icon, Times, Value};
use uuid::Uuid;

use super::answered::{Answer, Given, seconds};
use super::common::told;
use super::decide::{Content, FolderPlan, Moves, Place, Plan};
use super::deleted::{self, Fate, Gone, Item, Record};
use super::parts::{
    Mix, Part, has_a_cover_of_its_own, is_hidden, is_kept, is_open, is_usual, part_of_field,
};
use super::question::{Answers, Thing};
use super::{
    ApplyError, Contents, Side, archive_the_losing_version, force_group_winner, is_future_dated,
    resolution_time,
};
use crate::keepass::document::{ensure_recycle_bin, group_is_within};
use crate::keepass::history;

fn unanswered(thing: Thing) -> ApplyError {
    ApplyError::Unanswered {
        missing: vec![thing],
    }
}

/// Entries both copies have. Gives back whose content is settled.
pub(super) fn entries(
    ours: &mut Database,
    theirs: &mut Database,
    plan: &Plan,
    answers: &Answers,
    given: &mut Given,
    contents: &mut [Contents; 2],
) -> Result<HashSet<EntryId>, ApplyError> {
    let mut done = HashSet::new();
    for entry in &plan.entries {
        let id = entry.id;
        let thing = Thing::Entry(id.uuid());
        let answer = || answers.of(&thing).ok_or_else(|| unanswered(thing.clone()));
        let mut write_down = |at, answer| {
            if answers.is_from_somebody(&thing) {
                given.push((id.uuid(), at, answer));
            }
        };
        let times =
            |ours: &Database, theirs: &Database, of: fn(&Times) -> Option<NaiveDateTime>| {
                [ours, theirs].map(|db| told(db.entry(id).and_then(|entry| of(&entry.times))))
            };
        let place = match &entry.place {
            Some(Place::Asked(_)) => {
                let side = answer()?;
                let moved = times(ours, theirs, |times| times.location_changed);
                let at = resolution_time(moved);
                write_down(at, Answer::about_folders(moved, side));
                Some((side, at))
            }
            Some(Place::Settled { winner, at }) => {
                remember_the_moves([&mut *ours, &mut *theirs], id, *at);
                Some((*winner, *at))
            }
            Some(Place::Same { .. }) | None => None,
        };
        match &entry.content {
            None => {}
            // Before the entry gets the time of its last move below, or the
            // version that loses would have that one too.
            Some(Content::ByTime(winner)) => {
                archive_the_losing_version(ours, theirs, id, *winner, contents)?;
                done.insert(id);
            }
            Some(Content::Align { to, at }) => {
                align(ours, theirs, id, *to, *at);
                done.insert(id);
            }
            Some(Content::Settled { mix, lead, at }) => {
                write(ours, theirs, id, (mix, *lead), *at, contents)?;
                done.insert(id);
            }
            Some(Content::Asked {
                mix,
                lead,
                parts,
                times: versions,
                ..
            }) => {
                let side = answer()?;
                let mut mix = mix.clone();
                mix.picks
                    .extend(parts.iter().map(|part| (part.clone(), side)));
                let at = resolution_time(times(ours, theirs, |times| times.last_modification));
                write(ours, theirs, id, (&mix, *lead), at, contents)?;
                write_down(at, Answer::about_versions(*versions, side));
                done.insert(id);
            }
        }
        // The library performs the move: the folder can be one only the other
        // copy has.
        let moved = match (&entry.place, place) {
            (Some(Place::Same { at, .. }), _) => [*at; 2],
            (_, Some((Side::Local, at))) => [at, Times::epoch()],
            (_, Some((Side::Remote, at))) => [Times::epoch(), at],
            (_, None) => continue,
        };
        for (db, at) in [&mut *ours, &mut *theirs].into_iter().zip(moved) {
            if let Some(mut entry) = db.entry_mut(id) {
                entry.times.location_changed = Some(at);
            }
        }
    }
    Ok(done)
}

/// A time of a move that nobody believes goes, also the one of the side that
/// wins. It stays among the earlier versions. By that what was settled without
/// a person is known once the time has come, and to the device that wrote it.
fn remember_the_moves([ours, theirs]: [&mut Database; 2], id: EntryId, at: NaiveDateTime) {
    remember_the_move([&mut *ours, &mut *theirs], id, at);
    remember_the_move([theirs, ours], id, at);
}

fn remember_the_move([of, other]: [&mut Database; 2], id: EntryId, at: NaiveDateTime) {
    let Some(mut entry) = of.entry_mut(id) else {
        return;
    };
    let moves = Moves::of(&entry.as_ref());
    let is_known = other
        .entry(id)
        .is_some_and(|other| Moves::of(&other).know(&moves, false));
    let last_move = entry.times.location_changed;
    let is_replaced = last_move != Some(at) && last_move.is_some_and(is_future_dated);
    if is_replaced && !is_known {
        history::append(&mut entry);
    }
}

fn write(
    ours: &mut Database,
    theirs: &mut Database,
    id: EntryId,
    (mix, lead): (&Mix<String>, Side),
    at: NaiveDateTime,
    contents: &mut [Contents; 2],
) -> Result<(), ApplyError> {
    let stays = if let Some(winner) = mix.one_side() {
        archive_the_losing_version(ours, theirs, id, winner, contents)?;
        winner
    } else {
        for db in [&mut *ours, &mut *theirs] {
            if let Some(mut entry) = db.entry_mut(id) {
                history::append(&mut entry);
            }
        }
        match lead {
            Side::Local => bring_across(ours, theirs, id, mix, lead),
            Side::Remote => bring_across(theirs, ours, id, mix, lead),
        }
        lead
    };
    for (db, side) in [(ours, Side::Local), (theirs, Side::Remote)] {
        if let Some(mut entry) = db.entry_mut(id) {
            let time = if side == stays { at } else { Times::epoch() };
            entry.times.last_modification = Some(time);
        }
    }
    Ok(())
}

/// Give the entry of the side that leads what is to come from the other one.
pub(super) fn bring_across(
    into: &mut Database,
    from: &Database,
    id: EntryId,
    mix: &Mix<String>,
    lead: Side,
) {
    let Some(other) = from.entry(id) else { return };
    for (part, side) in &mix.picks {
        if *side == lead {
            continue;
        }
        // The picture has to be in the vault before anything can refer to it,
        // and it can get another number on the way.
        let icon = match (part, other.icon()) {
            (Part::Icon, Some(Icon::Custom(icon))) => {
                let adopted = into.adopt_custom_icon_from(from, *icon);
                if adopted.is_none() {
                    // A picture that is in neither file. Nothing to bring.
                    continue;
                }
                adopted
            }
            _ => None,
        };
        let Some(mut entry) = into.entry_mut(id) else {
            return;
        };
        if *part == Part::Icon {
            match (icon, other.icon()) {
                (Some(icon), _) => drop(entry.set_icon_custom(icon)),
                (None, Some(Icon::BuiltIn(index))) => entry.set_icon_builtin(*index),
                (None, _) => entry.set_icon_none(),
            }
        } else {
            copy(&mut entry, &other, part);
        }
    }
    if let Some(tags) = &mix.tags
        && let Some(mut entry) = into.entry_mut(id)
    {
        entry.tags.clone_from(tags);
    }
}

fn copy(entry: &mut EntryMut<'_>, other: &EntryRef<'_>, part: &Part<String>) {
    match part {
        Part::Field(key) => {
            let Some(value) = other.fields.get(key).filter(|value| is_kept(value)) else {
                entry.fields.remove(key);
                return;
            };
            // Whether it is hidden is a part of its own, unless it is new
            // here. The password is hidden whatever the other program wrote.
            let is_hidden = match entry.fields.get(key) {
                Some(here) if !is_usual(key) => here.is_protected(),
                Some(here) => here.is_protected() || value.is_protected(),
                None => value.is_protected(),
            };
            let value = with_cover(value.get(), is_hidden);
            entry.fields.insert(key.clone(), value);
        }
        Part::Hidden(key) => {
            // One with nothing in it says nothing about that.
            let [here, there] = [&entry.fields, &other.fields]
                .map(|fields| fields.get(key).filter(|value| is_kept(value)));
            if let (Some(here), Some(there)) = (here, there) {
                let value = with_cover(here.get(), there.is_protected());
                entry.fields.insert(key.clone(), value);
            }
        }
        Part::OneTimeKey | Part::Passkey => {
            let belongs = |key: &String| match part_of_field(key) {
                Part::OneTimeKey => *part == Part::OneTimeKey,
                Part::Passkey => *part == Part::Passkey,
                _ => false,
            };
            entry.fields.retain(|key, _| !belongs(key));
            let theirs = other.fields.iter().filter(|(key, _)| belongs(key));
            let theirs = theirs.map(|(key, value)| (key.clone(), value.clone()));
            entry.fields.extend(theirs);
        }
        Part::Tags => entry.tags.clone_from(&other.tags),
        Part::Attachment(name) => {
            entry.remove_attachment_by_name(name);
            if let Some(attachment) = other.attachment_by_name(name) {
                entry.add_attachment(name.clone(), attachment.data.clone());
            }
        }
        // Needs the picture first, see above.
        Part::Icon => {}
        Part::Typing => entry.autotype.clone_from(&other.autotype),
        Part::TextColor => entry.foreground_color.clone_from(&other.foreground_color),
        Part::BackgroundColor => entry.background_color.clone_from(&other.background_color),
        Part::OtherUrl => entry.override_url.clone_from(&other.override_url),
        Part::PasswordQuality => entry.quality_check = other.quality_check,
        Part::Expires => {
            entry.times.expires = other.times.expires;
            entry.times.expiry = other.times.expiry;
        }
        Part::PluginData(key) => {
            if let Some(item) = other.custom_data.get(key) {
                entry.custom_data.insert(key.clone(), item.clone());
            } else {
                entry.custom_data.remove(key);
            }
        }
    }
}

fn with_cover(value: &str, is_hidden: bool) -> Value<String> {
    if is_hidden {
        Value::protected(value)
    } else {
        Value::unprotected(value)
    }
}

/// What one side protects is protected, whichever of the two the rest is from.
/// Some programs leave that out, and nobody has taken it off.
pub(super) fn unite_the_covers(merged: &mut Database, sides: [&Database; 2], plan: &Plan) {
    for entry in plan.entries.iter().filter(|it| it.covers != [false; 2]) {
        let sides = sides.map(|db| db.entry(entry.id));
        let Some(mut entry) = merged.entry_mut(entry.id) else {
            continue;
        };
        for side in sides.into_iter().flatten() {
            for (key, _) in side.fields.iter().filter(|(_, value)| is_hidden(value)) {
                let open = entry.fields.get(key).filter(|value| is_open(value));
                if let Some(open) = open.filter(|_| !has_a_cover_of_its_own(key)) {
                    let covered = with_cover(open.get(), true);
                    entry.fields.insert(key.clone(), covered);
                }
            }
            for (name, _) in side
                .named_attachments()
                .filter(|(_, it)| it.data.is_protected())
            {
                let open = entry
                    .as_ref()
                    .attachment_by_name(name)
                    .and_then(|attachment| {
                        let is_open = !attachment.data.is_protected();
                        is_open.then(|| attachment.data.get().clone())
                    });
                if let Some(data) = open {
                    entry.remove_attachment_by_name(name);
                    entry.add_attachment(name, Value::protected(data));
                }
            }
        }
    }
}

/// Both hold the same, in two spellings. One of them for both, so that the
/// library sees no difference it would refuse.
fn align(ours: &mut Database, theirs: &mut Database, id: EntryId, to: Side, at: NaiveDateTime) {
    let (from, into) = match to {
        Side::Local => (&*ours, &mut *theirs),
        Side::Remote => (&*theirs, &mut *ours),
    };
    if let (Some(model), Some(mut entry)) = (from.entry(id), into.entry_mut(id)) {
        entry.fields.clone_from(&model.fields);
        entry.tags.clone_from(&model.tags);
        entry.autotype.clone_from(&model.autotype);
        entry.override_url.clone_from(&model.override_url);
        entry.quality_check = model.quality_check;
        for (name, attachment) in model.named_attachments() {
            entry.remove_attachment_by_name(name);
            entry.add_attachment(name, attachment.data.clone());
        }
    }
    for db in [ours, theirs] {
        if let Some(mut entry) = db.entry_mut(id) {
            entry.times.last_modification = Some(at);
        }
    }
}

/// A folder both copies have in two places, or with two contents. `given` is
/// where it is written down, if somebody has answered.
pub(super) fn folder(
    [ours, theirs]: [&mut Database; 2],
    folder: FolderPlan,
    asked: [bool; 2],
    given: Option<&mut Given>,
) -> Result<(), ApplyError> {
    let id = folder.id.uuid();
    let times = |db: &Database| db.group(folder.id).map(|folder| folder.times.clone());
    let before = [times(ours), times(theirs)].map(Option::unwrap_or_default);
    let at = force_group_winner(ours, theirs, &id.to_string(), folder.winner, asked)?;
    let Some(given) = given else { return Ok(()) };
    if let Some(at) = times(ours).and_then(|now| now.last_modification)
        && asked[0]
    {
        let versions = before
            .each_ref()
            .map(|times| seconds(times.last_modification));
        given.push((id, at, Answer::about_versions(versions, folder.winner)));
    }
    if asked[1] {
        let moved = before.map(|times| times.location_changed);
        given.push((id, at, Answer::about_folders(moved, folder.winner)));
    }
    Ok(())
}

/// A folder that stands in the same place on both sides, moved there at
/// different times. The library leaves each side its own time. A third device
/// that has it somewhere else would then lose against one of them and win
/// against the other, for ever.
pub(super) fn moves_of_folders(ours: &mut Database, theirs: &mut Database) {
    let later: Vec<_> = ours
        .iter_all_groups()
        .filter_map(|here| {
            let there = theirs.group(here.id())?;
            let side = super::moved_last(&here, &there)?;
            let at = match side {
                Side::Local => here.times.location_changed,
                Side::Remote => there.times.location_changed,
            };
            Some((here.id(), at))
        })
        .collect();
    for (id, at) in later {
        for db in [&mut *ours, &mut *theirs] {
            if let Some(mut folder) = db.group_mut(id) {
                folder.times.location_changed = at;
            }
        }
    }
}

/// What one side has deleted for good and the other one has changed. Gives
/// back what goes into the trash once the copies are one.
pub(super) fn gone<'p>(
    ours: &mut Database,
    theirs: &mut Database,
    plan: &'p Plan,
    answers: &Answers,
    given: &mut Given,
) -> Result<Vec<&'p Gone>, ApplyError> {
    let mut to_trash = Vec::new();
    for gone in &plan.gone {
        if gone.fate == Fate::Goes {
            deleted::go([&mut *ours, &mut *theirs], gone);
            continue;
        }
        let goes = gone.is_asked() && answered(gone, answers)? == gone.on;
        deleted::keep([&mut *ours, &mut *theirs], gone, gone.is_asked() && !goes);
        if gone.is_asked() && answers.is_from_somebody(&gone.thing()) {
            gone.answer(goes, given);
        }
        if goes {
            to_trash.push(gone);
        }
    }
    Ok(to_trash)
}

fn answered(gone: &Gone, answers: &Answers) -> Result<Side, ApplyError> {
    let thing = gone.thing();
    answers.of(&thing).ok_or_else(|| unanswered(thing))
}

/// Somebody has decided that it goes. Into the trash, so that they can take it
/// back. A vault without a trash deletes for good.
pub(super) fn throw_away(merged: &mut Database, gone: &Gone) {
    if merged.meta.recyclebin_enabled == Some(false) {
        let mut deletion = Deletion {
            merged,
            deletions: gone.items().map(|(item, at)| (item.uuid(), at)).collect(),
            records: Vec::new(),
        };
        match gone.item {
            Item::Entry(id) => deletion.entry(id, false),
            Item::Folder(id) => deletion.folder(id, false),
        }
        let records = std::mem::take(&mut deletion.records);
        deleted::note(merged, records);
        return;
    }
    match gone.item {
        Item::Entry(id) => throw_entry_away(merged, id, gone.at),
        Item::Folder(id) => throw_folder_away(merged, id, gone.at),
    }
}

/// Later than every time it has, and than its deletion on the other side.
fn after(times: &Times, deletion: Option<NaiveDateTime>) -> NaiveDateTime {
    resolution_time([times.last_modification, times.location_changed, deletion])
}

fn throw_folder_away(merged: &mut Database, id: GroupId, deletion: NaiveDateTime) {
    let Some(folder) = merged.group(id) else {
        return;
    };
    let above = folder.parent().map(|above| above.id());
    let at = after(&folder.times, Some(deletion));
    let bin = ensure_recycle_bin(merged);
    if group_is_within(merged, id, bin) || group_is_within(merged, bin, id) {
        return;
    }
    if let Some(mut folder) = merged.group_mut(id)
        && folder.move_to(bin).is_ok()
    {
        folder.previous_parent_group = above;
        folder.times.last_modification = Some(at);
        folder.times.location_changed = Some(at);
    }
}

fn throw_entry_away(merged: &mut Database, id: EntryId, deletion: NaiveDateTime) {
    let Some(entry) = merged.entry(id) else {
        return;
    };
    let above = entry.parent().id();
    let at = after(&entry.times, Some(deletion));
    let bin = ensure_recycle_bin(merged);
    if group_is_within(merged, above, bin) {
        return;
    }
    if let Some(mut entry) = merged.entry_mut(id) {
        history::archive(&mut entry);
        if entry.move_to(bin).is_ok() {
            entry.previous_parent_group = Some(above);
            entry.times.last_modification = Some(at);
            entry.times.location_changed = Some(at);
        }
    }
}

/// Deletes for good, and writes down what was known then.
struct Deletion<'m> {
    merged: &'m mut Database,
    /// When the other side has deleted these.
    deletions: HashMap<Uuid, NaiveDateTime>,
    records: Vec<(Uuid, Record)>,
}

impl Deletion<'_> {
    fn entry(&mut self, id: EntryId, is_along: bool) {
        let Some(entry) = self.merged.entry(id) else {
            return;
        };
        let deletion = self.deletions.get(&id.uuid()).copied();
        let at = after(&entry.times, deletion);
        let record = Record::of_entry(&entry, at);
        if let Some(entry) = self.merged.entry_mut(id) {
            history::delete(entry);
        }
        self.note(id.uuid(), at, record, is_along);
    }

    fn folder(&mut self, id: GroupId, is_along: bool) {
        let Some(folder) = self.merged.group(id) else {
            return;
        };
        let entries: Vec<EntryId> = folder.entries().map(|entry| entry.id()).collect();
        let folders: Vec<GroupId> = folder.groups().map(|folder| folder.id()).collect();
        let deletion = self.deletions.get(&id.uuid()).copied();
        let at = after(&folder.times, deletion);
        let record = Record::of_folder(&folder, at);
        for entry in entries {
            self.entry(entry, true);
        }
        for folder in folders {
            self.folder(folder, true);
        }
        if let Some(folder) = self.merged.group_mut(id) {
            folder.remove();
        }
        self.note(id.uuid(), at, record, is_along);
    }

    fn note(&mut self, id: Uuid, at: NaiveDateTime, mut record: Record, is_along: bool) {
        if is_along {
            record = record.with_its_folder();
        }
        if let Some(deletion) = self.deletions.get(&id) {
            record = record.answering(*deletion);
        }
        self.merged.deleted_objects.insert(id, Some(at));
        self.records.push((id, record));
    }
}
