//! The rows of a conflict as the window up to 0.9 and the command line show
//! it, with only what the answer decides.

use keepass::db::{Database, EntryId, EntryRef, Icon};

use super::carry_out::bring_across;
use super::decide::{Content, EntryPlan, Place};
use super::parts::{Mix, Part};
use super::{
    EntryConflict, EntryView, FieldDiff, FieldName, Side, entry_to_snapshot, field_diffs,
    location_pair,
};

/// An entry on its own, to see what becomes of it with one answer.
fn alone(entry: &EntryRef<'_>) -> Database {
    let mut db = Database::new();
    let icon = match entry.icon() {
        Some(Icon::Custom(icon)) => db.adopt_custom_icon_from(entry.database(), *icon),
        _ => None,
    };
    let mut root = db.root_mut();
    let mut copy = root.add_entry_with_id(entry.id());
    copy.fields.clone_from(&entry.fields);
    copy.tags.clone_from(&entry.tags);
    copy.autotype.clone_from(&entry.autotype);
    copy.custom_data.clone_from(&entry.custom_data);
    copy.foreground_color.clone_from(&entry.foreground_color);
    copy.background_color.clone_from(&entry.background_color);
    copy.override_url.clone_from(&entry.override_url);
    copy.quality_check = entry.quality_check;
    copy.times = entry.times.clone();
    for (name, attachment) in entry.named_attachments() {
        copy.add_attachment(name, attachment.data.clone());
    }
    match (icon, entry.icon()) {
        (Some(icon), _) => drop(copy.set_icon_custom(icon)),
        (None, Some(Icon::BuiltIn(index))) => copy.set_icon_builtin(*index),
        (None, _) => {}
    }
    db
}

pub(super) fn conflict(
    ours: &EntryRef<'_>,
    theirs: &EntryRef<'_>,
    plan: &EntryPlan,
) -> Option<EntryConflict> {
    let nothing = Vec::new();
    let (mix, asked) = match &plan.content {
        Some(Content::Asked { mix, parts, .. }) => (Some(mix), parts),
        Some(Content::Settled { mix, .. }) => (Some(mix), &nothing),
        _ => (None, &nothing),
    };
    let place_is_asked = matches!(plan.place, Some(Place::Asked(_)));
    if asked.is_empty() && !place_is_asked {
        return None;
    }
    let id: EntryId = ours.id();
    let mut here = alone(ours);
    if let Some(mix) = mix {
        bring_across(&mut here, theirs.database(), id, mix, Side::Local);
    }
    let mut there = here.clone();
    let theirs_too = Mix {
        picks: asked
            .iter()
            .map(|part: &Part<String>| (part.clone(), Side::Remote))
            .collect(),
        tags: None,
    };
    bring_across(&mut there, theirs.database(), id, &theirs_too, Side::Local);

    let (here, there) = (here.entry(id)?, there.entry(id)?);
    let (here, there) = (entry_to_snapshot(&here), entry_to_snapshot(&there));
    let mut fields = field_diffs(&here, &there);
    if place_is_asked {
        let [our_folder, their_folder] = [ours, theirs].map(|entry| entry.parent().id());
        let (local, remote) =
            location_pair(ours.database(), theirs.database(), our_folder, their_folder);
        let row = FieldDiff {
            sides_read_alike: false,
            label: FieldName::Location,
            local,
            remote,
            differs: true,
        };
        fields.insert(0, row);
    }
    let dated = |view: EntryView, entry: &EntryRef<'_>| EntryView {
        modified: entry.times.last_modification,
        ..view
    };
    Some(EntryConflict {
        id: id.to_string(),
        local: dated(here.view, ours),
        remote: dated(there.view, theirs),
        fields,
    })
}
