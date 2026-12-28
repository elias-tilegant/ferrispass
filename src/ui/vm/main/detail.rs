//! The page of an entry: what it is, what it can do, and what is written
//! down about it.
//!
//! The page says that there is a password, a one-time code or a protected
//! field, and never what it is. The view reads a value by the entry's key
//! while it draws or copies it ([`FieldId`] says which), and drops it. Notes
//! are kept here: they are what the page is for.
//!
//! What has no source in the data is not here: who else can read the entry,
//! what a program's window was remembered as, or that a colleague changed
//! the password.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::hash::{BuildHasher as _, Hash, Hasher, RandomState};
use std::sync::LazyLock;
use std::time::Duration;

use chrono::{DateTime, Days, Local, TimeZone};
use gpui::SharedString;

use super::differences::Undecided;
use super::files::FileLines;
use super::index::{Index, Indexed, ListKind, SignInField, opens_as_website};
use super::landscape::{self, System, SystemRole};
use super::named;
use super::rows::{Expiry, expiry};
use super::{EntryKey, names, words};
use crate::app::editor::{guess_words, month_text};
use crate::app::kinds::{
    self, KEY_CVV, KEY_HOLDER, KEY_NUMBER, KEY_PIN, KEY_REMOTE_CLIENT, KEY_SSID, Sid,
};
use crate::domain::web_address::{self, Unreadable};
use crate::domain::{CustomField, FaviconImage, VaultEntry, field, said, whole as looked_at};
use crate::i18n::{current_language, fmt};
use crate::keepass::{EntryField, Guess, SaveTrouble, VersionPart};
use crate::launch::sap::{
    KEY_CLIENT, KEY_HOST, KEY_INSTANCE, KEY_USER, client_of, refusal, user_field,
};
use crate::launch::{self, LaunchError};
use crate::ui::ds::components::main_window::TileLetter;
use crate::ui::vm::save::{self, InTheBar};
use crate::{tp, tr};

/// Whether SAP GUI is on this Mac. Nothing in the app looks for it yet, so
/// the caller says what it knows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SapGui {
    #[default]
    Unknown,
    Installed,
    Missing,
}

/// What a button of the page does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    /// Signs in to the SAP system through SAP GUI.
    SignIn,
    OpenWebsite,
    /// Types user and password into the program of a remote access.
    TypeIntoProgram,
    /// Types into another app that is chosen first.
    TypeIn,
    CopyPassword,
    CopyCardNumber,
    /// Opens the editor at what is missing.
    Complete,
    /// Puts an entry in the trash back where it was.
    Restore,
    DeleteForever,
    /// Takes the question before a production system back.
    Cancel,
}

/// Why a button does not do what it says when it is pressed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lacks {
    Fields(Vec<SignInField>),
    /// There is a sign in this field that the launch file cannot carry.
    Refused(EntryField),
    /// There is more in this field than anybody reads before a launch.
    TooLong(EntryField),
    SapGui,
}

/// The one large button of the page.
#[derive(Clone, PartialEq, Eq)]
pub struct MainAction {
    pub does: Does,
    pub label: SharedString,
    /// The button cannot act at all.
    pub lacks: Option<Lacks>,
    /// The line under the button that says why.
    pub reason: Option<SharedString>,
}

impl MainAction {
    /// Copper, with the Return key on it. Otherwise the button is neutral,
    /// never grayed out, and the line under it says why.
    pub fn takes_return(&self) -> bool {
        self.lacks.is_none()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct SecondAction {
    pub does: Does,
    pub label: SharedString,
}

/// The question before the first sign-in to a production system, in the words
/// of quick access: "Production: press ⏎ again to sign in", "NHP 100 as
/// N.WEISS".
#[derive(Clone, PartialEq, Eq)]
pub struct ProductionQuestion {
    /// The word before the sentence, which stands where labels do.
    pub word: SharedString,
    pub asks: SharedString,
    /// The system with its client, and the user who signs in. Where the
    /// field with that user is hidden it says that and names nobody.
    pub about: SharedString,
    /// The question for VoiceOver, with whose system it is. On the screen the
    /// lines above the button say that.
    pub says: SharedString,
}

/// The last save of the vault failed, and its changes are in memory only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unsaved {
    pub trouble: SaveTrouble,
    /// The next try is running. The sentence stays meanwhile, and the button
    /// waits in its place.
    pub trying: bool,
    /// The file is gone, and FerrisPass can make it again. Only the sheet has
    /// the button for that.
    pub can_make_the_file_again: bool,
    /// All of the changes are in an encrypted copy too.
    pub copied: bool,
    /// Something is typed into the entry that the vault does not have, and so
    /// neither has the copy. Only the form of an entry knows.
    pub something_is_typed: bool,
    /// An entry with such changes waits for its editor, as after a lock.
    pub an_entry_waits: bool,
    /// Such an entry does not come back once the changes are discarded, see
    /// [`NotWritten::a_discard_takes_the_entry`].
    ///
    /// [`NotWritten::a_discard_takes_the_entry`]:
    ///     crate::app::NotWritten::a_discard_takes_the_entry
    pub a_discard_takes_the_entry: bool,
}

impl Unsaved {
    /// Whether the way out is somewhere else: the question about two versions,
    /// or the sheet with more to press than another save.
    pub fn leads_on(self) -> bool {
        self.can_make_the_file_again || save::leads_on(self.trouble)
    }

