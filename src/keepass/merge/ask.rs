//! Puts a question together from what the merge cannot decide.

use std::hash::{BuildHasher as _, Hasher as _, RandomState};
use std::sync::OnceLock;

use keepass::db::{
    AutoType, CustomDataValue, Database, EntryRef, GroupId, GroupRef, MemoryProtection, Value,
    fields,
};
use uuid::Uuid;

use super::common::told;
use super::decide::{Content, EntryPlan, Place};
use super::deleted::{Gone, Item};
use super::parts::{Mix, Part, parts};
use super::question::{
    Both, Deletion, Difference, Question, Setting, Shown, Text, Thing, What, Why,
};
use super::{
    Contents, DEFAULT_ENTRY_ICON, DEFAULT_GROUP_ICON, IconShown, MetaField, Side,
    compared_custom_data, custom_icon_id_from, expiry_in_force, group_ancestry, timestamp_winner,
};
use crate::autotype::sequence::{self, Token};
use crate::keepass::document::{history_cap, history_size_cap};
use crate::keepass::history;

/// What a hidden text looks like inside of one that is shown. Always as long.
const DOTS: &str = "••••••••••••";

/// A number for what one side holds. It is another one in every run, so
/// nobody can test a guess against it.
fn mark(of: impl std::hash::Hash) -> u64 {
    static SEED: OnceLock<RandomState> = OnceLock::new();
    let mut hasher = SEED.get_or_init(RandomState::new).build_hasher();
    of.hash(&mut hasher);
    hasher.finish()
}

fn text(value: &str) -> Shown {
    if value.is_empty() {
        Shown::NotSet
    } else {
        Shown::Text(Text::new(value, false))
    }
}

fn or_not_set<T>(value: Option<T>, shown: impl FnOnce(T) -> Shown) -> Shown {
    value.map_or(Shown::NotSet, shown)
}

/// The folders down to this one, from the top.
fn way_to(db: &Database, folder: GroupId) -> Vec<String> {
    let Some(group) = db.group(folder).filter(|group| group.parent().is_some()) else {
        return Vec::new();
    };
    let mut way = group_ancestry(db, folder);
    way.push(group.name.clone());
    // The top has a name of its own, which is not the name of the vault.
    way.remove(0);
    way
}

fn folder_with(db: &Database, id: Option<Uuid>) -> Shown {
    let folder = db.iter_all_groups().find(|it| Some(it.id().uuid()) == id);
    or_not_set(folder, |folder| Shown::Folder(way_to(db, folder.id())))
}

/// A sequence of keys with everything somebody has typed into it hidden.
fn sequence_shown(sequence: &str) -> Shown {
    let Ok(tokens) = sequence::parse(sequence) else {
        return Shown::Text(Text::new(sequence, true));
    };
    let words = tokens.iter().map(|token| match token {
        Token::Literal(_) => DOTS.to_string(),
        Token::Username => "{USERNAME}".to_string(),
        Token::Password => "{PASSWORD}".to_string(),
        Token::Tab => "{TAB}".to_string(),
        Token::Return => "{ENTER}".to_string(),
        Token::Delay(ms) => format!("{{DELAY {ms}}}"),
    });
    text(&words.collect::<String>())
}

fn icon_shown(icon: &IconShown<'_>) -> Shown {
    match icon {
        IconShown::Default | IconShown::Unresolved(_) => Shown::StandardIcon,
        IconShown::BuiltIn(index) => Shown::BuiltInIcon(*index),
        IconShown::Picture(picture) => Shown::Picture(picture.to_vec().into()),
    }
}

/// Which row of a page a part belongs to. Some parts share one, and typing
/// has several.
fn rows_of(part: &Part<String>) -> Vec<What> {
    match part {
        Part::Field(key) | Part::Hidden(key) => vec![match key.as_str() {
            fields::TITLE => What::Name,
            fields::USERNAME => What::User,
            fields::PASSWORD => What::Password,
            fields::URL => What::Website,
            fields::NOTES => What::Notes,
            _ => What::Own(key.clone()),
        }],
        Part::OneTimeKey => vec![What::OneTimeKey],
        Part::Passkey => vec![What::Passkey],
        Part::Tags => vec![What::Tags],
        Part::Attachment(_) => vec![What::Attachments],
        Part::Icon => vec![What::Icon],
        Part::Typing => vec![
            What::TypingOn,
            What::TypingSequence,
            What::TypingWindows,
            What::TypingInTwoWays,
        ],
        Part::TextColor => vec![What::TextColor],
        Part::BackgroundColor => vec![What::BackgroundColor],
        Part::OtherUrl => vec![What::OtherUrl],
        Part::PasswordQuality => vec![What::PasswordQuality],
        Part::Expires => vec![What::Expires],
        Part::PluginData(_) => vec![What::OtherPrograms],
    }
}

