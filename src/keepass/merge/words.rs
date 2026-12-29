//! What the rows of a question between two versions are called, and the words
//! in their values.
//!
//! A person reads them in their language. The command line tool prints the
//! names of the rows as well, and what it prints is an interface: there they
//! keep the English words of [`FieldName::in_english`], whatever the screen
//! calls them. It prints no value.

use std::borrow::Cow;

use keepass::db::fields;
use uuid::Uuid;

use super::Side;
use crate::i18n::{current_language, fmt::integer};
use crate::{tp, tr};

/// What a row is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldName {
    Title,
    Username,
    Password,
    Url,
    Notes,
    Tags,
    Otp,
    AdditionalFields,
    Attachments,
    ProtectedFields,
    Expires,
    EntrySettings,
    Location,
    Name,
    Icon,
    AutoTypeSequence,
    AutoTypeEnabled,
    Searchable,
    PluginData,
    /// One key of the vault's own plugin data.
    PluginDataOf(String),
    DatabaseName,
    Description,
    DefaultUsername,
    RecycleBin,
    TemplatesGroup,
    HistoryEntries,
    HistorySize,
    HistoryDays,
    Color,
    KeyChangeReminder,
    KeyChangeEnforcement,
    /// The name of a custom icon, by its id.
    IconName(String),
}

impl FieldName {
    /// For the command line tool and the plan it hashes. These never change.
    pub fn in_english(&self) -> Cow<'static, str> {
        let name = match self {
            Self::Title => "Title",
            Self::Username => "Username",
            Self::Password => "Password",
            Self::Url => "URL",
            Self::Notes => "Notes",
            Self::Tags => "Tags",
            Self::Otp => "OTP",
            Self::AdditionalFields => "Additional fields",
            Self::Attachments => "Attachments",
            Self::ProtectedFields => "Protected fields",
            Self::Expires => "Expires",
            Self::EntrySettings => "Entry settings",
            Self::Location => "Location",
            Self::Name => "Name",
            Self::Icon => "Icon",
            Self::AutoTypeSequence => "Auto-Type sequence",
            Self::AutoTypeEnabled => "Auto-Type enabled",
            Self::Searchable => "Searchable",
            Self::PluginData => "Plugin data",
            Self::PluginDataOf(key) => return format!("Plugin data \"{key}\"").into(),
            Self::DatabaseName => "Database name",
            Self::Description => "Description",
            Self::DefaultUsername => "Default username",
            Self::RecycleBin => "Recycle bin",
            Self::TemplatesGroup => "Entry templates group",
            Self::HistoryEntries => "History entries kept",
            Self::HistorySize => "History size kept",
            Self::HistoryDays => "Days of history kept",
            Self::Color => "Colour",
            Self::KeyChangeReminder => "Key change reminder",
            Self::KeyChangeEnforcement => "Key change enforcement",
            Self::IconName(id) => return format!("Icon name ({id})").into(),
        };
        name.into()
    }

    /// For the screen.
    pub fn shown(&self) -> String {
        match self {
            Self::Title => tr!("save.two_versions.field.title"),
            Self::Username => tr!("save.two_versions.field.username"),
            Self::Password => tr!("save.two_versions.field.password"),
            Self::Url => tr!("save.two_versions.field.address"),
            Self::Notes => tr!("save.two_versions.field.notes"),
            Self::Tags => tr!("save.two_versions.field.tags"),
            Self::Otp => tr!("glossary.one_time_code"),
            Self::AdditionalFields => tr!("save.two_versions.field.additional"),
            Self::Attachments => tr!("save.two_versions.field.attachments"),
            Self::ProtectedFields => tr!("save.two_versions.field.protected"),
            Self::Expires => tr!("save.two_versions.field.expires"),
            Self::EntrySettings => tr!("save.two_versions.field.entry_settings"),
            Self::Location => tr!("save.two_versions.field.location"),
            Self::Name => tr!("save.two_versions.field.name"),
            Self::Icon => tr!("save.two_versions.field.icon"),
            Self::AutoTypeSequence => tr!("save.two_versions.field.auto_type_sequence"),
            Self::AutoTypeEnabled => tr!("save.two_versions.field.auto_type"),
            Self::Searchable => tr!("save.two_versions.field.searchable"),
            Self::PluginData => tr!("save.two_versions.field.plugin_data"),
            Self::PluginDataOf(key) => {
                tr!("save.two_versions.field.plugin_data_of", key = key)
            }
            Self::DatabaseName => tr!("save.two_versions.field.vault_name"),
            Self::Description => tr!("save.two_versions.field.description"),
            Self::DefaultUsername => tr!("save.two_versions.field.default_username"),
            Self::RecycleBin => tr!("glossary.trash"),
            Self::TemplatesGroup => tr!("save.two_versions.field.templates"),
            Self::HistoryEntries => tr!("save.two_versions.field.history_entries"),
            Self::HistorySize => tr!("save.two_versions.field.history_size"),
            Self::HistoryDays => tr!("save.two_versions.field.history_days"),
            Self::Color => tr!("save.two_versions.field.color"),
            Self::KeyChangeReminder => tr!("save.two_versions.field.key_reminder"),
            Self::KeyChangeEnforcement => tr!("save.two_versions.field.key_required"),
            // Its values say which one is meant. An id says nothing to anyone.
            Self::IconName(_) => tr!("save.two_versions.field.icon_name"),
        }
        .to_string()
    }
}