    /// Everything there is to say about it.
    pub fn in_full(self) -> SharedString {
        let text = save::not_saved(self.trouble, false);
        let is_unsaved = self.something_is_typed || self.an_entry_waits;
        let goes = is_unsaved && self.a_discard_takes_the_entry;
        match self.copied {
            true => text.once_copied(self.trouble, is_unsaved, goes).in_full(),
            false => text.in_full(),
        }
    }
}

/// The one notice the page has room for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    NotSaved(Unsaved),
    Password(Expiry),
}

impl Notice {
    /// Something is wrong, rather than about to be.
    pub fn is_trouble(self) -> bool {
        matches!(self, Self::NotSaved(_))
    }

    pub fn text(self) -> SharedString {
        match self {
            Self::NotSaved(unsaved) => unsaved.in_full(),
            Self::Password(Expiry::In(0)) => tr!("main.notice.expires_today"),
            Self::Password(Expiry::In(days)) => tp!("main.notice.expires_in", days),
            Self::Password(Expiry::Since(0)) => tr!("main.notice.expired_today"),
            Self::Password(Expiry::Since(days)) => tp!("main.notice.expired_since", days),
        }
    }

    /// The word of the notice's button, when it has one. A save that can
    /// never work is not offered again, with two versions of the same thing it
    /// is the way to the question, and where the file can be made again or only
    /// a copy helps it is the way to that.
    pub fn verb(self) -> Option<SharedString> {
        match self {
            Self::NotSaved(unsaved) if unsaved.leads_on() => {
                Some(InTheBar::of(unsaved.trouble).label())
            }
            Self::NotSaved(unsaved) => save::action(unsaved.trouble),
            Self::Password(_) => Some(tr!("main.notice.change_password")),
        }
    }
}

/// The remote access to sign in to first.
#[derive(Clone, PartialEq, Eq)]
pub struct FirstStep {
    pub key: EntryKey,
    pub name: SharedString,
}

/// Which value of an entry a field stands for, to read it by.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum FieldId {
    User,
    Password,
    Code,
    Address,
    /// A field the entry has besides these.
    Custom(CustomKey),
}

/// The key a field somebody added has in the vault.
///
/// The window looks up the lines of a page by their ids in every frame, and a
/// key in a file can have millions of letters. So a number stands for it that
/// is made once, from the whole key. It is another number with each start of
/// the app, so nobody can write two keys into a file that get the same one.
#[derive(Clone)]
pub struct CustomKey {
    key: SharedString,
    number: u64,
}

impl CustomKey {
    pub fn as_str(&self) -> &str {
        &self.key
    }

    /// What the page calls the field.
    pub fn label(&self) -> SharedString {
        field_name(&self.key)
    }

    /// What stands for the key as long as the app runs.
    pub fn number(&self) -> u64 {
        self.number
    }
}

impl From<&str> for CustomKey {
    fn from(key: &str) -> Self {
        static NUMBERS: LazyLock<RandomState> = LazyLock::new(RandomState::new);
        Self {
            number: NUMBERS.hash_one(key),
            key: key.to_string().into(),
        }
    }
}

impl PartialEq for CustomKey {
    fn eq(&self, other: &Self) -> bool {
        self.number == other.number
    }
}

impl Eq for CustomKey {}

impl Hash for CustomKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.number.hash(state);
    }
}

impl FieldId {
    /// The same in an earlier version. A code of today is not read from one.
    pub fn in_a_version(&self) -> Option<VersionPart<&str>> {
        match self {
            Self::User => Some(VersionPart::User),
            Self::Password => Some(VersionPart::Password),
            Self::Address => Some(VersionPart::Address),
            Self::Custom(key) => Some(VersionPart::Field(key.as_str())),
            Self::Code => None,
        }
    }
}

/// What the model knows of a field's value.
#[derive(Clone, PartialEq, Eq)]
pub enum FieldValue {
    Text(SharedString),
    /// An address as far as it is shown, which is its host. `opens` when it opens as a website.
    Address {
        shown: SharedString,
        opens: bool,
    },
    /// There is one. It is drawn as twelve dots, whatever its length.
    Secret,
    /// A one-time code, which has a clock of its own. It holds for `period`;
    /// a seed nobody can read has none, and no code either.
    Code {
        period: Option<Duration>,
    },
}

#[derive(Clone, PartialEq, Eq)]
pub struct FieldVm {
    pub id: FieldId,
    pub label: SharedString,
    pub value: FieldValue,
}

impl FieldVm {
    fn new(id: FieldId, label: SharedString, value: FieldValue) -> Self {
        Self { id, label, value }
    }

    pub fn is_secret(&self) -> bool {
        matches!(self.value, FieldValue::Secret | FieldValue::Code { .. })
    }

    /// What VoiceOver reads for the line: "User, N.WEISS", and "Password,
    /// hidden" for a value that is not shown.
    pub fn accessible_name(&self) -> SharedString {
        match &self.value {
            FieldValue::Text(shown) | FieldValue::Address { shown, .. } => {
                format!("{}, {shown}", self.label).into()
            }
            FieldValue::Secret | FieldValue::Code { .. } => {
                tr!("main.field.hidden", field = self.label)
            }
        }
    }
}