/// What an entry shows in one row. `parts` are the ones the row is about.
fn entry_row(entry: &EntryRef<'_>, what: &What, parts: &[Part<String>]) -> Shown {
    let field = |key: &str| {
        let value = entry.fields.get(key);
        let hidden = key == fields::PASSWORD || value.is_some_and(Value::is_protected);
        let is_own = matches!(what, What::Own(_));
        // An own field somebody has made and left empty is there.
        or_not_set(
            value.filter(|value| is_own || !value.get().is_empty()),
            |value| Shown::Text(Text::new(value.get(), hidden)),
        )
    };
    let typing = entry.autotype.as_ref();
    match what {
        What::Name => field(fields::TITLE),
        What::User => field(fields::USERNAME),
        What::Password => field(fields::PASSWORD),
        What::Website => field(fields::URL),
        What::Notes => field(fields::NOTES),
        What::Own(key) => field(key),
        What::OneTimeKey => {
            let has_one = || {
                let mut keys = entry.fields.keys();
                keys.any(|key| super::parts::part_of_field(key) == Part::OneTimeKey)
            };
            match entry.fields.get(fields::OTP) {
                Some(value) if !value.get().is_empty() => Shown::Text(Text::new(value.get(), true)),
                _ if has_one() => Shown::Present,
                _ => Shown::NotSet,
            }
        }
        What::Passkey => {
            let mut keys = entry.fields.keys();
            present(keys.any(|key| super::parts::part_of_field(key) == Part::Passkey))
        }
        What::Tags if entry.tags.is_empty() => Shown::NotSet,
        What::Tags => {
            let mut tags = entry.tags.clone();
            tags.sort_unstable();
            Shown::Names(tags)
        }
        What::Attachments => {
            let is_meant = |name: &str| {
                let mut parts = parts.iter();
                parts.any(|part| matches!(part, Part::Attachment(meant) if meant == name))
            };
            let mut differing: Vec<(String, usize)> = entry
                .named_attachments()
                .filter(|(name, _)| is_meant(name))
                .map(|(name, attachment)| (name.to_string(), attachment.data.get().len()))
                .collect();
            differing.sort_unstable();
            Shown::Attachments {
                count: entry.attachments().count(),
                differing,
            }
        }
        What::Icon => icon_shown(&IconShown::of(
            entry.icon(),
            entry.custom_icon().as_deref(),
            DEFAULT_ENTRY_ICON,
        )),
        What::TypingOn => Shown::Switch(typing.is_none_or(|typing| typing.enabled)),
        What::TypingSequence => {
            let own = typing.and_then(|typing| typing.default_sequence.as_deref());
            or_not_set(own.filter(|own| !own.is_empty()), sequence_shown)
        }
        What::TypingWindows => windows(typing),
        What::TypingInTwoWays => {
            let in_two = typing.and_then(|typing| typing.data_transfer_obfuscation);
            Shown::Switch(in_two.unwrap_or(false))
        }
        What::TextColor => color(entry.foreground_color.as_ref()),
        What::BackgroundColor => color(entry.background_color.as_ref()),
        What::OtherUrl => text(entry.override_url.as_deref().unwrap_or_default()),
        What::PasswordQuality => Shown::Switch(entry.quality_check.unwrap_or(true)),
        What::Expires => or_not_set(expiry_in_force(&entry.times), Shown::Time),
        What::OtherPrograms => present(!compared_custom_data(&entry.custom_data).is_empty()),
        _ => Shown::NotSet,
    }
}

fn present(is_there: bool) -> Shown {
    if is_there {
        Shown::Present
    } else {
        Shown::NotSet
    }
}

fn color(color: Option<&keepass::db::Color>) -> Shown {
    or_not_set(color, |color| Shown::Color([color.r, color.g, color.b]))
}