/// So that a test can say which row it means in one word.
#[cfg(test)]
impl PartialEq<&str> for FieldName {
    fn eq(&self, other: &&str) -> bool {
        self.in_english() == *other
    }
}

impl Side {
    /// `value`, with the side it is from, where nothing else tells the two
    /// apart. Free of anything derived from what a row hides: a digest of that
    /// would be an oracle against exactly that.
    pub fn told_apart(self, value: &str) -> String {
        let side = match self {
            Self::Local => tr!("save.two_versions.value.your_version"),
            Self::Remote => tr!("save.two_versions.value.other_version"),
        };
        match value {
            "" => side.to_string(),
            value => format!("{value} · {side}"),
        }
    }
}

/// The name of a field as an entry has it in the file. A person knows the
/// standard ones by the names of their rows, the others by what they typed.
pub(super) fn field_in_the_file(key: &str) -> String {
    match key {
        fields::TITLE => FieldName::Title.shown(),
        fields::USERNAME => FieldName::Username.shown(),
        fields::PASSWORD => FieldName::Password.shown(),
        fields::URL => FieldName::Url.shown(),
        fields::NOTES => FieldName::Notes.shown(),
        fields::OTP => FieldName::Otp.shown(),
        key => key.to_string(),
    }
}

/// One after the other, or that there is none.
pub(super) fn list(items: impl IntoIterator<Item = String>) -> String {
    let items: Vec<String> = items.into_iter().collect();
    match items.is_empty() {
        true => none(),
        false => items.join(", "),
    }
}

/// Nobody has set it. Something else than an empty text.
pub(super) fn not_set() -> String {
    tr!("save.two_versions.value.not_set").to_string()
}

/// A secret, or a text that may be one, by how long it is.
pub(crate) fn hidden(characters: usize) -> String {
    tp!("save.two_versions.value.characters", characters).to_string()
}

pub(super) fn hidden_bytes(bytes: usize) -> String {
    tp!("save.two_versions.value.bytes", bytes).to_string()
}

pub(super) fn attachments(count: usize) -> String {
    match count {
        0 => none(),
        count => tp!("save.two_versions.value.attachments", count).to_string(),
    }
}

pub(super) fn none() -> String {
    tr!("save.two_versions.value.nothing").to_string()
}

pub(super) fn never() -> String {
    tr!("save.two_versions.value.never").to_string()
}

/// Where the folders of the vault begin.
pub(super) fn top_level() -> String {
    tr!("save.two_versions.value.top_level").to_string()
}

fn unnamed_folder() -> String {
    tr!("save.two_versions.value.unnamed_folder").to_string()
}

pub(super) fn no_folder() -> String {
    tr!("save.two_versions.value.no_folder").to_string()
}

/// The names of folders one inside the other, the outermost first. That one is
/// the vault itself and often has no name, so it is no step of its own then.
fn steps<'a>(folders: impl Iterator<Item = &'a str>) -> Vec<Cow<'a, str>> {
    folders
        .enumerate()
        .filter_map(|(depth, name)| match (depth, name) {
            (0, "") => None,
            (_, "") => Some(unnamed_folder().into()),
            (_, name) => Some(name.into()),
        })
        .collect()
}

/// Folders one inside the other in one text, with all of their names.
pub(super) fn place(folders: &[String]) -> String {
    let steps = steps(folders.iter().map(String::as_str));
    match steps.is_empty() {
        true => top_level(),
        false => steps.join(" > "),
    }
}

/// `name`, or that there is none, with the id that tells two of them apart.
pub(super) fn folder(name: &str, id: Uuid) -> String {
    if name.is_empty() {
        format!("{} ({id})", unnamed_folder())
    } else {
        name.to_string()
    }
}