/// A system as one column of a line names it.
#[derive(Clone, PartialEq, Eq)]
pub struct LineSystem {
    pub key: EntryKey,
    /// "NHP 100", or what it takes to tell two for the same system apart: the
    /// title, the user, the folder.
    pub name: SharedString,
    /// The one this page is about.
    pub shown: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct LineStop {
    pub role: Option<SystemRole>,
    pub word: SharedString,
    /// Empty for a gap, which the view words with "missing".
    pub systems: Vec<LineSystem>,
    /// How many more there are. None in a line somebody has made by hand.
    pub left_out: usize,
}

/// The systems that belong together, from development to production.
#[derive(Clone, PartialEq, Eq)]
pub struct LineVm {
    pub label: SharedString,
    /// The line's name, when the vault says one.
    pub name: Option<SharedString>,
    pub stops: Vec<LineStop>,
}

/// A line of the facts.
#[derive(Clone, PartialEq, Eq)]
pub struct Fact {
    pub label: SharedString,
    pub value: SharedString,
    /// A host, a client or a number, which people compare sign by sign.
    pub identifier: bool,
    /// It says that something is not as it should be.
    pub warns: bool,
}

impl Fact {
    pub(super) fn text(label: SharedString, value: SharedString) -> Self {
        Self {
            label,
            value,
            identifier: false,
            warns: false,
        }
    }

    fn identifier(label: SharedString, value: SharedString) -> Self {
        Self {
            identifier: true,
            ..Self::text(label, value)
        }
    }

