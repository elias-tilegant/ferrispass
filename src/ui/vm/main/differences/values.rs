//! What a difference is called, and how the value of one side is said.
//!
//! The model hands over values and no words. A secret stays there: from here
//! on it is only known that there is one.

use chrono::{DateTime, Local};
use gpui::SharedString;

use super::super::detail::label_elsewhere;
use super::super::named::enumerated;
use super::super::names;
use super::{Other, on};
use crate::domain::CustomField;
use crate::i18n::{current_language, fmt};
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Both, Difference, Shown, Thing, What};
use crate::{tp, tr};

/// So many tags, files or windows of one side have their name on the page.
const NAMED: usize = 5;

/// What one side holds.
#[derive(Clone, PartialEq, Eq)]
pub enum Value {
    Words(SharedString),
    /// A note, with its line breaks.
    Lines(SharedString),
    /// Covered until somebody asks to see it.
    Secret,
    /// The one-time code of this side, as it runs. Its key is never shown:
    /// whoever sees it has the code for good.
    Code,
}

/// What a difference is called.
pub(super) fn name(what: &What, thing: &Thing) -> SharedString {
    match what {
        What::Folder => tr!("versions.part.folder"),
        What::Password => tr!("editor.label.password"),
        What::OneTimeKey => tr!("differences.field.one_time_key"),
        What::Passkey => tr!("versions.part.passkey"),
        What::Name if matches!(thing, Thing::Entry(_)) => tr!("versions.part.title"),
        What::Name => tr!("save.two_versions.field.name"),
        What::User => tr!("editor.label.user"),
        What::Website => tr!("editor.label.website"),
        What::Notes => tr!("editor.label.notes"),
        What::Expires => tr!("versions.part.expires"),
        What::Tags => tr!("editor.label.tags"),
        What::Own(key) => label_elsewhere(key),
        What::Attachments => tr!("save.two_versions.field.attachments"),
        What::Icon => tr!("versions.part.icon"),
        What::TypingOn => tr!("save.two_versions.field.auto_type"),
        What::TypingSequence => tr!("save.two_versions.field.auto_type_sequence"),
        What::TypingWindows => tr!("differences.field.windows"),
        What::TypingInTwoWays => tr!("differences.field.two_ways"),
        What::TextColor => tr!("save.two_versions.field.text_color"),
        What::BackgroundColor => tr!("save.two_versions.field.background"),
        What::OtherUrl => tr!("save.two_versions.field.address_override"),
        What::PasswordQuality => tr!("save.two_versions.field.password_check"),
        What::Searchable => tr!("save.two_versions.field.searchable"),
        What::OtherPrograms => tr!("differences.field.other_programs"),
        What::Description => tr!("save.two_versions.field.description"),
        What::DefaultUser => tr!("save.two_versions.field.default_username"),
        What::TrashOn => tr!("differences.field.trash"),
        What::TrashFolder => tr!("differences.field.trash_folder"),
        What::TemplatesFolder => tr!("save.two_versions.field.templates"),
        What::EarlierVersions => tr!("save.two_versions.field.history_entries"),
        What::EarlierVersionsSize => tr!("save.two_versions.field.history_size"),
        What::EarlierVersionsDays => tr!("save.two_versions.field.history_days"),
        What::Color => tr!("save.two_versions.field.color"),
        What::HiddenFields => tr!("differences.field.hidden_fields"),
        What::KeyReminderDays => tr!("save.two_versions.field.key_reminder"),
        What::KeyForcedDays => tr!("save.two_versions.field.key_required"),
    }
}

/// Both sides of one difference. Where they would read the same, the other
/// side says that it is not the same: what differs can be a blank at the end,
/// a part of an address nobody sees, or something nobody can read.
pub(super) fn both(difference: &Difference, other: Other, now: DateTime<Local>) -> Both<Value> {
    let Difference { what, values } = difference;
    let here = value(what, &values.here, now);
    let there = value(what, &values.there, now);
    let reads = |value: &Value| matches!(value, Value::Words(_) | Value::Lines(_));
    if !reads(&here) || here != there {
        return Both { here, there };
    }
    let on = on(other, Side::Local);
    let differs = |value| tr!("differences.value.reads_the_same", value = value, on = on);
    let there = match there {
        Value::Words(words) => Value::Words(differs(words)),
        Value::Lines(lines) => Value::Lines(differs(lines)),
        Value::Secret | Value::Code => there,
    };
    Both { here, there }
}