pub(super) fn yes_or_no(value: bool) -> String {
    match value {
        true => tr!("save.two_versions.value.answer_yes"),
        false => tr!("save.two_versions.value.answer_no"),
    }
    .to_string()
}

pub(super) fn on_or_off(value: bool) -> String {
    match value {
        true => tr!("save.two_versions.value.turned_on"),
        false => tr!("save.two_versions.value.turned_off"),
    }
    .to_string()
}

/// A setting that a folder can leave to the one above it.
pub(super) fn inherited(value: Option<bool>) -> String {
    match value {
        Some(value) => yes_or_no(value),
        None => tr!("save.two_versions.value.inherited").to_string(),
    }
}

/// Whether the trash is used, and the folder that is it.
pub(super) fn trash(on: bool, folder: Option<String>) -> String {
    format!("{}, {}", on_or_off(on), folder.unwrap_or_else(no_folder))
}

/// How many or how much a vault keeps, `None` for all of it. It is the limit
/// that applies, so a file that names none shows the one of the format.
pub(super) fn limit(value: Option<usize>, unit: impl Fn(u64) -> String) -> String {
    match value {
        Some(value) => unit(value as u64),
        None => tr!("save.two_versions.value.unlimited").to_string(),
    }
}

/// Text from the file as it is, or in quotes where a person could take it for
/// something else: a line break, a space at an end, nothing at all. Text that
/// has quotes itself gets them too, so no two texts read alike.
pub(super) fn on_one_line(text: &str) -> String {
    let quoted = format!("{text:?}");
    let is_plain = quoted[1..quoted.len() - 1] == *text && text.trim() == text;
    if is_plain && !text.is_empty() {
        text.to_owned()
    } else {
        quoted
    }
}

pub(super) fn count(value: u64) -> String {
    integer(value, current_language())
}

/// Exact, because two sizes that differ may not read alike.
pub(super) fn size(bytes: u64) -> String {
    const KIB: u64 = 1024;
    let (value, unit) = match bytes {
        0 => (0, "B"),
        bytes if bytes.is_multiple_of(KIB * KIB) => (bytes / (KIB * KIB), "MiB"),
        bytes if bytes.is_multiple_of(KIB) => (bytes / KIB, "KiB"),
        bytes => (bytes, "B"),
    };
    format!("{} {unit}", count(value))
}

/// A number below zero switches it off.
pub(super) fn days<T: TryInto<usize>>(value: Option<T>) -> String {
    match value.map(TryInto::try_into) {
        None => not_set(),
        Some(Ok(days)) => tp!("save.two_versions.value.days", days).to_string(),
        Some(Err(_)) => never(),
    }
}

pub(super) fn built_in_icon(number: usize) -> String {
    tr!("save.two_versions.value.built_in_icon", number = number).to_string()
}

pub(super) fn own_image(name: Option<&str>) -> String {
    match name {
        Some(name) => tr!("save.two_versions.value.own_image_named", name = name),
        None => tr!("save.two_versions.value.own_image"),
    }
    .to_string()
}

pub(super) fn default_icon() -> String {
    tr!("save.two_versions.value.default_icon").to_string()
}

/// A setting of an entry that has no row of its own. They share one, each on
/// a line.
pub(super) enum Setting {
    AutoType,
    PluginData,
    Icon,
    TextColor,
    Background,
    AddressOverride,
    PasswordCheck,
}