    /// How hard the password is to guess.
    pub(super) fn strength(guess: Guess) -> Self {
        Self {
            warns: guess == Guess::Easy,
            ..Self::text(tr!("main.facts.strength"), guess_words(guess))
        }
    }
}

/// The page of one entry.
#[derive(Clone, PartialEq)]
pub struct DetailVm {
    pub key: EntryKey,
    pub kind: ListKind,
    pub title: SharedString,
    pub sid: Option<Sid>,
    pub icon: Option<FaviconImage>,
    /// What stands on the tile of a website without one.
    pub letter: Option<TileLetter>,
    pub production: bool,
    /// "Production system", "Login". `None` when nothing says for
    /// certain what the entry is.
    pub what: Option<SharedString>,
    /// Where it is, after `what`: "Nordhafen AG", and the folders below when
    /// it lies deeper. The customer or the folder of the first level comes
    /// first.
    pub folder: Option<SharedString>,
    /// The vault, which is all that is known of who can read the entry.
    pub vault: SharedString,
    pub starred: bool,
    pub in_trash: bool,
    pub notice: Option<Notice>,
    /// The other side has the entry differently. It is said in the place of a
    /// notice.
    pub undecided: Option<Undecided>,
    pub first_step: Option<FirstStep>,
    /// What the page asks before the first sign-in to a production system.
    /// `action` is the yes and `second` the no for as long as it stands.
    pub question: Option<ProductionQuestion>,
    pub action: Option<MainAction>,
    pub second: Option<SecondAction>,
    pub fields: Vec<FieldVm>,
    pub line: Option<LineVm>,
    /// What there is of the two that the page does not show. Empty for what
    /// somebody has made by hand.
    pub left_out: Vec<Fact>,
    pub facts: Vec<Fact>,
    /// They stand under the facts.
    pub files: FileLines,
    /// Cleaned, with its line breaks.
    pub notes: Option<SharedString>,
    /// When it was last changed, in words.
    pub changed: Option<SharedString>,
    /// "4 earlier versions", or `None` without any.
    pub earlier_versions: Option<SharedString>,
}

/// What decides on the page besides the entry.
pub(super) struct Around {
    pub now: DateTime<Local>,
    pub sap_gui: SapGui,
    pub typing: bool,
    pub unsaved: Option<Unsaved>,
    pub undecided: Option<Undecided>,
    /// The name of the vault, see `sidebar::named`.
    pub vault: SharedString,
    /// How long a one-time code of the entry holds, if it has a readable one.
    pub code_period: Option<Duration>,
}

pub(super) fn build(
    index: &Index,
    entry: &Indexed,
    whole: &VaultEntry,
    around: &Around,
) -> DetailVm {
    let shown = names::shown(whole);
    let (action, second) = actions(entry, whole, around);
    let line = line(index, entry);
    let (notice, undecided) = notice(entry, around);
    DetailVm {
        key: entry.key.clone(),
        kind: entry.kind,
        title: entry.title(),
        sid: entry.sid.clone(),
        icon: entry.icon.clone(),
        letter: entry.letter(),
        production: entry.production,
        what: entry
            .role
            .map(words::system)
            .or_else(|| words::kind(entry.kind)),
        folder: index.folder_name(entry),
        vault: around.vault.clone(),
        starred: entry.starred,
        in_trash: entry.in_trash,
        notice,
        undecided,
        first_step: index.first_step(entry).map(|first| FirstStep {
            key: first.key.clone(),
            name: first.title(),
        }),
        question: None,
        action,
        second,
        fields: fields(entry, &shown, whole, around.code_period),
        left_out: left_out(entry.kind, whole, line.as_ref()),
        line,
        facts: facts(entry, &shown, &whole.url),
        // Whoever knows which version this is reads them.
        files: FileLines::default(),
        notes: names::notes(&whole.notes),
        changed: match entry.times.changed_at {
            Some(at) => Some(when(&at, &around.now)),
            // The way to the earlier versions is on that line.
            None => (entry.times.earlier_versions > 0).then(|| tr!("versions.no_date")),
        },
        earlier_versions: (entry.times.earlier_versions > 0)
            .then(|| tp!("main.facts.earlier_versions", entry.times.earlier_versions)),
    }
}

/// At most one of both, the worst first. An entry without a password has a
/// date and nothing to change, so its date stands in the facts alone.
fn notice(entry: &Indexed, around: &Around) -> (Option<Notice>, Option<Undecided>) {
    let undecided = around.undecided.as_ref();
    // That the same thing was changed twice is why nothing is saved, and the
    // question about this entry says so and leads to the answer.
    let is_why =
        |unsaved: &Unsaved| undecided.is_some() && unsaved.trouble == SaveTrouble::BothChanged;
    if let Some(unsaved) = around.unsaved.filter(|unsaved| !is_why(unsaved)) {
        return (Some(Notice::NotSaved(unsaved)), None);
    }
    if undecided.is_some() {
        return (None, undecided.cloned());
    }
    if entry.in_trash || !entry.has_password {
        return (None, None);
    }
    let password = expiry(&entry.times, &around.now);
    (password.map(Notice::Password), None)
}

/// The main action of an entry and the one next to it.
///
/// - The trash offers the way back and the way out. Nothing in it signs in.
/// - An SAP system always says "Sign in to". When something is missing it says
///   what, rather than turning into another button.
/// - A remote access types into its program once FerrisPass can do that.
///   Until then it copies its password, as Return does in quick access.
/// - A website opens, and a card copies its number. Everything else copies its
///   password.
/// - An entry with nothing to do, a note above all, has no button.
fn actions(
    entry: &Indexed,
    whole: &VaultEntry,
    around: &Around,
) -> (Option<MainAction>, Option<SecondAction>) {
    if entry.in_trash {
        return (
            Some(MainAction {
                does: Does::Restore,
                label: tr!("main.action.restore"),
                lacks: None,
                reason: None,
            }),
            Some(second(Does::DeleteForever)),
        );
    }
    let types_in = around.typing && (whole.has_password || !names::is_blank(&whole.username));
    let (does, label, lacks) = match entry.kind {
        ListKind::Sap => {
            let lacks = lacks(whole, around.sap_gui);
            (Does::SignIn, sign_in_label(entry, whole), lacks)
        }
        ListKind::Remote if types_in && entry.program.is_some() => {
            let program = entry.program.clone().unwrap_or_default();
            (
                Does::TypeIntoProgram,
                tr!("main.action.type_into", program = program),
                None,
            )
        }
        ListKind::Web if opens_as_website(whole) => {
            (Does::OpenWebsite, tr!("main.action.open_website"), None)
        }
        ListKind::Card => (Does::CopyCardNumber, tr!("action.copy_number.label"), None),
        _ if whole.has_password => (Does::CopyPassword, tr!("main.action.copy_password"), None),
        _ => return (None, None),
    };
    let next = match (&lacks, does) {
        (Some(Lacks::Fields(_)), _) => Some(second(Does::Complete)),
        (Some(Lacks::Refused(_) | Lacks::TooLong(_)), _) => Some(SecondAction {
            does: Does::Complete,
            label: tr!("main.action.correct"),
        }),
        (Some(Lacks::SapGui), _) => whole.has_password.then(|| second(Does::CopyPassword)),
        (None, Does::TypeIntoProgram) => whole.has_password.then(|| second(Does::CopyPassword)),
        (None, _) => types_in.then(|| second(Does::TypeIn)),
    };
    let reason = lacks.as_ref().map(Lacks::reason);
    (
        Some(MainAction {
            does,
            label,
            lacks,
            reason,
        }),
        next,
    )
}

fn second(does: Does) -> SecondAction {
    let label = match does {
        Does::Complete => tr!("main.action.complete"),
        Does::DeleteForever => tr!("main.action.delete_forever"),
        Does::TypeIn => tr!("main.action.type_in"),
        Does::Cancel => tr!("common.cancel"),
        _ => tr!("main.action.copy_password"),
    };
    SecondAction { does, label }
}

/// Why this system cannot be signed in to. Without SAP GUI nothing else
/// helps, so that is said first. The fields are read from the whole entry,
/// as the launch reads them: a protected host is there, and only whether it
/// is there and can be used gets out. Whether the password can be used turns
/// out at the launch, since no model has it.
///
/// A field that is too long comes before what is missing: it can look as if
/// nothing was in it.
fn lacks(whole: &VaultEntry, sap_gui: SapGui) -> Option<Lacks> {
    if sap_gui == SapGui::Missing {
        return Some(Lacks::SapGui);
    }
    let of = |key: &str| match key {
        KEY_USER if user_field(whole).is_none() => EntryField::Username,
        "title" => EntryField::Title,
        _ => EntryField::Extra(key.to_string()),
    };
    let refusal = refusal(whole);
    if let Some(LaunchError::TooLong { field }) = refusal {
        return Some(Lacks::TooLong(of(field)));
    }
    let mut missing = Vec::new();
    for (key, name) in [
        (KEY_HOST, SignInField::Server),
        (KEY_INSTANCE, SignInField::SystemNumber),
    ] {
        let field = field(&whole.custom_fields, key);
        if field.and_then(|field| said(&field.value)).is_none() {
            missing.push(name);
        }
    }
    if missing.is_empty() && launch::primary_launcher_for(whole).is_none() {
        // All of it is there, and this computer has nothing to start it with.
        return Some(Lacks::SapGui);
    }
    if !whole.has_password {
        missing.push(SignInField::Password);
    }
    if !missing.is_empty() {
        return Some(Lacks::Fields(missing));
    }
    match refusal {
        Some(LaunchError::UnsupportedCharacter { field }) => Some(Lacks::Refused(of(field))),
        _ => None,
    }
}

impl Lacks {
    /// The first field somebody has to fill in or to correct.
    pub fn field(&self) -> Option<EntryField> {
        match self {
            Self::SapGui => None,
            Self::Refused(field) | Self::TooLong(field) => Some(field.clone()),
            Self::Fields(fields) => Some(match fields.first()? {
                SignInField::Server => EntryField::Extra(KEY_HOST.into()),
                SignInField::SystemNumber => EntryField::Extra(KEY_INSTANCE.into()),
                SignInField::Password => EntryField::Password,
            }),
        }
    }

