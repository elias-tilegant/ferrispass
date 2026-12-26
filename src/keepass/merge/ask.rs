//! Puts a question together from what the merge cannot decide.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use keepass::db::{
    AutoType, CustomDataValue, Database, EntryRef, GroupId, GroupRef, MemoryProtection, Times,
    Value, fields,
};
use uuid::Uuid;

use super::answered::Answered;
use super::common::{Line, line_of, told};
use super::decide::{Content, EntryPlan, Place, other_side, stays};
use super::deleted::{Fate, Gone, Item};
use super::parts::{Mix, Part, Parts, differing, is_kept, part_of_field, parts};
use super::question::{
    Both, Deletion, Difference, Marks, Question, Setting, Shown, Text, Thing, What, Why, mark,
};
use super::{
    Contents, DEFAULT_ENTRY_ICON, DEFAULT_GROUP_ICON, IconShown, MetaField, Side,
    compared_custom_data, expiry_in_force, group_ancestry, timestamp_winner,
};
use crate::autotype::sequence::{self, Token};
use crate::keepass::document::{history_cap, history_size_cap};

/// What a hidden text looks like inside of one that is shown. Always as long.
const DOTS: &str = "••••••••••••";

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
            _ => What::Own(key.as_str().into()),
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
        let value = entry.fields.get(key).filter(|value| is_kept(value));
        let hidden = key == fields::PASSWORD || value.is_some_and(Value::is_protected);
        or_not_set(value, |value| Shown::Text(Text::new(value.get(), hidden)))
    };
    let has = |part: &Part<&str>| {
        let mut kept = entry.fields.iter().filter(|(_, value)| is_kept(value));
        kept.any(|(key, _)| part_of_field(key) == *part)
    };
    let typing = entry.autotype.as_ref();
    match what {
        What::Name => field(fields::TITLE),
        What::User => field(fields::USERNAME),
        What::Password => field(fields::PASSWORD),
        What::Website => field(fields::URL),
        What::Notes => field(fields::NOTES),
        What::Own(key) => field(key),
        What::OneTimeKey => match entry.fields.get(fields::OTP) {
            Some(value) if is_kept(value) => Shown::Text(Text::new(value.get(), true)),
            _ => present(has(&Part::OneTimeKey)),
        },
        What::Passkey => present(has(&Part::Passkey)),
        What::Tags if entry.tags.is_empty() => Shown::NotSet,
        What::Tags => {
            let mut tags = entry.tags.clone();
            tags.sort_unstable();
            Shown::Names(tags)
        }
        What::Attachments => {
            let meant: HashSet<&str> = parts
                .iter()
                .filter_map(|part| match part {
                    Part::Attachment(name) => Some(name.as_str()),
                    _ => None,
                })
                .collect();
            let mut differing: Vec<(String, usize)> = entry
                .named_attachments()
                .filter(|(name, _)| meant.contains(name))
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

/// What makes up one row about typing. The page shows less of it.
fn typing_held(typing: Option<&AutoType>, what: &What) -> Option<String> {
    let windows = typing.map_or(&[][..], |typing| &typing.associations);
    Some(match what {
        What::TypingOn => typing.is_none_or(|typing| typing.enabled).to_string(),
        What::TypingSequence => {
            let own = typing.and_then(|typing| typing.default_sequence.clone());
            own.unwrap_or_default()
        }
        What::TypingWindows => {
            let windows = windows.iter();
            let windows = windows.map(|one| format!("{}: {}", one.window, one.sequence));
            windows.collect::<Vec<_>>().join("\n")
        }
        What::TypingInTwoWays => {
            let in_two = typing.and_then(|typing| typing.data_transfer_obfuscation);
            in_two.unwrap_or(false).to_string()
        }
        _ => return None,
    })
}

/// Two values that are not the same and read alike are hidden, like a
/// password. Somebody can look at what it is.
fn told_apart(values: Both<Shown>, held: [&str; 2]) -> Both<Shown> {
    if values.here != values.there || held[0] == held[1] {
        return values;
    }
    Both::of(held.map(|held| Shown::Text(Text::new(held, true))))
}

/// The rows of a page, each once, with the parts it is about.
fn rows(parts: impl IntoIterator<Item = Part<String>>) -> BTreeMap<What, Vec<Part<String>>> {
    let mut rows: BTreeMap<What, Vec<Part<String>>> = BTreeMap::new();
    for part in parts {
        for what in rows_of(&part) {
            rows.entry(what).or_default().push(part.clone());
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
    let (mut mix, asked, why) = match &plan.content {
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
    if let Some(Content::ByTime(winner)) = &plan.content {
        let every = differing(&here, &there).into_iter();
        mix.picks = every.map(|part| (part.owned(), *winner)).collect();
    }
    let sides = [ours, theirs];
    let mut marks = Marks::default();
    for (side, held, entry) in [(Side::Local, &here, ours), (Side::Remote, &there, theirs)] {
        for (part, held) in held {
            marks.note(side, part, held);
        }
        marks.note(side, What::Folder, entry.parent().id().uuid());
    }
    let versions = line_of(theirs);
    let mut line = Line::new(&versions, &mut contents[1]);
    let is_asked: BTreeSet<&Part<String>> = asked.iter().collect();
    for part in differing(&here, &there) {
        if is_asked.contains(&part.owned()) {
            marks.ask(part);
            marks.note_decided_there(part, line.decided(part));
        }
    }
    if place.is_some() {
        marks.ask(What::Folder);
        marks.note_decided_there(What::Folder, theirs.times.location_changed);
    }
    let mut differences: Vec<Difference> = rows(asked.iter().cloned())
        .into_iter()
        .filter_map(|(what, parts)| {
            let values = Both::of(sides.map(|entry| entry_row(entry, &what, &parts)));
            // Typing is one part with several rows, and only some of them
            // differ.
            let held = sides.map(|entry| typing_held(entry.autotype.as_ref(), &what));
            let values = match &held {
                [Some(here), Some(there)] if here == there => return None,
                [Some(here), Some(there)] => told_apart(values, [here, there]),
                _ => values,
            };
            Some(Difference { what, values })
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
    let is_kept = |part: &Part<&str>| {
        let from = match mix.picks.get(&part.owned()) {
            Some(Side::Remote) => &there,
            _ => &here,
        };
        from.contains_key(part)
    };
    let every: BTreeSet<Part<&str>> = here.keys().chain(there.keys()).copied().collect();
    let files = every
        .iter()
        .filter(|part| matches!(part, Part::Attachment(_)));
    let files = files.filter(|part| is_kept(part)).count();
    let every = every.iter().map(|part| part.owned());
    let every: BTreeSet<Part<String>> = every.collect();
    let is_asked: HashSet<What> = differences.iter().map(|one| one.what.clone()).collect();
    for (what, parts) in rows(every) {
        if is_asked.contains(&what) {
            continue;
        }
        let from = parts.iter().find_map(|part| mix.picks.get(part).copied());
        let from = if from == Some(Side::Remote) {
            theirs
        } else {
            ours
        };
        let shown = match &mix.tags {
            Some(tags) if what == What::Tags => Shown::Names(tags.clone()),
            // Each side can have added one.
            _ if what == What::Attachments => Shown::Attachments {
                count: files,
                differing: Vec::new(),
            },
            _ => entry_row(from, &what, &[]),
        };
        if shown != Shown::NotSet {
            settled.push((what, shown));
        }
    }
    settled.sort_by(|one, other| one.0.cmp(&other.0));

    let mut stays = |loses| why.is_some() && stays(sides, loses, &mix, contents);
    let other_stays = Both {
        here: stays(Side::Local),
        there: stays(Side::Remote),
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
        other_stays,
        parts: asked,
        marks,
    })
}

/// What an entry holds apart from its looks. Whether it goes or stays has
/// nothing to do with a star, and nothing with the folder it is in.
fn without_looks<'a>(entry: &'a EntryRef<'_>, contents: &mut Contents) -> Parts<'a> {
    let mut held = parts(entry, contents);
    held.retain(|part, _| !matches!(part, Part::Tags | Part::Icon));
    held
}

/// The question about something one side has changed and the other one has
/// deleted for good.
pub(super) fn about_deleted(
    [local, remote]: [&Database; 2],
    gone: &Gone,
    to_trash: bool,
    contents: &mut [Contents; 2],
) -> Option<Question> {
    let Fate::Asked(news) = gone.fate else {
        return None;
    };
    let (holder, contents) = match gone.on {
        Side::Remote => (local, &mut contents[0]),
        Side::Local => (remote, &mut contents[1]),
    };
    let deletion = |times: &Times, entries| Deletion {
        on: gone.on,
        at: Some(gone.at),
        is_changed: news.version,
        is_moved: news.place,
        changed: told(
            if news.version || matches!(gone.item, Item::Entry(_)) && !news.place {
                times.last_modification
            } else {
                times.location_changed
            },
        ),
        to_trash,
        entries,
    };
    // The version of the side that has it, and the deletion on the other one.
    let mut marks = Marks::default();
    let has_it = other_side(gone.on);
    marks.note(gone.on, "deleted", gone.at);
    marks.ask("deleted");
    let (above, answered) = match gone.item {
        Item::Folder(id) => {
            let folder = holder.group(id)?;
            (folder.parent()?.id(), Answered::of_folder(&folder))
        }
        Item::Entry(id) => {
            let entry = holder.entry(id)?;
            (entry.parent().id(), Answered::of_entry(&entry))
        }
    };
    marks.note(has_it, What::Folder, above.uuid());
    if has_it == Side::Remote {
        marks.note_decided_there("deleted", answered.given);
    }
    let (name, folders, settled, deleted) = match gone.item {
        Item::Folder(id) => {
            let folder = holder.group(id)?;
            let entries = entries_below(&folder, contents);
            marks.note(has_it, "entries", &entries);
            marks.ask("entries");
            (
                folder.name.clone(),
                way_to(holder, above),
                Vec::new(),
                deletion(&folder.times, entries.len()),
            )
        }
        Item::Entry(id) => {
            let entry = holder.entry(id)?;
            for (part, held) in without_looks(&entry, contents) {
                marks.note(has_it, part, held);
                marks.ask(part);
            }
            let held = parts(&entry, contents);
            let mut settled = vec![(What::Folder, Shown::Folder(way_to(holder, above)))];
            settled.extend(rows(held.keys().map(|part| part.owned())).into_iter().map(
                |(what, parts)| {
                    let shown = entry_row(&entry, &what, &parts);
                    (what, shown)
                },
            ));
            settled.sort_by(|one, other| one.0.cmp(&other.0));
            (
                entry.get(fields::TITLE).unwrap_or_default().to_string(),
                way_to(holder, above),
                settled,
                deletion(&entry.times, 1),
            )
        }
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
        parts: Vec::new(),
        marks,
    })
}

/// The entries in a folder and in the ones below it, each with a number for
/// what it holds.
fn entries_below(folder: &GroupRef<'_>, contents: &mut Contents) -> Vec<(Uuid, u64)> {
    let entries = folder.entries();
    let mut below: Vec<_> = entries
        .map(|entry| (entry.id().uuid(), mark(without_looks(&entry, contents))))
        .collect();
    for folder in folder.groups() {
        below.extend(entries_below(&folder, contents));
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
    type Row = (What, fn(&GroupRef<'_>) -> Shown);
    let rows: [Row; 9] = [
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
    let (mut differences, mut settled) = (Vec::new(), Vec::new());
    let mut marks = Marks::default();
    for (what, shown) in rows {
        let values = Both::of(sides.map(shown));
        // What a page does not say: the keys behind the dots, and what is in
        // the data of other programs.
        let held = sides.map(|folder| match what {
            What::TypingSequence => folder.default_autotype_sequence.clone().unwrap_or_default(),
            What::OtherPrograms => format!("{:?}", compared_custom_data(&folder.custom_data)),
            _ => String::new(),
        });
        let differs = values.here != values.there || held[0] != held[1];
        for (side, held) in [(Side::Local, &held[0]), (Side::Remote, &held[1])] {
            marks.note(side, &what, (values.on(side), held));
        }
        let values = match what {
            What::TypingSequence => told_apart(values, [&held[0], &held[1]]),
            _ => values,
        };
        if differs && content.is_some() {
            marks.ask(&what);
            marks.note_decided_there(&what, theirs.times.last_modification);
            differences.push(Difference { what, values });
        } else if values.here != Shown::NotSet && !differs {
            settled.push((what, values.here));
        }
    }
    for (side, folder) in [(Side::Local, ours), (Side::Remote, theirs)] {
        let above = folder.parent().map(|above| above.id().uuid());
        marks.note(side, What::Folder, above.unwrap_or_default());
    }
    if place.is_some() {
        marks.ask(What::Folder);
        marks.note_decided_there(What::Folder, theirs.times.location_changed);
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
        parts: Vec::new(),
        marks,
    }
}

pub(super) fn setting_of(field: &MetaField) -> Setting {
    match field {
        MetaField::Name => Setting::Name,
        MetaField::Description => Setting::Description,
        MetaField::DefaultUsername => Setting::DefaultUser,
        MetaField::RecycleBin => Setting::Trash,
        MetaField::EntryTemplatesGroup => Setting::Templates,
        MetaField::Settings => Setting::Rest,
        MetaField::CustomData(key) => Setting::OtherProgram(key.as_str().into()),
        MetaField::CustomIcon(id) => Setting::IconName(id.uuid()),
    }
}

/// The question about one setting of the vault. `is_open` if somebody was
/// asked about it before.
pub(super) fn about_setting(sides: [&Database; 2], field: &MetaField, is_open: bool) -> Question {
    let setting = setting_of(field);
    let times = sides.map(|db| told(super::meta_clock(db, field)));
    type Row = (What, fn(&Database) -> Shown);
    let rows: Vec<Row> = match field {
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
    // An icon or a value of another program is asked about as it is.
    let is_one_value = rows.is_empty();
    let mut differences: Vec<Difference> = rows
        .into_iter()
        .map(|(what, shown)| Difference {
            what,
            values: Both::of(sides.map(shown)),
        })
        .collect();
    let name = match field {
        MetaField::CustomIcon(id) => {
            let named = sides.map(|db| {
                let icon = db.custom_icon(*id);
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
    // What a page does not say: the value another program keeps.
    let held = |db: &Database| match field {
        MetaField::CustomData(key) => {
            let item = db.meta.custom_data.get(key);
            match item.and_then(|item| item.value.as_ref()) {
                Some(CustomDataValue::String(text)) => mark(text),
                Some(CustomDataValue::Binary(bytes)) => mark(bytes),
                None => 0,
            }
        }
        _ => 0,
    };
    let mut marks = Marks::default();
    for one in &differences {
        for (side, db) in [(Side::Local, sides[0]), (Side::Remote, sides[1])] {
            marks.note(side, &one.what, (one.values.on(side), held(db)));
        }
    }
    differences.retain(|one| one.values.here != one.values.there || is_one_value);
    for one in &differences {
        marks.ask(&one.what);
        marks.note_decided_there(&one.what, times[1]);
    }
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
        parts: Vec::new(),
        marks,
    }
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