/// What one side holds, as the page says it.
pub(super) fn value(what: &What, shown: &Shown, now: DateTime<Local>) -> Value {
    let is_there = matches!(
        what,
        What::OneTimeKey | What::Passkey | What::OtherPrograms | What::Attachments
    );
    Value::Words(match shown {
        Shown::NotSet if is_there => tr!("differences.value.not_there"),
        Shown::NotSet => tr!("differences.value.not_set"),
        Shown::Text(_) if *what == What::OneTimeKey => return Value::Code,
        Shown::Text(text) if text.is_hidden() => return Value::Secret,
        Shown::Text(text) => return text_value(what, text.reveal()),
        Shown::Time(at) => fmt::date_time(&at.and_utc().with_timezone(&now.timezone())).into(),
        Shown::Switch(true) => tr!("save.two_versions.value.turned_on"),
        Shown::Switch(false) => tr!("save.two_versions.value.turned_off"),
        Shown::AsAbove => tr!("save.two_versions.value.inherited"),
        Shown::Number(count) => number(what, *count),
        Shown::Size(bytes) => size(*bytes),
        Shown::Unlimited => tr!("save.two_versions.value.unlimited"),
        Shown::Folder(way) => folder(way),
        Shown::Names(all) => named(all.iter().map(|name| text(name)), all.len()),
        Shown::Attachments { count, differing } => attachments(*count, differing),
        Shown::StandardIcon => tr!("save.two_versions.value.default_icon"),
        Shown::BuiltInIcon(number) => {
            tr!("save.two_versions.value.built_in_icon", number = number)
        }
        Shown::Picture(_) => tr!("save.two_versions.value.own_image"),
        Shown::Color([red, green, blue]) => format!("#{red:02X}{green:02X}{blue:02X}").into(),
        // In a form this app makes no code from.
        Shown::Present if *what == What::OneTimeKey => tr!("differences.value.set_up"),
        Shown::Present => tr!("differences.value.there"),
    })
}

/// A text the vault does not hide. It can be a secret all the same, as on the
/// page of the entry.
fn text_value(what: &What, value: &str) -> Value {
    let shown = match what {
        What::Website | What::OtherUrl => names::address(value),
        What::Notes | What::Description => {
            return names::notes(value).map_or_else(nothing_to_read, Value::Lines);
        }
        What::Own(key) => {
            let field = CustomField {
                key: key.clone(),
                value: value.to_string(),
                protected: false,
            };
            if names::is_secret(&field) {
                return Value::Secret;
            }
            Some(text(value))
        }
        _ => Some(text(value)),
    };
    shown.map_or(Value::Secret, Value::Words)
}

/// Whether it is an address the page can show, and so one it can open.
pub(super) fn is_an_address(shown: &Shown) -> bool {
    matches!(shown, Shown::Text(text) if !text.is_hidden() && names::address(text.reveal()).is_some())
}

/// There is something, and no sign of it can be shown.
fn nothing_to_read() -> Value {
    Value::Words(tr!("differences.value.there"))
}

fn text(value: &str) -> SharedString {
    names::some_name(value).unwrap_or_else(|| tr!("differences.value.there"))
}

fn number(what: &What, count: u64) -> SharedString {
    match what {
        What::EarlierVersions => tr!("differences.value.versions_each", count = written(count)),
        What::EarlierVersionsDays | What::KeyReminderDays | What::KeyForcedDays => {
            let count = usize::try_from(count).unwrap_or(usize::MAX);
            tp!("save.two_versions.value.days", count)
        }
        _ => written(count).into(),
    }
}

fn written(count: u64) -> String {
    fmt::integer(count, current_language())
}

/// Rounded up, so that nothing is as large as none.
fn size(bytes: u64) -> SharedString {
    const KILO: u64 = 1_000;
    let kilobytes = bytes.div_ceil(KILO);
    if kilobytes < KILO {
        format!("{} KB", written(kilobytes)).into()
    } else {
        format!("{} MB", written(kilobytes.div_ceil(KILO))).into()
    }
}

fn folder(way: &[String]) -> SharedString {
    let Some((last, above)) = way.split_last() else {
        return tr!("save.two_versions.value.top_level");
    };
    let named = |name: &String| {
        names::some_name(name).unwrap_or_else(|| tr!("save.two_versions.value.unnamed_folder"))
    };
    // The folder itself, and the one it is in: two folders of one name are
    // told apart by that.
    match above.last() {
        Some(parent) => format!("{} / {}", named(parent), named(last)).into(),
        None => named(last),
    }
}

fn attachments(count: usize, differing: &[(String, usize)]) -> SharedString {
    if differing.is_empty() {
        return match count {
            0 => tr!("differences.value.not_there"),
            count => tp!("save.two_versions.value.attachments", count),
        };
    }
    let files = differing.iter().map(|(name, bytes)| {
        let name = names::some_name(name).unwrap_or_else(|| tr!("versions.unnamed_file"));
        tr!(
            "differences.value.file",
            name = name,
            size = size(*bytes as u64)
        )
    });
    named(files, differing.len())
}

fn named(all: impl Iterator<Item = SharedString>, count: usize) -> SharedString {
    enumerated(all.take(NAMED).collect(), count.saturating_sub(NAMED))
        .unwrap_or_else(|| tr!("differences.value.not_set"))
}