    fn reason(&self) -> SharedString {
        let called = |field: &EntryField| match field {
            EntryField::Extra(key) if key == KEY_USER => tr!("main.field.sap_user"),
            EntryField::Extra(key) => label_elsewhere(key),
            EntryField::Title => tr!("main.edit.name"),
            _ => tr!("editor.label.user"),
        };
        match self {
            Self::SapGui => tr!("main.action.no_sap_gui"),
            Self::Refused(field) => tr!("main.action.refused", field = called(field)),
            Self::TooLong(field) => tr!("main.action.too_long", field = called(field)),
            Self::Fields(fields) if fields[..] == [SignInField::SystemNumber] => {
                tr!("msg.sap_missing_sysnr")
            }
            Self::Fields(fields) => {
                let names: Vec<SharedString> = fields
                    .iter()
                    .map(|field| match field {
                        SignInField::Server => tr!("editor.label.server"),
                        SignInField::SystemNumber => tr!("glossary.system_number"),
                        SignInField::Password => tr!("editor.label.password"),
                    })
                    .collect();
                tr!("main.action.missing", fields = names.join(", "))
            }
        }
    }
}

/// Turns the page into the question before a production system: what it is
/// that would be signed in to and whose it is, the yes and the no. Two
/// customers can both run an NHP with a client 100. The folders say whose it
/// is, and the vault does where there are none or when there are several.
///
/// `by_return` says that Return in the list answers it. The question names the
/// key only then.
pub(super) fn ask(
    page: &mut DetailVm,
    entry: &Indexed,
    whole: &VaultEntry,
    several_vaults: bool,
    by_return: bool,
) {
    let system = sign_in_target(entry, whole);
    let client = entry
        .client
        .as_ref()
        .filter(|client| signs_in_to(whole, client));
    let vault = (several_vaults || page.folder.is_none()).then_some(&page.vault);
    let whose = |name: &str| -> String {
        let parts = vault.into_iter().chain(&page.folder);
        parts.map(|part| format!("{part}, ")).collect::<String>() + name
    };
    let says = match (&entry.sid, client) {
        (Some(sid), Some(client)) => tr!(
            "entry.sap.production_question",
            system = whose(sid.as_str()),
            client = client
        ),
        _ => tr!(
            "entry.sap.production_question_plain",
            system = whose(&system)
        ),
    };
    let sentence = if by_return {
        tr!("quick.question.sign_in", keys = "\u{23ce}")
    } else {
        tr!("quick.question.click")
    };
    let (word, asks) = match sentence.split_once(": ") {
        Some((word, asks)) => (format!("{word}:").into(), asks.to_string().into()),
        None => (SharedString::default(), sentence),
    };
    page.question = Some(ProductionQuestion {
        word,
        asks,
        about: match &entry.user {
            Some(user) => tr!("quick.question.about", target = system, user = user),
            None if entry.hides_user => tr!("main.action.user_hidden", system = system),
            None => system.clone(),
        },
        says,
    });
    if let Some(action) = &mut page.action {
        action.label = tr!("main.action.sign_in_confirmed", system = system);
    }
    page.second = Some(second(Does::Cancel));
}

/// "Sign in to NHP 100". The client is named only when the launch really
/// signs in to it: a client that only the title says is not in the launch
/// file, and SAP GUI then asks for one or takes its own.
fn sign_in_label(entry: &Indexed, whole: &VaultEntry) -> SharedString {
    tr!("main.action.sign_in", system = sign_in_target(entry, whole))
}

fn sign_in_target(entry: &Indexed, whole: &VaultEntry) -> SharedString {
    let Some(sid) = &entry.sid else {
        return entry.title();
    };
    match &entry.client {
        Some(client) if signs_in_to(whole, client) => format!("{} {client}", sid.as_str()).into(),
        _ => sid.as_str().to_string().into(),
    }
}

/// Whether the launch file will hold this client. It compares, so nothing of
/// a protected `SAP_CLIENT` leaves here.
fn signs_in_to(whole: &VaultEntry, client: &str) -> bool {
    client_of(whole).is_ok_and(|launched| launched == client)
}

/// Whether the page of an entry of this kind has a fact, a tile, a line or a
/// button for the field `key`. On the page of any other kind it is a field
/// like the rest, so that nothing an entry says is left out.
fn read_elsewhere(kind: ListKind, key: &str) -> bool {
    match kind {
        ListKind::Sap => names::is_read_for_sap(key),
        ListKind::Remote => key == KEY_REMOTE_CLIENT,
        ListKind::Wifi | ListKind::Card => own_lines(kind).iter().any(|(known, _)| *known == key),
        ListKind::Web
        | ListKind::Server
        | ListKind::Password
        | ListKind::Note
        | ListKind::Other => false,
    }
}

/// What only an entry of this kind has a line for, with what the line is
/// called, in the order of the form.
fn own_lines(kind: ListKind) -> Vec<(&'static str, SharedString)> {
    match kind {
        ListKind::Wifi => vec![(KEY_SSID, tr!("editor.label.network"))],
        ListKind::Card => vec![
            (KEY_NUMBER, tr!("editor.label.card_number")),
            (KEY_CVV, tr!("editor.label.security_code")),
            (KEY_PIN, tr!("editor.label.pin")),
            (KEY_HOLDER, tr!("editor.label.holder")),
        ],
        _ => Vec::new(),
    }
}

/// What the page of an entry of this kind calls a field somebody added.
pub(super) fn label_on(kind: ListKind, key: &str) -> SharedString {
    let own = own_lines(kind).into_iter().find(|(line, _)| *line == key);
    own.map_or_else(|| label_elsewhere(key), |(_, label)| label)
}

/// Where the page of an entry of this kind has the line of a field: the ones
/// of the kind stand first.
pub(super) fn place_on(kind: ListKind, key: &str) -> usize {
    let own = own_lines(kind);
    let place = own.iter().position(|(line, _)| *line == key);
    place.unwrap_or(own.len())
}

/// What the page calls a field it reads for a fact.
pub(super) fn label_elsewhere(key: &str) -> SharedString {
    match key {
        KEY_HOST => tr!("editor.label.server"),
        KEY_INSTANCE => tr!("glossary.system_number"),
        KEY_CLIENT => tr!("glossary.sap_client"),
        KEY_REMOTE_CLIENT => tr!("editor.label.app"),
        _ => field_name(key),
    }
}

/// What the window calls a field somebody added. A name can be empty or have
/// nothing in it that shows, and a line without a name cannot be drawn.
pub fn field_name(key: &str) -> SharedString {
    names::some_name(key).unwrap_or_else(|| tr!("main.field.unnamed"))
}

/// The user SAP GUI signs in with, where `SAP_USER` names another one than
/// the entry. It has a line of its own under an id of its own: a copy reads
/// the value by the id, and has to give what the line shows.
fn sap_user(entry: &Indexed, whole: &VaultEntry) -> Option<FieldVm> {
    let field = user_field(whole).filter(|_| entry.kind == ListKind::Sap)?;
    let value = if names::is_secret(field) {
        FieldValue::Secret
    } else if looked_at(&whole.username).is_some_and(|user| user.trim() == field.value.trim()) {
        return None;
    } else {
        FieldValue::Text(names::some_name(&field.value)?)
    };
    Some(FieldVm::new(
        FieldId::Custom(KEY_USER.into()),
        tr!("main.field.sap_user"),
        value,
    ))
}

/// How much of the fields somebody added is looked at for a secret, in bytes.
/// What comes after that is hidden. An entry with so much in it is none that
/// somebody can edit here either.
const LOOKED_AT: usize = 1_000_000;

/// How many of the fields somebody added the page goes through.
pub(super) const MOST_FIELDS: usize = 1_000;

/// How many systems of one role stand in a line.
const MOST_SYSTEMS: usize = 500;

/// The fields somebody added that the page goes through: the first ones, and
/// of the others those it reads for a fact, wherever they stand.
fn gone_through(kind: ListKind, whole: &VaultEntry) -> impl Iterator<Item = &CustomField> {
    let fields = whole.custom_fields.iter().enumerate();
    fields
        .filter(move |(at, field)| *at < MOST_FIELDS || read_elsewhere(kind, &field.key))
        .map(|(_, field)| field)
}

/// What only this kind of entry has, then user, password, code and address,
/// each where the entry has one, and the fields somebody added
/// ([`gone_through`]). A one-time code holds for `period`.
///
/// The numbers of a card are hidden here whatever the file says about them:
/// another program may have written them as open ones, and two cards would
/// look different for no reason anybody sees.
fn fields(
    entry: &Indexed,
    shown: &VaultEntry,
    whole: &VaultEntry,
    period: Option<Duration>,
) -> Vec<FieldVm> {
    let mut fields = Vec::from_iter(sap_user(entry, whole));
    for (key, label) in own_lines(entry.kind) {
        let field = field(&whole.custom_fields, key);
        let Some(field) = field.filter(|field| !names::is_blank(&field.value)) else {
            continue;
        };
        let value = if kinds::is_secret(key) || names::is_secret(field) {
            FieldValue::Secret
        } else {
            match names::some_name(&field.value) {
                Some(value) => FieldValue::Text(value),
                None => continue,
            }
        };
        fields.push(FieldVm::new(FieldId::Custom(key.into()), label, value));
    }
    if let Some(user) = names::some_name(&shown.username) {
        fields.push(FieldVm::new(
            FieldId::User,
            tr!("editor.label.user"),
            FieldValue::Text(user),
        ));
    }
    if whole.has_password {
        fields.push(FieldVm::new(
            FieldId::Password,
            tr!("editor.label.password"),
            FieldValue::Secret,
        ));
    }
    if whole.has_otp {
        fields.push(FieldVm::new(
            FieldId::Code,
            tr!("glossary.one_time_code"),
            FieldValue::Code { period },
        ));
    }
    // A remote access has its address among the facts, unless nobody can tell
    // where the login in it ends. Then it is there and hidden, on any page.
    let address = names::address(&whole.url);
    let is_there = web_address::read(&whole.url) != Ok("");
    if is_there && (entry.kind != ListKind::Remote || address.is_none()) {
        let opens = opens_as_website(whole);
        fields.push(FieldVm::new(
            FieldId::Address,
            if opens {
                tr!("editor.label.website")
            } else {
                tr!("editor.label.address")
            },
            address.map_or(FieldValue::Secret, |shown| FieldValue::Address {
                shown,
                opens,
            }),
        ));
    }
    let mut looked_at = 0;
    for field in gone_through(entry.kind, whole) {
        if read_elsewhere(entry.kind, &field.key) {
            // The facts leave out what is hidden. Where the vault says so,
            // that is what somebody wanted. Where only this window does, the
            // value stays in reach: a line says it is there, and the eye and
            // a copy work as for a password.
            let has_a_line = field.key == KEY_USER || !own_lines(entry.kind).is_empty();
            if !field.protected
                && !has_a_line
                && !names::is_blank(&field.value)
                && names::is_secret(field)
            {
                fields.push(FieldVm::new(
                    FieldId::Custom(field.key.as_str().into()),
                    label_elsewhere(&field.key),
                    FieldValue::Secret,
                ));
            }
            continue;
        }
        looked_at += field.key.len() + field.value.len();
        if looked_at <= LOOKED_AT && names::is_blank(&field.value) {
            continue;
        }
        let value = if looked_at > LOOKED_AT || names::is_secret(field) {
            FieldValue::Secret
        } else {
            match names::some_name(&field.value) {
                Some(value) => FieldValue::Text(value),
                None => continue,
            }
        };
        fields.push(FieldVm::new(
            FieldId::Custom(field.key.as_str().into()),
            field_name(&field.key),
            value,
        ));
    }
    fields
}

/// How many fields and systems the page does not show, and why it covers an
/// address.
pub(super) fn left_out(kind: ListKind, whole: &VaultEntry, line: Option<&LineVm>) -> Vec<Fact> {
    let stops = line.into_iter().flat_map(|line| &line.stops);
    let address = match web_address::read(&whole.url) {
        Err(Unreadable::TooLong) => Some(tr!("main.facts.address_too_long")),
        Err(Unreadable::Broken) if web_address::would_be_a_website(&whole.url) => {
            Some(tr!("main.facts.address_broken"))
        }
        Ok("") => None,
        _ => (names::address(&whole.url).is_none()).then(|| tr!("main.facts.address_hidden")),
    };
    let address = address.map(|why| Fact::text(tr!("editor.label.address"), why));
    let counted = [
        (
            tr!("main.facts.more_fields"),
            whole.custom_fields.len() - gone_through(kind, whole).count(),
        ),
        (
            tr!("main.facts.more_systems"),
            stops.map(|stop| stop.left_out).sum(),
        ),
    ]
    .into_iter()
    .filter(|(_, count)| *count > 0)
    .map(|(label, count)| Fact::text(label, tp!("main.facts.not_shown", count)));
    address.into_iter().chain(counted).collect()
}

/// The system line of an SAP system, or the systems a remote access leads
/// to. `None` where nothing belongs together.
fn line(index: &Index, entry: &Indexed) -> Option<LineVm> {
    match entry.kind {
        ListKind::Sap => {
            let members: Vec<&Indexed> = index.line_of(entry).iter().collect();
            let systems: Vec<System> = members.iter().map(|entry| entry.system()).collect();
            let line = landscape::Line {
                name: entry.line.clone(),
                members: (0..systems.len()).collect(),
            };
            let stops = landscape::stops(&line, &systems, &index.systems_near(entry));
            (!stops.is_empty()).then(|| LineVm {
                label: tr!("editor.label.system_line"),
                name: line.name,
                stops: worded(index, stops, &members, Some(&entry.key)),
            })
        }
        ListKind::Remote => {
            let behind = index.behind(entry);
            let mut stops: Vec<landscape::Stop> = Vec::new();
            let mut roles: Vec<Option<SystemRole>> =
                behind.iter().map(|system| system.role).collect();
            // A system without a known role comes after the others.
            roles.sort_by_key(|role| (role.is_none(), *role));
            roles.dedup();
            for role in roles {
                stops.push(landscape::Stop {
                    role,
                    systems: behind
                        .iter()
                        .filter(|system| system.role == role)
                        .map(|system| system.key.clone())
                        .collect(),
                });
            }
            (!stops.is_empty()).then(|| LineVm {
                label: tr!("main.line.leads_to"),
                name: None,
                stops: worded(index, stops, &behind, None),
            })
        }
        ListKind::Web
        | ListKind::Server
        | ListKind::Wifi
        | ListKind::Card
        | ListKind::Password
        | ListKind::Note
        | ListKind::Other => None,
    }
}

fn worded(
    index: &Index,
    stops: Vec<landscape::Stop>,
    members: &[&Indexed],
    shown: Option<&EntryKey>,
) -> Vec<LineStop> {
    // Two entries for one system need their titles to be told apart, two
    // users of it often the user, and in two folders the folder.
    let called = |entry: &Indexed, with_user: bool, with_folder: bool| -> SharedString {
        let user = entry.user.clone().filter(|_| with_user);
        let folder = &index.folders[entry.folder];
        let folder = (with_folder && folder.depth > 0).then(|| folder.name());
        let parts = [Some(entry.title()), user, folder].into_iter().flatten();
        parts.collect::<Vec<_>>().join(", ").into()
    };
    let names: [&dyn Fn(&Indexed) -> SharedString; 5] = [
        &|entry| entry.system_name().unwrap_or_else(|| entry.title()),
        &|entry| called(entry, false, false),
        &|entry| called(entry, true, false),
        &|entry| called(entry, false, true),
        &|entry| called(entry, true, true),
    ];
    // How many have each name. A folder can hold thousands of systems, so
    // they are counted once and not compared with one another.
    let counted: [OnceCell<HashMap<SharedString, usize>>; 5] = Default::default();
    let name = |entry: &Indexed| {
        let alone = names.iter().zip(&counted).find_map(|(of, counted)| {
            let counted = counted.get_or_init(|| {
                let mut counted = HashMap::new();
                for member in members {
                    *counted.entry(of(member)).or_default() += 1;
                }
                counted
            });
            let name = of(entry);
            (counted.get(&name).is_none_or(|count| *count < 2)).then_some(name)
        });
        alone.unwrap_or_else(|| names[4](entry))
    };
    let by_key: HashMap<&EntryKey, &Indexed> =
        members.iter().map(|entry| (&entry.key, *entry)).collect();
    let stop = |stop: landscape::Stop| {
        let systems = stop.systems.iter().enumerate();
        let systems: Vec<LineSystem> = systems
            // The one that is shown is among them, wherever it stands.
            .filter(|(at, key)| *at < MOST_SYSTEMS || shown == Some(key))
            .filter_map(|(_, key)| by_key.get(key))
            .map(|entry| LineSystem {
                key: entry.key.clone(),
                name: name(entry),
                shown: shown == Some(&entry.key),
            })
            .collect();
        LineStop {
            role: stop.role,
            word: match stop.role {
                Some(role) => words::role(role),
                None => tr!("main.role.unknown"),
            },
            left_out: stop.systems.len() - systems.len(),
            systems,
        }
    };
    stops.into_iter().map(stop).collect()
}

/// What is written down besides the fields. A value in a protected field is
/// left out: the page says neither what it is nor that it is protected here,
/// since signing in works all the same. One that is hidden although the vault
/// does not say so has a line among the fields.
fn facts(entry: &Indexed, shown: &VaultEntry, url: &str) -> Vec<Fact> {
    let of = |key: &str| names::some_name(&field(&shown.custom_fields, key)?.value);
    let mut facts = Vec::new();
    match entry.kind {
        ListKind::Sap => {
            if let Some(client) = &entry.client {
                facts.push(Fact::identifier(tr!("glossary.sap_client"), client.clone()));
            }
            if let Some(host) = of(KEY_HOST) {
                facts.push(Fact::identifier(tr!("editor.label.server"), host));
            }
            if let Some(number) = of(KEY_INSTANCE) {
                facts.push(Fact::identifier(tr!("glossary.system_number"), number));
            }
        }
        ListKind::Remote => {
            if let Some(program) = &entry.program {
                facts.push(Fact::text(tr!("editor.label.app"), program.clone()));
            }
            if let Some(portal) = names::address(url) {
                facts.push(Fact::identifier(tr!("editor.label.portal"), portal));
            }
        }
        ListKind::Web
        | ListKind::Server
        | ListKind::Wifi
        | ListKind::Card
        | ListKind::Password
        | ListKind::Note
        | ListKind::Other => {}
    }
    if let Some(at) = entry.times.expires_at {
        let at = at.with_timezone(&Local);
        // A card says a month and no day.
        let until = match entry.kind {
            ListKind::Card => month_text(at.date_naive()),
            _ => fmt::written_date(at.date_naive(), current_language()),
        };
        facts.push(Fact::text(tr!("editor.label.valid_until"), until.into()));
    }
    facts.extend(named::tags(&entry.tags));
    facts
}

/// A time as the page says it: "today, 10:39", "yesterday, 18:02", and the
/// date for everything before.
fn when<Tz: TimeZone>(at: &DateTime<chrono::Utc>, now: &DateTime<Tz>) -> SharedString
where
    Tz::Offset: Copy,
{
    let at = at.with_timezone(&now.timezone());
    let (day, today) = (at.date_naive(), now.date_naive());
    if day == today {
        tr!("main.facts.today", time = fmt::time(&at))
    } else if Some(day) == today.checked_sub_days(Days::new(1)) {
        tr!("main.facts.yesterday", time = fmt::time(&at))
    } else {
        fmt::date(&at).into()
    }
}

/// Without the words: they name the system and the program.
impl std::fmt::Debug for MainAction {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MainAction")
            .field("does", &self.does)
            .field("lacks", &self.lacks)
            .finish()
    }
}