fn windows(typing: Option<&AutoType>) -> Shown {
    let windows = typing.map_or(&[][..], |typing| &typing.associations);
    if windows.is_empty() {
        return Shown::NotSet;
    }
    let names = windows.iter().map(|one| one.window.clone());
    Shown::Names(names.collect())
}

/// The rows of a page, each once, with the parts it is about.
fn rows(parts: impl IntoIterator<Item = Part<String>>) -> Vec<(What, Vec<Part<String>>)> {
    let mut rows: Vec<(What, Vec<Part<String>>)> = Vec::new();
    for part in parts {
        for what in rows_of(&part) {
            match rows.iter_mut().find(|(row, _)| *row == what) {
                Some((_, parts)) => parts.push(part.clone()),
                None => rows.push((what, vec![part.clone()])),
            }
        }
    }
    rows
}

fn in_order(mut differences: Vec<Difference>) -> Vec<Difference> {
    differences.sort_by_cached_key(|one| {
        let is_place = one.what == What::Folder;
        (!is_place, !one.is_secret(), one.what.clone())
    });
    differences
}

/// The question about an entry both sides have, if there is one.
pub(super) fn about_entry(
    ours: &EntryRef<'_>,
    theirs: &EntryRef<'_>,
    plan: &EntryPlan,
    contents: &mut [Contents; 2],
) -> Option<Question> {
    let (mix, asked, why) = match &plan.content {
        Some(Content::Asked {
            mix, parts, why, ..
        }) => (mix.clone(), parts.clone(), Some(*why)),
        Some(Content::Settled { mix, .. }) => (mix.clone(), Vec::new(), None),
        _ => (Mix::default(), Vec::new(), None),
    };
    let place = match &plan.place {
        Some(Place::Asked(why)) => Some(*why),
        _ => None,
    };
    if why.is_none() && place.is_none() {
        return None;
    }

    let here = parts(ours, &mut contents[0]);
    let there = parts(theirs, &mut contents[1]);
    let marks = Both {
        here: mark((&here, ours.parent().id().uuid())),
        there: mark((&there, theirs.parent().id().uuid())),
    };
    let sides = [ours, theirs];
    let mut differences: Vec<Difference> = rows(asked.iter().cloned())
        .into_iter()
        .map(|(what, parts)| Difference {
            values: Both::of(sides.map(|entry| entry_row(entry, &what, &parts))),
            what,
        })
        // Typing is one part with several rows, and only some of them differ.
        .filter(|one| {
            one.values.here != one.values.there
                || !matches!(
                    one.what,
                    What::TypingOn
                        | What::TypingSequence
                        | What::TypingWindows
                        | What::TypingInTwoWays
                )
        })
        .collect();
    let folder =
        |entry: &EntryRef<'_>| Shown::Folder(way_to(entry.database(), entry.parent().id()));
    if place.is_some() {
        differences.push(Difference {
            what: What::Folder,
            values: Both::of(sides.map(folder)),
        });
    }

    let mut settled: Vec<(What, Shown)> = Vec::new();
    if place.is_none() {
        let winner = match &plan.place {
            Some(Place::Settled { winner, .. }) => Some(*winner),
            _ => timestamp_winner(
                told(ours.times.location_changed),
                told(theirs.times.location_changed),
            ),
        };
        let from = if winner == Some(Side::Remote) {
            theirs
        } else {
            ours
        };
        settled.push((What::Folder, folder(from)));
    }
    let every = here.keys().chain(there.keys()).map(|part| part.owned());
    let every: std::collections::BTreeSet<Part<String>> = every.collect();
    for (what, parts) in rows(every) {
        if differences.iter().any(|one| one.what == what) {
            continue;
        }
        let from = parts.iter().find_map(|part| {
            let mut picks = mix.picks.iter();
            picks
                .find(|(picked, _)| picked == part)
                .map(|(_, side)| *side)
        });
        let from = if from == Some(Side::Remote) {
            theirs
        } else {
            ours
        };
        let shown = match &mix.tags {
            Some(tags) if what == What::Tags => Shown::Names(tags.clone()),
            _ => entry_row(from, &what, &[]),
        };
        if shown != Shown::NotSet {
            settled.push((what, shown));
        }
    }
    settled.sort_by(|one, other| one.0.cmp(&other.0));

    let stays = |loser: Side, contents: &mut [Contents; 2]| {
        let mut picks = mix.picks.iter();
        let is_mixed = mix.tags.is_some() || picks.any(|(_, side)| *side == loser);
        why.is_some() && history::would_stay([ours, theirs], loser, is_mixed, contents)
    };
    Some(Question {
        thing: Thing::Entry(ours.id().uuid()),
        name: ours.get(fields::TITLE).unwrap_or_default().to_string(),
        folders: way_to(ours.database(), ours.parent().id()),
        content: why,
        place,
        deleted: None,
        differences: in_order(differences),
        settled,
        other_stays: Both {
            here: stays(Side::Local, contents),
            there: stays(Side::Remote, contents),
        },
        marks,
    })
}