impl Setting {
    pub(super) fn with(&self, value: &str) -> String {
        let name = match self {
            Self::AutoType => tr!("save.two_versions.field.auto_type"),
            Self::PluginData => tr!("save.two_versions.field.plugin_data"),
            Self::Icon => tr!("save.two_versions.field.icon"),
            Self::TextColor => tr!("save.two_versions.field.text_color"),
            Self::Background => tr!("save.two_versions.field.background"),
            Self::AddressOverride => tr!("save.two_versions.field.address_override"),
            Self::PasswordCheck => tr!("save.two_versions.field.password_check"),
        };
        format!("{name}: {value}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, shown_in};

    /// Scripts read these names, and the plan a person confirms in the
    /// terminal is hashed from them.
    #[test]
    fn the_command_line_keeps_its_names_whatever_the_screen_says() {
        let names = [
            (FieldName::Title, "Title"),
            (FieldName::Username, "Username"),
            (FieldName::Password, "Password"),
            (FieldName::Url, "URL"),
            (FieldName::Notes, "Notes"),
            (FieldName::Tags, "Tags"),
            (FieldName::Otp, "OTP"),
            (FieldName::AdditionalFields, "Additional fields"),
            (FieldName::Attachments, "Attachments"),
            (FieldName::ProtectedFields, "Protected fields"),
            (FieldName::Expires, "Expires"),
            (FieldName::EntrySettings, "Entry settings"),
            (FieldName::Location, "Location"),
            (FieldName::Name, "Name"),
            (FieldName::Icon, "Icon"),
            (FieldName::AutoTypeSequence, "Auto-Type sequence"),
            (FieldName::AutoTypeEnabled, "Auto-Type enabled"),
            (FieldName::Searchable, "Searchable"),
            (FieldName::PluginData, "Plugin data"),
            (FieldName::PluginDataOf("a".into()), "Plugin data \"a\""),
            (FieldName::DatabaseName, "Database name"),
            (FieldName::Description, "Description"),
            (FieldName::DefaultUsername, "Default username"),
            (FieldName::RecycleBin, "Recycle bin"),
            (FieldName::TemplatesGroup, "Entry templates group"),
            (FieldName::HistoryEntries, "History entries kept"),
            (FieldName::HistorySize, "History size kept"),
            (FieldName::HistoryDays, "Days of history kept"),
            (FieldName::Color, "Colour"),
            (FieldName::KeyChangeReminder, "Key change reminder"),
            (FieldName::KeyChangeEnforcement, "Key change enforcement"),
            (FieldName::IconName("1".into()), "Icon name (1)"),
        ];
        for language in Language::ALL {
            shown_in::with(language, || {
                for (name, printed) in &names {
                    assert_eq!(name.in_english(), *printed);
                }
            });
        }
    }

    #[test]
    fn a_person_reads_the_question_in_their_language() {
        let said = || {
            [
                FieldName::Username.shown(),
                FieldName::PluginDataOf("browser".into()).shown(),
                not_set(),
                hidden(1),
                hidden(1200),
                attachments(0),
                attachments(2),
                trash(true, None),
                inherited(None),
                size(6 * 1024 * 1024),
                days(Some(1)),
                days(Some(-1)),
                Setting::PasswordCheck.with(&yes_or_no(false)),
                Side::Remote.told_apart(&hidden(8)),
            ]
        };
        assert_eq!(
            shown_in::with(Language::English, said),
            [
                "Username",
                "Plugin data: browser",
                "(not set)",
                "••• (1 character)",
                "••• (1,200 characters)",
                "None",
                "2 attachments",
                "On, no folder",
                "As in the folder above",
                "6 MiB",
                "1 day",
                "Never",
                "Check the password: No",
                "••• (8 characters) · the other version",
            ]
        );
        assert_eq!(
            shown_in::with(Language::German, said),
            [
                "Benutzername",
                "Plugin-Daten: browser",
                "(nicht gesetzt)",
                "••• (1 Zeichen)",
                "••• (1.200 Zeichen)",
                "Keine",
                "2 Anhänge",
                "An, kein Ordner",
                "Wie im Ordner darüber",
                "6 MiB",
                "1 Tag",
                "Nie",
                "Passwort prüfen: Nein",
                "••• (8 Zeichen) · die andere Fassung",
            ]
        );
    }

    /// What an address says is read as it is, and one that could pass for
    /// something else is in quotes. No two of them read alike.
    #[test]
    fn text_from_the_file_stays_on_one_line() {
        assert_eq!(on_one_line("cmd://open a"), "cmd://open a");
        let odd = [
            "",
            "\"\"",
            " ",
            "a ",
            "a\nb",
            "\"a\\nb\"",
            "a\u{2028}b",
            "a\u{2029}b",
            "a\u{202e}b",
        ];
        let shown = odd.map(on_one_line);
        for (at, one) in shown.iter().enumerate() {
            assert!(one.starts_with('"') && one.ends_with('"'), "{one}");
            assert!(one.is_ascii() && !one.contains('\n'), "{one}");
            assert!(!shown[at + 1..].contains(one), "{one} twice");
        }
    }

    /// Two limits that differ never read alike.
    #[test]
    fn a_size_is_exact() {
        let sizes = [0, 1, 1023, 1024, 1025, 1024 * 1024, 1024 * 1024 + 1];
        let shown = sizes.map(size);
        assert_eq!(shown[3], "1 KiB");
        assert_eq!(shown[4], "1,025 B");
        for (at, one) in shown.iter().enumerate() {
            assert!(!shown[at + 1..].contains(one), "{one} twice");
        }
    }
}