impl std::fmt::Debug for SecondAction {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "SecondAction({:?})", self.does)
    }
}

/// Every word of it can name a system, a user or a folder.
impl std::fmt::Debug for ProductionQuestion {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ProductionQuestion")
    }
}

impl std::fmt::Debug for FirstStep {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "FirstStep({:?})", self.key)
    }
}

impl std::fmt::Debug for FieldId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::User => "User",
            Self::Password => "Password",
            Self::Code => "Code",
            Self::Address => "Address",
            Self::Custom(_) => "Custom",
        })
    }
}

impl std::fmt::Debug for FieldVm {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FieldVm")
            .field("id", &self.id)
            .field("is_secret", &self.is_secret())
            .finish()
    }
}

impl std::fmt::Debug for LineVm {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let stops: Vec<_> = self
            .stops
            .iter()
            .map(|stop| (stop.role, stop.systems.len()))
            .collect();
        formatter
            .debug_struct("LineVm")
            .field("has_name", &self.name.is_some())
            .field("stops", &stops)
            .finish()
    }
}

impl std::fmt::Debug for DetailVm {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DetailVm")
            .field("key", &self.key)
            .field("kind", &self.kind)
            .field("production", &self.production)
            .field("in_trash", &self.in_trash)
            .field("notice", &self.notice)
            .field("undecided", &self.undecided.is_some())
            .field("first_step", &self.first_step)
            .field("asks", &self.question.is_some())
            .field("does", &self.action.as_ref().map(|action| action.does))
            .field("fields", &self.fields)
            .field("line", &self.line)
            .field("fact_count", &self.facts.len())
            .field("files", &self.files)
            .field("has_notes", &self.notes.is_some())
            .field("has_versions", &self.earlier_versions.is_some())
            .finish()
    }
}