/// The question about something one side has changed and the other one has
/// deleted for good.
pub(super) fn about_deleted(
    [local, remote]: [&Database; 2],
    gone: &Gone,
    contents: &mut [Contents; 2],
) -> Option<Question> {
    let (holder, contents) = match gone.on {
        Side::Remote => (local, &mut contents[0]),
        Side::Local => (remote, &mut contents[1]),
    };
    let to_trash = holder.meta.recyclebin_enabled != Some(false);
    let deletion = |changed, entries| Deletion {
        on: gone.on,
        at: Some(gone.at),
        changed: told(changed),
        to_trash,
        entries,
    };
    let (name, folders, settled, deleted, held) = match gone.item {
        Item::Folder(id) => {
            let folder = holder.group(id)?;
            let above = folder.parent()?.id();
            let entries = entries_below(&folder);
            (
                folder.name.clone(),
                way_to(holder, above),
                Vec::new(),
                deletion(folder.times.location_changed, entries.len()),
                mark((above.uuid(), entries)),
            )
        }
        Item::Entry(id) => {
            let entry = holder.entry(id)?;
            let held = parts(&entry, contents);
            let folder = entry.parent().id();
            let mut settled = vec![(What::Folder, Shown::Folder(way_to(holder, folder)))];
            settled.extend(rows(held.keys().map(|part| part.owned())).into_iter().map(
                |(what, parts)| {
                    let shown = entry_row(&entry, &what, &parts);
                    (what, shown)
                },
            ));
            settled.sort_by(|one, other| one.0.cmp(&other.0));
            (
                entry.get(fields::TITLE).unwrap_or_default().to_string(),
                way_to(holder, folder),
                settled,
                deletion(entry.times.last_modification, 1),
                mark((&held, folder.uuid())),
            )
        }
    };
    let removed = mark(gone.at);
    let (here, there) = match gone.on {
        Side::Remote => (held, removed),
        Side::Local => (removed, held),
    };
    Some(Question {
        thing: gone.thing(),
        name,
        folders,
        content: None,
        place: None,
        deleted: Some(deleted),
        differences: Vec::new(),
        settled,
        other_stays: Both::default(),
        marks: Both { here, there },
    })
}

fn entries_below(folder: &GroupRef<'_>) -> Vec<(Uuid, Option<chrono::NaiveDateTime>)> {
    let entries = folder.entries();
    let mut below: Vec<_> = entries
        .map(|entry| (entry.id().uuid(), entry.times.last_modification))
        .collect();
    for folder in folder.groups() {
        below.extend(entries_below(&folder));
    }
    below.sort_unstable();
    below
}

/// The question about a folder both sides have. It has no earlier versions,
/// so everything that is asked about differs from one side to the other.
pub(super) fn about_folder(
    ours: &GroupRef<'_>,
    theirs: &GroupRef<'_>,
    content: Option<Why>,
    place: Option<Why>,
) -> Question {
    let sides = [ours, theirs];
    let above = |group: &GroupRef<'_>| {
        let above = group.parent().map(|above| above.id());
        above.map_or_else(Vec::new, |above| way_to(group.database(), above))
    };
    let rows: [(What, fn(&GroupRef<'_>) -> Shown); 9] = [
        (What::Name, |folder| text(&folder.name)),
        (What::Notes, |folder| {
            text(folder.notes.as_deref().unwrap_or_default())
        }),
        (What::Expires, |folder| {
            or_not_set(expiry_in_force(&folder.times), Shown::Time)
        }),
        (What::Tags, |folder| {
            if folder.tags.is_empty() {
                Shown::NotSet
            } else {
                Shown::Names(folder.tags.clone())
            }
        }),
        (What::Icon, |folder| {
            icon_shown(&IconShown::of(
                folder.icon(),
                folder.custom_icon().as_deref(),
                DEFAULT_GROUP_ICON,
            ))
        }),
        (What::TypingOn, |folder| {
            folder.enable_autotype.map_or(Shown::AsAbove, Shown::Switch)
        }),
        (What::TypingSequence, |folder| {
            let own = folder.default_autotype_sequence.as_deref();
            or_not_set(own.filter(|own| !own.is_empty()), sequence_shown)
        }),
        (What::Searchable, |folder| {
            folder
                .enable_searching
                .map_or(Shown::AsAbove, Shown::Switch)
        }),
        (What::OtherPrograms, |folder| {
            present(!compared_custom_data(&folder.custom_data).is_empty())
        }),
    ];
    let plugin_data_differs =
        compared_custom_data(&ours.custom_data) != compared_custom_data(&theirs.custom_data);
    let (mut differences, mut settled) = (Vec::new(), Vec::new());
    for (what, shown) in rows {
        let values = Both::of(sides.map(shown));
        let differs =
            values.here != values.there || (what == What::OtherPrograms && plugin_data_differs);
        if differs && content.is_some() {
            differences.push(Difference { what, values });
        } else if values.here != Shown::NotSet && !differs {
            settled.push((what, values.here));
        }
    }
    let marks = Both::of(sides.map(|folder| {
        let shown = rows_text(folder);
        mark((shown, folder.parent().map(|above| above.id().uuid())))
    }));
    if place.is_some() {
        differences.push(Difference {
            what: What::Folder,
            values: Both::of(sides.map(|folder| Shown::Folder(above(folder)))),
        });
    }
    Question {
        thing: Thing::Folder(ours.id().uuid()),
        name: ours.name.clone(),
        folders: above(ours),
        content,
        place,
        deleted: None,
        differences: in_order(differences),
        settled,
        other_stays: Both::default(),
        marks,
    }
}

/// Everything a folder holds, to see whether it is still the same.
fn rows_text(folder: &GroupRef<'_>) -> String {
    let custom = compared_custom_data(&folder.custom_data);
    format!(
        "{:?}",
        (
            (&folder.name, &folder.notes, &folder.tags, folder.icon()),
            (
                &folder.default_autotype_sequence,
                folder.enable_autotype,
                folder.enable_searching
            ),
            expiry_in_force(&folder.times),
            custom,
        )
    )
}

pub(super) fn setting_of(field: &MetaField) -> Setting {
    match field {
        MetaField::Name => Setting::Name,
        MetaField::Description => Setting::Description,
        MetaField::DefaultUsername => Setting::DefaultUser,
        MetaField::RecycleBin => Setting::Trash,
        MetaField::EntryTemplatesGroup => Setting::Templates,
        MetaField::Settings => Setting::Rest,
        MetaField::CustomData(key) => Setting::OtherProgram(key.clone()),
        MetaField::CustomIcon(id) => Setting::IconName(Uuid::parse_str(id).unwrap_or_default()),
    }
}

/// The question about one setting of the vault. `is_open` if somebody was
/// asked about it before.
pub(super) fn about_setting(sides: [&Database; 2], field: &MetaField, is_open: bool) -> Question {
    let setting = setting_of(field);
    let times = sides.map(|db| told(super::meta_clock(db, field)));
    let rows: Vec<(What, fn(&Database) -> Shown)> = match field {
        MetaField::Name => vec![(What::Name, |db| {
            text(db.meta.database_name.as_deref().unwrap_or_default())
        })],
        MetaField::Description => vec![(What::Description, |db| {
            text(db.meta.database_description.as_deref().unwrap_or_default())
        })],
        MetaField::DefaultUsername => vec![(What::DefaultUser, |db| {
            text(db.meta.default_username.as_deref().unwrap_or_default())
        })],
        MetaField::RecycleBin => vec![
            (What::TrashOn, |db| {
                Shown::Switch(db.meta.recyclebin_enabled.unwrap_or(false))
            }),
            (What::TrashFolder, |db| {
                folder_with(db, db.meta.recyclebin_uuid)
            }),
        ],
        MetaField::EntryTemplatesGroup => vec![(What::TemplatesFolder, |db| {
            folder_with(db, db.meta.entry_templates_group)
        })],
        MetaField::Settings => vec![
            (What::EarlierVersions, |db| {
                history_cap(db).map_or(Shown::Unlimited, |cap| Shown::Number(cap as u64))
            }),
            (What::EarlierVersionsSize, |db| {
                history_size_cap(db).map_or(Shown::Unlimited, |cap| Shown::Size(cap as u64))
            }),
            (What::EarlierVersionsDays, |db| {
                days(db.meta.maintenance_history_days.map(|days| days as i64))
            }),
            (What::Color, |db| color(db.meta.color.as_ref())),
            (What::HiddenFields, |db| {
                hidden_fields(&db.meta.memory_protection.clone().unwrap_or_default())
            }),
            (What::KeyReminderDays, |db| {
                days(db.meta.master_key_change_rec.map(|days| days as i64))
            }),
            (What::KeyForcedDays, |db| {
                days(db.meta.master_key_change_force.map(|days| days as i64))
            }),
        ],
        MetaField::CustomIcon(_) | MetaField::CustomData(_) => Vec::new(),
    };
    let mut differences: Vec<Difference> = rows
        .into_iter()
        .map(|(what, shown)| Difference {
            what,
            values: Both::of(sides.map(shown)),
        })
        .filter(|one| one.values.here != one.values.there)
        .collect();
    let name = match field {
        MetaField::CustomIcon(id) => {
            let named = sides.map(|db| {
                let icon = custom_icon_id_from(db, id).and_then(|id| db.custom_icon(id));
                icon.and_then(|icon| icon.name.clone()).unwrap_or_default()
            });
            differences.push(Difference {
                what: What::Name,
                values: Both::of([text(&named[0]), text(&named[1])]),
            });
            named[0].clone()
        }
        MetaField::CustomData(key) => {
            let is_there = |db: &Database| present(db.meta.custom_data.contains_key(key));
            differences.push(Difference {
                what: What::OtherPrograms,
                values: Both::of(sides.map(is_there)),
            });
            key.clone()
        }
        _ => String::new(),
    };
    let held = |db: &Database| match field {
        MetaField::CustomData(key) => {
            let value = db
                .meta
                .custom_data
                .get(key)
                .and_then(|item| item.value.as_ref());
            match value {
                Some(CustomDataValue::String(text)) => mark(text),
                Some(CustomDataValue::Binary(bytes)) => mark(bytes),
                None => 0,
            }
        }
        _ => 0,
    };
    let marks = Both {
        here: mark((held(sides[0]), values_of(&differences, Side::Local))),
        there: mark((held(sides[1]), values_of(&differences, Side::Remote))),
    };
    Question {
        thing: Thing::Setting(setting),
        name,
        folders: Vec::new(),
        content: Some(Why::of(times, is_open)),
        place: None,
        deleted: None,
        differences,
        settled: Vec::new(),
        other_stays: Both::default(),
        marks,
    }
}

/// The values of one side as text, to see whether they are still the same.
fn values_of(differences: &[Difference], side: Side) -> Vec<String> {
    let shown = differences.iter().map(|one| match one.values.on(side) {
        Shown::Text(text) => text.reveal().to_string(),
        Shown::Folder(names) | Shown::Names(names) => format!("{names:?}"),
        Shown::Number(number) | Shown::Size(number) => number.to_string(),
        Shown::Switch(on) => on.to_string(),
        Shown::Color(color) => format!("{color:?}"),
        other => format!("{other:?}"),
    });
    shown.collect()
}

fn days(days: Option<i64>) -> Shown {
    let days = days.and_then(|days| u64::try_from(days).ok());
    or_not_set(days, Shown::Number)
}

fn hidden_fields(protection: &MemoryProtection) -> Shown {
    let names = [
        (protection.protect_title, fields::TITLE),
        (protection.protect_username, fields::USERNAME),
        (protection.protect_password, fields::PASSWORD),
        (protection.protect_url, fields::URL),
        (protection.protect_notes, fields::NOTES),
    ];
    let names = names.into_iter().filter(|(on, _)| *on);
    Shown::Names(names.map(|(_, name)| name.to_string()).collect())
}
