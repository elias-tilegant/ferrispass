//! The quick access panel's model: what it searched for, what it found,
//! which row is selected, and what its footer says.
//!
//! The panel searches the open vault and acts on the entry it selected
//! itself; it never reads or moves the main window's search or selection.
//! The window is built anew every time the panel opens, and this model
//! outlives it: a search and its selection are still there when the panel
//! opens again within [`MEMORY`]. Locking forgets them at once.
//!
//! The rules it keeps:
//!
//! - At most [`MAX_HITS`] rows, one for each of ⌘1 to ⌘9.
//! - A new query selects the first row. Results that change under the same
//!   query, as after a sync, keep the selected entry where it still is.
//! - From an empty search, neither Return nor anything else that touches a
//!   secret, nor a copy of the user name, acts on a production system the
//!   user has not picked with ↓ or ⌘1 to ⌘9. The footer says so instead of
//!   naming an action, offers no copy, and [`FooterModel::primary`] is
//!   `None`. The rule itself is the registry's, the availability of those
//!   commands; this model asks it. The first ↓ picks the highlighted
//!   production system and stays on it. A pick counts until the panel
//!   closes; the search and its selection are kept, the pick is not.
//! - The same commands act only on a row that has been fully in view for
//!   300 ms ([`PanelVm::permit`]). The time starts anew when the selection
//!   moves, when the results or the selected row change, when the row is
//!   scrolled away and when the panel opens again. A key that comes earlier
//!   is dropped, never kept.
//! - When the selected row stands for the same system as other rows, the
//!   same SID and client at two customers, say, the footer counts them
//!   ("2 identical matches"), and its sentence names the row's title where
//!   the titles differ. While Return waits for a production system to
//!   be picked, the footer says that instead.
//! - A row is named after its entry: kind and title, the role in words, the
//!   client, the user and the vault. The letters of a role, such as PRD,
//!   stand on the row's chip and never in its name.
//! - The panel shows an entry without its notes and its protected custom
//!   fields ([`shown_fields`]): neither reaches a row or the footer. Three
//!   answers also read the whole entry, each a yes or no: whether it is a
//!   production system, which it is when the fields the row shows say so
//!   or the whole entry does, whether SAP GUI has a host and an instance to
//!   sign in to, and whether signing in uses the client and the user the
//!   row shows. The footer names them only then.
//! - What Return does follows from what the entry has, in one place
//!   (`registry::primary_command`): the footer, the menu and Return never
//!   disagree, and none promises an action that has to fail.
//! - The vault's name comes from its file and is shown through
//!   [`display_untrusted`], as the locked panel shows a file name.
//! - Return counts only once the results have been drawn for 300 ms and no
//!   unlock is under way ([`PanelVm::return_gate`]). One exact match, its
//!   whole title or the SID and client of the system it names, in a vault
//!   that was open before the search takes Return at once, unless it is a
//!   production system or its main action touches a secret.
//! - Copying a one-time code that is about to end waits for the next one
//!   ([`PanelVm::wait_for_code`]). The wait belongs to one entry and ends
//!   with Escape, another selection, a new search, another copy, also one
//!   made outside the panel, a lock and when the panel closes. When the next
//!   code starts, [`PanelVm::permit`] is asked again before it is copied.
//! - Once something is typed, or a row is picked, the selected entry shows
//!   in a preview next to the list ([`PanelVm::preview`]). The model holds
//!   which entry and what of it may show; the password and the one-time code
//!   are read by its id while the panel draws and are never kept here.
//! - What failed stands in one line above the search ([`PanelError`]), set
//!   by the action and gone with the next key. Its texts name no entry.
//! - The footer's menu lists the commands of the command table that the
//!   panel offers and that apply to the selected row ([`PanelVm::menu`]).
//! - Nothing here writes to a log, and no text here holds a password or a
//!   one-time code.

use std::path::Path;
use std::time::{Duration, Instant};

use gpui::SharedString;

use crate::app::kinds::{self, EntryKind, SapRole, SapSystem, Sid};
use crate::app::registry::{
    self, CommandCtx, CommandId, Enablement, SelectedKind, Selection, Surface, UrlKind,
};
use crate::app::unlock::locked_panel::{
    ReturnGate, exact_hit_takes_return_at_once, return_accepted, row_was_seen,
};
use crate::app::{AppState, VaultStatus};
use crate::domain::{Favicon, FaviconImage, VaultEntry};
use crate::launch::{
    self,
    sap::{KEY_CLIENT, KEY_USER, normalize_client},
};
use crate::ui::ds::components::{
    ChipTone, FooterTone, ListSelection, ResultsDrawn, RowInView, RowParts, move_selection,
    select_by_number,
};
use crate::{tp, tr};

/// The most rows the panel lists, one for each of ⌘1 to ⌘9.
pub const MAX_HITS: usize = 9;

/// How long the panel keeps a search and its selection after it closes.
pub const MEMORY: Duration = Duration::from_secs(2 * 60);

/// One row of the panel: the entry it stands for, by id, and what the row
/// and the footer show of it. Its `Debug` output leaves out everything but
/// the id and the flags: the title, the user and the host stay out of any
/// log a `{:?}` could reach.
#[derive(Clone, PartialEq)]
pub struct Hit {
    pub entry_id: String,
    /// The entry's title, for the preview's heading.
    pub title: SharedString,
    /// The entry's user name field, which Cmd+C copies.
    pub user: SharedString,
    pub parts: RowParts,
    pub kind: EntryKind,
    /// The icon a web login has in the vault, for its tile.
    pub icon: Option<FaviconImage>,
    /// The chip after the title: the letters of an SAP system's role.
    pub chip: Option<(ChipTone, SharedString)>,
    /// The entry is a production system: the fields the row shows say so,
    /// or the whole entry does (see `Hit::new`).
    pub production: bool,
    pub url: UrlKind,
    pub has_username: bool,
    pub has_password: bool,
    pub has_otp: bool,
    /// SAP GUI has the host and the instance it needs to sign in.
    sap_connection: bool,
    /// How many listed rows stand for the same system as this one, this one
    /// included: 1 for a row without a twin.
    pub twins: usize,
    /// The query names this entry exactly ([`names_exactly`]).
    pub exact: bool,
    /// Signing in puts exactly the client and the user this row shows into
    /// SAP GUI's launch file, so the footer may name them.
    login_as_shown: bool,
}

impl Hit {
    /// The row for `entry`, read from [`shown_fields`]: its notes and its
    /// protected custom fields reach neither the row nor the footer. Three
    /// answers also read the whole entry, protected fields included, each a
    /// yes or no that keeps no value of such a field:
    ///
    /// - Whether the entry is a production system: it is when the fields
    ///   the row shows make it one, or when the whole entry does. A
    ///   production role in a protected `SAP_ROLE` makes it one: a row the
    ///   shown fields make an SAP system gets the production role and its
    ///   chip, a row they make a web login or remote access gets no chip,
    ///   and Return waits for either as for any production system. A
    ///   protected field can add production but never take it away: a
    ///   protected `SAP_ROLE` of QAS leaves NHP 100, whose SID says
    ///   production, a production system, so an empty search does not sign
    ///   in to it.
    /// - Whether the entry has the host and the instance SAP GUI needs. The
    ///   launch reads protected fields too, so an entry the row shows as an
    ///   SAP system still signs in when it protects these two.
    /// - Whether signing in puts exactly the client and the user the row
    ///   shows into SAP GUI's launch file, which reads protected fields too
    ///   ([`signs_in_as`]). The footer names them only then, so it never
    ///   names a login other than the one the launch uses.
    fn new(entry: &VaultEntry, twins: usize, exact: bool, vault: &SharedString) -> Self {
        let shown = shown_fields(entry);
        let mut kind = kinds::classify(&shown, None);
        let production = kind.is_production() || kinds::classify(entry, None).is_production();
        if production && let EntryKind::Sap(sap) = &mut kind {
            sap.role = Some(SapRole::Prd);
        }
        let login_as_shown = match &kind {
            EntryKind::Sap(sap) => {
                shown_login(sap).is_some_and(|(client, user)| signs_in_as(entry, client, user))
            }
            EntryKind::Remote(_) | EntryKind::Web(_) => false,
        };
        let chip = match &kind {
            EntryKind::Sap(sap) => sap.role.map(|role| {
                let tone = if role == SapRole::Prd {
                    ChipTone::Production
                } else {
                    ChipTone::Neutral
                };
                (tone, SharedString::new_static(role_letters(role)))
            }),
            EntryKind::Remote(_) | EntryKind::Web(_) => None,
        };
        Self {
            entry_id: entry.id.clone(),
            title: shown.title.clone().into(),
            user: shown.username.clone().into(),
            parts: row_parts(&shown, &kind, vault),
            icon: match &kind {
                EntryKind::Web(_) => shown.favicon.image.clone(),
                EntryKind::Sap(_) | EntryKind::Remote(_) => None,
            },
            production,
            chip,
            url: UrlKind::of(&shown.url),
            has_username: !shown.username.trim().is_empty(),
            has_password: shown.has_password,
            has_otp: shown.has_otp,
            sap_connection: launch::primary_launcher_for(entry).is_some(),
            twins,
            exact,
            login_as_shown,
            kind,
        }
    }

    /// What the registry needs to know about the entry's kind.
    pub fn selected_kind(&self) -> SelectedKind {
        match &self.kind {
            EntryKind::Sap(_) => SelectedKind::Sap {
                production: self.production,
            },
            EntryKind::Remote(_) => SelectedKind::Remote,
            EntryKind::Web(_) => SelectedKind::Web,
        }
    }

    /// The entry as the command table's rules read it, `explicit` when the
    /// user picked its row.
    fn selection(&self, explicit: bool) -> Selection {
        Selection {
            kind: self.selected_kind(),
            explicit,
            url: self.url,
            has_password: self.has_password,
            sap_connection: self.sap_connection,
            has_otp: self.has_otp,
            has_username: self.has_username,
        }
    }

    /// What Return does for the entry, once it may. The footer, the menu and
    /// Return all ask here.
    fn main_action(&self) -> CommandId {
        registry::primary_command(&self.selection(true))
    }

    /// The kind the registry's rule for production systems is asked about.
    /// An entry the panel shows as a web login or remote access, because
    /// what makes it an SAP system is protected, is still a production
    /// system when the whole entry is one, and Return waits for it too.
    fn kind_for_the_production_rule(&self) -> SelectedKind {
        if self.production {
            SelectedKind::Sap { production: true }
        } else {
            self.selected_kind()
        }
    }
}

impl std::fmt::Debug for Hit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Hit")
            .field("entry_id", &self.entry_id)
            .field("production", &self.production)
            .field("has_username", &self.has_username)
            .field("has_password", &self.has_password)
            .field("has_otp", &self.has_otp)
            .field("twins", &self.twins)
            .field("exact", &self.exact)
            .field("login_as_shown", &self.login_as_shown)
            .finish_non_exhaustive()
    }
}

/// The client and the user a row shows for `sap`, when it shows both.
fn shown_login(sap: &SapSystem) -> Option<(&str, &str)> {
    let client = sap
        .client
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())?;
    let user = sap
        .user
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())?;
    Some((client, user))
}

/// Whether signing in to `entry` puts exactly `client` and `user` into SAP
/// GUI's launch file. This is the rule `SapGuiMacLauncher::launch` in
/// `src/launch/sap.rs` follows, read over every field, the protected ones
/// too: the client from `SAP_CLIENT`, trimmed, with a number shorter than
/// three digits padded with zeros as the launch writes it
/// (`normalize_client`), or none at all; the user from `SAP_USER` unless it
/// is empty, otherwise the entry's user name as it is. The row's client
/// comes through the same padding, so `SAP_CLIENT` 1 shows as 001 and
/// compares as 001. It only compares, so no value of a protected field
/// leaves it.
fn signs_in_as(entry: &VaultEntry, client: &str, user: &str) -> bool {
    let field = |key: &str| {
        entry
            .custom_fields
            .iter()
            .find(|field| field.key == key)
            .map(|field| field.value.as_str())
    };
    let launched_client =
        field(KEY_CLIENT).map_or_else(String::new, |value| normalize_client(value.trim()));
    let launched_user = field(KEY_USER)
        .filter(|value| !value.is_empty())
        .unwrap_or(entry.username.as_str());
    launched_client == client && launched_user == user
}

/// The letters of a role, as the chip shows them.
fn role_letters(role: SapRole) -> &'static str {
    match role {
        SapRole::Prd => "PRD",
        SapRole::Qas => "QAS",
        SapRole::Dev => "DEV",
        SapRole::Sbx => "SBX",
    }
}

/// A role in words, as a row's name says it.
fn role_word(role: SapRole) -> SharedString {
    match role {
        SapRole::Prd => tr!("glossary.role.production_system"),
        SapRole::Qas => tr!("glossary.role.quality_system"),
        SapRole::Dev => tr!("glossary.role.development_system"),
        SapRole::Sbx => tr!("glossary.role.sandbox_system"),
    }
}

/// The kind of an entry as a word.
fn kind_word(kind: &EntryKind) -> SharedString {
    match kind {
        EntryKind::Sap(_) => tr!("glossary.type.sap_system"),
        EntryKind::Remote(_) => tr!("glossary.type.remote_access"),
        EntryKind::Web(_) => tr!("glossary.type.web_login"),
    }
}

/// What a row says about `entry` of `kind` in `vault`: the kind and the
/// title, the role in words, the client, the user and the vault. A part the
/// entry does not have is left out. The role is always written out, so the
/// name of a production system says "Production system" and never the
/// letters on its chip.
pub fn row_parts(entry: &VaultEntry, kind: &EntryKind, vault: &SharedString) -> RowParts {
    let mut parts = RowParts::new(kind_word(kind), entry.title.clone());
    let mut user = entry.username.trim().to_string();
    if let EntryKind::Sap(sap) = kind {
        if let Some(role) = sap.role {
            parts = parts.role_word(role_word(role));
        }
        if let Some(client) = sap
            .client
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
        {
            parts = parts.client(format!("{} {client}", tr!("glossary.sap_client")));
        }
        if let Some(sap_user) = sap.user.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
            user = sap_user.to_string();
        }
    }
    if !user.is_empty() {
        parts = parts.user(user);
    }
    if !vault.trim().is_empty() {
        parts = parts.vault(vault.clone());
    }
    parts
}

/// What the panel shows of an entry: everything but its notes and its
/// protected custom fields. A protected `SAP_USER` or `SAP_SID` therefore
/// counts as not set, as it does for the search, and never reaches a row's
/// name or the footer. `Hit::new` reads the whole entry for three answers
/// only, each a yes or no.
///
/// Built field by field, so neither is copied, and so a field added to
/// `VaultEntry` does not compile here until someone decides whether the
/// panel may read it.
pub fn shown_fields(entry: &VaultEntry) -> VaultEntry {
    let VaultEntry {
        id,
        title,
        username,
        url,
        notes: _,
        has_password,
        password_length,
        has_otp,
        updated,
        tags,
        starred,
        favicon,
        strength,
        group_path,
        in_recycle_bin,
        auto_type_enabled,
        auto_type_windows,
        custom_fields,
    } = entry;
    VaultEntry {
        id: id.clone(),
        title: title.clone(),
        username: username.clone(),
        url: url.clone(),
        notes: String::new(),
        has_password: *has_password,
        password_length: *password_length,
        has_otp: *has_otp,
        updated: updated.clone(),
        tags: tags.clone(),
        starred: *starred,
        // The icon only. The letter comes from the title and is not shown.
        favicon: Favicon {
            image: favicon.image.clone(),
            ..Favicon::default()
        },
        strength: *strength,
        group_path: group_path.clone(),
        in_recycle_bin: *in_recycle_bin,
        auto_type_enabled: *auto_type_enabled,
        auto_type_windows: auto_type_windows.clone(),
        custom_fields: custom_fields
            .iter()
            .filter(|field| !field.protected)
            .cloned()
            .collect(),
    }
}

/// What the footer says after a copy, until the selection or the query
/// changes. What failed goes to the error line instead ([`PanelError`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FooterNote {
    CopiedPassword,
    CopiedUser,
    CopiedCode,
    CopiedAddress,
    /// Text selected in the search, which the field copies itself.
    CopiedText,
    /// A copy key or a click came before the row had been in view for a
    /// moment. The clipboard is as it was, and someone about to paste should
    /// know; the next press works.
    CopyAgain,
    /// The same on a production system nobody picked. What to do first
    /// stands at the start of the line.
    PickBeforeCopying,
    /// The one-time code is about to end: the next one is copied when it
    /// starts. The preview counts down to it.
    WaitingForCode,
    /// What was typed while locked did not become the search.
    TypedDropped,
}

/// Where in the footer a note stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NotePlace {
    /// At the end of the first line, with a tick: something was copied.
    Confirmed,
    /// In the same place, without the tick: it was not.
    Refused,
    /// At the end of the second line, after the shortcuts.
    SecondLine,
}

impl FooterNote {
    fn place(self) -> NotePlace {
        match self {
            Self::CopiedPassword
            | Self::CopiedUser
            | Self::CopiedCode
            | Self::CopiedAddress
            | Self::CopiedText => NotePlace::Confirmed,
            Self::CopyAgain | Self::PickBeforeCopying => NotePlace::Refused,
            Self::WaitingForCode | Self::TypedDropped => NotePlace::SecondLine,
        }
    }

    fn text(self) -> SharedString {
        match self {
            Self::CopiedPassword => tr!("quick.footer.copied.password"),
            Self::CopiedUser => tr!("quick.footer.copied.user"),
            Self::CopiedCode => tr!("quick.footer.copied.one_time_code"),
            Self::CopiedAddress => tr!("quick.footer.copied.address"),
            Self::CopiedText => tr!("quick.footer.copied.text"),
            Self::CopyAgain => tr!("quick.footer.nothing_copied.again"),
            Self::PickBeforeCopying => tr!("quick.footer.nothing_copied.pick_first"),
            Self::WaitingForCode => tr!("quick.footer.waiting_for_code"),
            Self::TypedDropped => tr!("quick.footer.typed_dropped"),
        }
    }
}

/// What the panel copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Password,
    User,
    Code,
    Address,
}

impl Value {
    /// The command that copies this value, whose rules every way of copying
    /// it goes by: its key, the menu and a click in the preview.
    pub fn command(self) -> CommandId {
        match self {
            Self::Password => CommandId::ENTRY_COPY_PASSWORD,
            Self::User => CommandId::ENTRY_COPY_USERNAME,
            Self::Code => CommandId::ENTRY_COPY_CODE,
            Self::Address => CommandId::ENTRY_COPY_URL,
        }
    }
}

/// Whether a command may act on the selected row right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permit {
    Granted,
    /// A production system waits to be picked first.
    PickFirst,
    /// The row has not been fully in view for long enough.
    NotSeenYet,
    /// The command does not apply: no row, or the entry lacks what it needs.
    NotOffered,
}

/// What failed, as the line above the search says it. A failed copy says
/// which value it was about; none of the texts names an entry, a host or
/// what a value holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelError {
    /// The entry has the value, but it could not be copied.
    CopyFailed(Value),
    /// The entry does not have the value.
    NothingToCopy(Value),
    /// The website did not open: the entry has no http or https address.
    WebsiteFailed,
    /// SAP GUI did not start for the entry.
    SignInFailed,
    /// SAP GUI cannot take the entry's password: the launch file cannot
    /// carry one of its characters. Which one stays unsaid.
    PasswordRefused,
}

impl PanelError {
    pub fn text(self) -> SharedString {
        match self {
            Self::CopyFailed(value) => match value {
                Value::Password => tr!("quick.error.copy_failed.password"),
                Value::User => tr!("quick.error.copy_failed.user"),
                Value::Code => tr!("quick.error.copy_failed.one_time_code"),
                Value::Address => tr!("quick.error.copy_failed.address"),
            },
            Self::NothingToCopy(value) => match value {
                Value::Password => tr!("quick.error.nothing_to_copy.password"),
                Value::User => tr!("quick.error.nothing_to_copy.user"),
                Value::Code => tr!("quick.error.nothing_to_copy.one_time_code"),
                Value::Address => tr!("quick.error.nothing_to_copy.address"),
            },
            Self::WebsiteFailed => tr!("quick.error.website_failed"),
            Self::SignInFailed => tr!("quick.error.sign_in_failed"),
            Self::PasswordRefused => tr!("quick.error.password_refused"),
        }
    }
}

/// What the preview next to the list shows of the selected entry. The
/// password and the one-time code are not here: the panel reads them by
/// `entry_id` while it draws and never keeps them. No `Debug`: the title
/// and the user name are an entry's.
#[derive(Clone, PartialEq)]
pub struct PreviewModel {
    pub entry_id: String,
    pub title: SharedString,
    /// The user name in full; the view shortens it to the room it has.
    pub user: Option<SharedString>,
    pub has_password: bool,
    pub has_code: bool,
    /// The next one-time code is copied when it starts, so the preview
    /// counts down to it.
    pub waits_for_code: bool,
}

/// The most characters of a title the footer's sentence shows, so that the
/// user after it stays in view.
const TITLE_SHOWN: usize = 40;

/// `text` with its middle taken out once it is longer than `max`
/// characters, so that its start and its end both show.
fn shortened_in_the_middle(text: &str, max: usize) -> SharedString {
    let count = text.chars().count();
    if count <= max || max < 3 {
        return text.to_string().into();
    }
    let kept = max - 1;
    let head = kept.div_ceil(2);
    let tail = kept - head;
    let mut shown: String = text.chars().take(head).collect();
    shown.push('\u{2026}');
    shown.extend(text.chars().skip(count - tail));
    shown.into()
}

/// What the footer shows, decided here and drawn by `PanelFooter`. No
/// `Debug`: its words name the system and the user.
#[derive(Clone, PartialEq)]
pub struct FooterModel {
    /// What Return runs on the selected entry, or `None` when Return does
    /// nothing: no row, or a production system nobody picked.
    pub primary: Option<CommandId>,
    /// The first line: the keys and the words. The words say what Return
    /// does, with the target and the user where the entry has them, or why
    /// it waits; the keys are empty when the sentence names them itself.
    pub main: Option<(&'static str, SharedString)>,
    pub tone: FooterTone,
    /// The shortcuts on the second line.
    pub more: Vec<CommandId>,
    /// A sentence at the end of the second line, such as that other vaults
    /// are switched to in the main window.
    pub note: Option<SharedString>,
    /// What was just copied, at the end of the first line with a tick.
    pub confirmed: Option<SharedString>,
    /// That a copy did not happen, in the same place without the tick.
    pub refused: Option<SharedString>,
}

/// Guidance for this opening only. The view supplies the localized text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hint {
    MenuBarOverflow,
}

/// The panel's search, results and selection. Its `Debug` output gives the
/// length of the query, never the query: what someone types is often a
/// title.
#[derive(Clone)]
pub struct PanelVm {
    pub(crate) hint: Option<Hint>,
    query: String,
    results: Vec<Hit>,
    selection: ListSelection,
    /// The user picked the selected row with ↑, ↓ or ⌘1 to ⌘9. A row that
    /// is selected because it came first is not picked.
    explicit: bool,
    drawn: ResultsDrawn,
    /// Since when the selected row has been fully in view.
    in_view: RowInView,
    /// The entry whose next one-time code is copied as soon as it starts.
    waiting_code: Option<String>,
    /// When the panel last closed, on GPUI's clock.
    remembered_at: Option<Instant>,
    /// The name of the open vault, or `None` while no vault is open.
    vault_name: Option<SharedString>,
    /// Vaults unlocked besides the open one. The panel searches the open
    /// one only.
    parked_vaults: usize,
    footer_note: Option<FooterNote>,
    /// The entry a value was just copied from, by id, while its row flashes.
    flashing: Option<String>,
    /// What failed, for the line above the search.
    error: Option<PanelError>,
    /// The footer's menu is open.
    menu_open: bool,
    /// The vault was unlocked from the panel for this query, which was typed
    /// while it was locked: it was not open before the search.
    unlocked_for_query: bool,
}

impl std::fmt::Debug for PanelVm {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PanelVm")
            .field("query_len", &self.query.chars().count())
            .field("results", &self.results)
            .field("selection", &self.selection)
            .field("explicit", &self.explicit)
            .field("waiting_code", &self.waiting_code.is_some())
            .field("remembered_at", &self.remembered_at)
            .field("vault_open", &self.vault_name.is_some())
            .field("parked_vaults", &self.parked_vaults)
            .field("footer_note", &self.footer_note)
            .field("error", &self.error)
            .field("menu_open", &self.menu_open)
            .field("unlocked_for_query", &self.unlocked_for_query)
            .finish_non_exhaustive()
    }
}

impl Default for PanelVm {
    fn default() -> Self {
        Self {
            hint: None,
            query: String::new(),
            results: Vec::new(),
            selection: ListSelection::first(0),
            explicit: false,
            drawn: ResultsDrawn::new(),
            in_view: RowInView::new(),
            waiting_code: None,
            remembered_at: None,
            vault_name: None,
            parked_vaults: 0,
            footer_note: None,
            flashing: None,
            error: None,
            menu_open: false,
            unlocked_for_query: false,
        }
    }
}

impl PanelVm {
    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn results(&self) -> &[Hit] {
        &self.results
    }

    pub fn selection(&self) -> ListSelection {
        self.selection
    }

    /// The selected row, if any.
    pub fn selected(&self) -> Option<&Hit> {
        self.selection
            .index()
            .and_then(|index| self.results.get(index))
    }

    /// Whether the user picked the selected row.
    pub fn is_explicit(&self) -> bool {
        self.explicit
    }

    /// When the list first drew the current results.
    pub fn drawn(&self) -> &ResultsDrawn {
        &self.drawn
    }

    /// Since when the selected row has been fully in view.
    pub fn in_view(&self) -> &RowInView {
        &self.in_view
    }

    /// The open vault's name, or `None` while no vault is open, when the
    /// panel shows that it needs the main window.
    pub fn vault_name(&self) -> Option<&SharedString> {
        self.vault_name.as_ref()
    }

    pub fn parked_vaults(&self) -> usize {
        self.parked_vaults
    }

    /// Reads the open vault again for the current query. The selected entry
    /// stays selected where it is still listed; otherwise the first row is.
    pub fn refresh(&mut self, state: &AppState) {
        let VaultStatus::Open { path, .. } = state.vault_status() else {
            self.vault_name = None;
            self.parked_vaults = 0;
            self.set_results(Vec::new());
            return;
        };
        let name = vault_name(path);
        self.parked_vaults = state
            .unlocked_paths()
            .iter()
            .filter(|unlocked| *unlocked != path)
            .count();
        let hits = state
            .ranked_for_panel(&self.query, MAX_HITS)
            .iter()
            .map(|(entry, twins)| {
                let exact = names_exactly(entry, &self.query);
                Hit::new(entry, *twins, exact, &name)
            })
            .collect();
        self.vault_name = Some(name);
        self.set_results(hits);
    }

    /// A new query: the results for it, with the first row selected.
    pub fn set_query(&mut self, query: impl Into<String>, state: &AppState) {
        let query = query.into();
        if query == self.query {
            return;
        }
        self.query = query;
        self.results.clear();
        self.selection = ListSelection::first(0);
        self.explicit = false;
        self.in_view.clear();
        // The first row is selected again. If it was before, the list would
        // stay where it was scrolled to and hide the row.
        self.in_view.reveal();
        self.waiting_code = None;
        self.footer_note = None;
        self.menu_open = false;
        self.unlocked_for_query = false;
        self.refresh(state);
    }

    /// The query was typed while the vault was locked, and the panel has
    /// just unlocked it: the vault was not open before this search.
    pub fn note_unlocked_for_query(&mut self) {
        self.unlocked_for_query = true;
    }

    /// What Return has to pass for the results on screen, when what it runs
    /// touches no secret. `unlock_under_way` says whether a vault is still
    /// being unlocked. Only the selected row can be the one exact match that
    /// takes Return at once.
    pub fn return_gate(&self, unlock_under_way: bool) -> ReturnGate {
        let exact = self.results.iter().filter(|hit| hit.exact).count();
        ReturnGate {
            results_drawn_at: self.drawn.at(),
            all_vaults_done: !unlock_under_way,
            single_exact_hit_in_open_vault_not_production: self.selected().is_some_and(|hit| {
                hit.exact
                    && !hit.production
                    && exact_hit_takes_return_at_once(exact, !self.unlocked_for_query, &hit.kind)
            }),
        }
    }

    /// Whether `command` may act on the selected row at `now`. The one
    /// question in front of everything that touches a secret, and of the
    /// copy of the user name: Return, the copy keys, the rows of the menu
    /// and a click in the preview all ask it. `unlock_under_way` says
    /// whether a vault is still being unlocked.
    ///
    /// First the command table's answer, with the rule for production
    /// systems; then whether the row has been fully in view for 300 ms. A
    /// command that touches nothing secret only needs the first.
    pub fn permit(&self, command: CommandId, unlock_under_way: bool, now: Instant) -> Permit {
        match self.enablement(command) {
            Enablement::Hidden => return Permit::NotOffered,
            Enablement::Disabled(_) => return Permit::PickFirst,
            Enablement::Enabled => {}
        }
        let since = self
            .selection
            .index()
            .and_then(|index| self.in_view.since(index));
        if !command.waits_for_the_row() || row_was_seen(since, !unlock_under_way, now) {
            Permit::Granted
        } else {
            Permit::NotSeenYet
        }
    }

    /// The command Return runs at `now`, or `None` when Return is dropped. A
    /// main action that touches a secret goes by [`Self::permit`]; opening a
    /// website and showing the entry go by [`Self::return_gate`], which lets
    /// one exact match through at once.
    pub fn return_runs(&self, unlock_under_way: bool, now: Instant) -> Option<CommandId> {
        let command = self.footer().primary?;
        let runs = if command.waits_for_the_row() {
            self.permit(command, unlock_under_way, now) == Permit::Granted
        } else {
            return_accepted(&self.return_gate(unlock_under_way), now)
        };
        runs.then_some(command)
    }

    /// The selected entry's one-time code is about to end: the next one is
    /// copied when it starts, unless something ends the wait before. Asking
    /// for the code picks the row, so that its preview, where the countdown
    /// stands, is there from an empty search too.
    pub fn wait_for_code(&mut self) {
        let Some(hit) = self.selected() else {
            return;
        };
        self.waiting_code = Some(hit.entry_id.clone());
        self.explicit = true;
        self.footer_note = Some(FooterNote::WaitingForCode);
        self.error = None;
    }

    /// The entry whose next one-time code is waited for.
    pub fn waiting_code(&self) -> Option<&str> {
        self.waiting_code.as_deref()
    }

    /// Ends the wait for the next one-time code, and what the footer says
    /// about it.
    pub fn cancel_waiting_code(&mut self) {
        self.waiting_code = None;
        if self.footer_note == Some(FooterNote::WaitingForCode) {
            self.footer_note = None;
        }
    }

    /// The selection moved or the results changed: a wait for another
    /// entry's code is over.
    fn keep_wait_for_selected_only(&mut self) {
        let selected = self.selected().map(|hit| hit.entry_id.as_str());
        if self.waiting_code.as_deref() != selected {
            self.cancel_waiting_code();
        }
    }

    fn set_results(&mut self, hits: Vec<Hit>) {
        let shown = self.selected().cloned();
        let kept = shown.as_ref().map(|hit| hit.entry_id.clone());
        let same_rows = hits.len() == self.results.len()
            && hits
                .iter()
                .zip(&self.results)
                .all(|(new, old)| new.entry_id == old.entry_id);
        if !same_rows {
            self.drawn.clear();
        }
        self.results = hits;
        let index = kept.and_then(|id| self.results.iter().position(|hit| hit.entry_id == id));
        match index {
            Some(index) => self.selection = ListSelection::new(Some(index), self.results.len()),
            None => {
                self.selection = ListSelection::first(self.results.len());
                self.explicit = false;
                // What the footer said was about the entry that is gone.
                if shown.is_some() {
                    self.footer_note = None;
                }
            }
        }
        // The same entry in the same words, wherever it is listed now: a row
        // that moved has a time of its own.
        if self.selected() != shown.as_ref() {
            self.in_view.clear();
        }
        self.keep_wait_for_selected_only();
    }

    /// ↑ (`-1`) or ↓ (`1`). The selection stops at the first and the last
    /// row, and the row it lands on counts as picked. While Return waits for
    /// the highlighted production system to be picked, ↓ picks that one and
    /// stays, as the footer says it does; the next ↓ moves on.
    pub fn move_selection(&mut self, delta: isize) {
        if self.results.is_empty() {
            return;
        }
        let picks_in_place = delta > 0 && matches!(self.returns(), Enablement::Disabled(_));
        if !picks_in_place {
            self.selection = move_selection(self.selection, delta);
        }
        self.picked();
    }

    /// The user picked the row that is selected now. The list scrolls to it,
    /// also when it was selected before and had been scrolled away.
    fn picked(&mut self) {
        self.explicit = true;
        self.menu_open = false;
        self.in_view.reveal();
        self.keep_wait_for_selected_only();
        if self.waiting_code.is_none() {
            self.footer_note = None;
        }
    }

    /// ⌘ and `number`, 1 to 9: picks that row and scrolls it into view. A
    /// number past the end of the list changes nothing.
    pub fn select_number(&mut self, number: u8) {
        let next = select_by_number(self.selection, number);
        if next.index() != Some(usize::from(number).wrapping_sub(1)) {
            return;
        }
        self.selection = next;
        self.picked();
    }

    /// Counts `parked` vaults as unlocked besides the open one, for tests
    /// that cannot park a vault in `AppState`.
    #[cfg(test)]
    pub(crate) fn assume_parked_vaults(&mut self, parked: usize) {
        self.parked_vaults = parked;
    }

    /// Shows `note` in the footer until the selection or the query changes.
    /// An earlier failure is over then, and so is a wait for a one-time
    /// code: the last copy is the one that counts.
    pub fn note(&mut self, note: FooterNote) {
        self.footer_note = Some(note);
        self.error = None;
        self.waiting_code = None;
    }

    /// The row of the entry with this id shows the color of the copy flash,
    /// until this is called with `None`.
    pub fn flash(&mut self, entry_id: Option<String>) {
        self.flashing = entry_id;
    }

    /// The row that flashes now.
    pub fn flashing_row(&self) -> Option<usize> {
        let id = self.flashing.as_ref()?;
        self.results.iter().position(|hit| hit.entry_id == *id)
    }

    /// Shows `error` in the line above the search until the next key. What
    /// the footer confirmed before is no longer the latest news and goes.
    pub fn fail(&mut self, error: PanelError) {
        self.error = Some(error);
        self.footer_note = None;
        self.waiting_code = None;
    }

    /// What the line above the search says, if anything failed.
    pub fn error(&self) -> Option<PanelError> {
        self.error
    }

    /// A key was pressed: the line above the search goes. Says whether it
    /// was there.
    pub fn clear_error(&mut self) -> bool {
        self.error.take().is_some()
    }

    /// Whether the footer's menu is open.
    pub fn menu_open(&self) -> bool {
        self.menu_open
    }

    pub fn set_menu_open(&mut self, open: bool) {
        self.menu_open = open;
    }

    /// The search names nothing in the open vault: the panel says so, with
    /// the vault's name.
    pub fn no_match(&self) -> bool {
        self.vault_name.is_some() && !self.query.trim().is_empty() && self.results.is_empty()
    }

    /// The open vault has no entry to list, and nothing is typed.
    pub fn nothing_saved(&self) -> bool {
        self.vault_name.is_some() && self.query.trim().is_empty() && self.results.is_empty()
    }

    /// The preview of the selected entry, once something is typed or the
    /// row was picked; `None` from an empty search with a row that only
    /// came first.
    pub fn preview(&self) -> Option<PreviewModel> {
        if self.query.trim().is_empty() && !self.explicit {
            return None;
        }
        let hit = self.selected()?;
        Some(PreviewModel {
            entry_id: hit.entry_id.clone(),
            title: hit.title.clone(),
            user: (!hit.user.trim().is_empty()).then(|| hit.user.trim().to_string().into()),
            has_password: hit.has_password,
            has_code: hit.has_otp,
            waits_for_code: self.waiting_code.as_deref() == Some(hit.entry_id.as_str()),
        })
    }

    /// The commands the footer's menu lists: those of the command table that
    /// the panel offers and that are available for the selected row, in the
    /// table's order. Return's row names the entry's main action, as the
    /// footer does; while a production system waits to be picked, that row
    /// and the copies that wait with it are left out. A main action with a
    /// row of its own, copying the password or showing the entry, is listed
    /// once, and so is opening the website, which Open address would do
    /// again.
    pub fn menu(&self) -> Vec<CommandId> {
        let ctx = self.command_ctx();
        let mut rows = Vec::new();
        for (spec, enablement) in registry::for_surface(Surface::Panel, &ctx) {
            if enablement != Enablement::Enabled {
                continue;
            }
            let id = if spec.id == CommandId::ENTRY_PRIMARY {
                match self.selected() {
                    Some(hit) => hit.main_action(),
                    None => continue,
                }
            } else {
                spec.id
            };
            if !rows.contains(&id) {
                rows.push(id);
            }
        }
        if rows.contains(&CommandId::ENTRY_OPEN_WEBSITE) {
            rows.retain(|id| *id != CommandId::ENTRY_OPEN_URL);
        }
        rows
    }

    /// Whether Return may run the selected row's main action now, as the
    /// command table says: `Disabled` while a production system waits to be
    /// picked.
    fn returns(&self) -> Enablement {
        self.enablement(CommandId::ENTRY_PRIMARY)
    }

    /// What the command table says about `command` for the selected row.
    fn enablement(&self, command: CommandId) -> Enablement {
        registry::command(command).map_or(Enablement::Hidden, |spec| {
            (spec.enabled)(&self.command_ctx())
        })
    }

    /// What the command table's availability rules need to know about the
    /// panel now.
    fn command_ctx(&self) -> CommandCtx {
        CommandCtx {
            locked: self.vault_name.is_none(),
            query_empty: self.query.trim().is_empty(),
            selection: self.selected().map(|hit| Selection {
                kind: hit.kind_for_the_production_rule(),
                ..hit.selection(self.explicit)
            }),
        }
    }

    /// The panel closed at `now`. What was on screen is gone with it: the
    /// next window has to show the results, and the selected row, anew. The
    /// row stays selected but is not picked any more, so that nothing acts
    /// on a production system nobody picked in the opening it happens in.
    pub fn remember(&mut self, now: Instant) {
        self.drawn.clear();
        self.in_view.clear();
        self.explicit = false;
        self.waiting_code = None;
        // The timer that ends the flash went with the panel's view.
        self.flashing = None;
        self.hint = None;
        self.remembered_at = Some(now);
        self.footer_note = None;
        self.error = None;
        self.menu_open = false;
    }

    /// The panel opens at `now`: a search older than [`MEMORY`] is
    /// forgotten, with its selection.
    pub fn forget_if_stale(&mut self, now: Instant) {
        let stale = self
            .remembered_at
            .is_some_and(|closed| now.saturating_duration_since(closed) >= MEMORY);
        if stale {
            self.forget();
        }
    }

    /// Forgets the search, the results and the selection, as locking does.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// The other listed rows that show the same SID and client as `hit`.
    /// Read from what the rows show, so a protected SID or client pairs with
    /// nothing.
    fn rows_of_the_same_system(&self, hit: &Hit) -> Vec<&Hit> {
        let Some(system) = sid_and_client(&hit.kind) else {
            return Vec::new();
        };
        self.results
            .iter()
            .filter(|other| other.entry_id != hit.entry_id)
            .filter(|other| sid_and_client(&other.kind).as_ref() == Some(&system))
            .collect()
    }

    /// What the footer shows for the selected row.
    pub fn footer(&self) -> FooterModel {
        let noted = |place: NotePlace| {
            self.footer_note
                .filter(|note| note.place() == place)
                .map(FooterNote::text)
        };
        let confirmed = noted(NotePlace::Confirmed);
        let refused = noted(NotePlace::Refused);
        let news = noted(NotePlace::SecondLine);
        // News about what was just typed comes before the count of twins.
        let has_news = news.is_some();
        let note =
            news.or_else(|| (self.parked_vaults > 0).then(|| tr!("quick.footer.other_vaults")));
        if self.vault_name.is_none() {
            return FooterModel {
                primary: None,
                main: Some(("cmd-o", tr!("action.open.label"))),
                tone: FooterTone::Normal,
                more: Vec::new(),
                note: None,
                confirmed: None,
                refused: None,
            };
        }
        let Some(hit) = self.selected() else {
            return FooterModel {
                primary: None,
                main: None,
                tone: FooterTone::Normal,
                more: Vec::new(),
                note,
                confirmed,
                refused,
            };
        };
        let main_action = hit.main_action();
        let same_system = self.rows_of_the_same_system(hit);
        let titled = same_system
            .iter()
            .any(|other| other.title.trim() != hit.title.trim());
        let (primary, main, tone) = match self.returns() {
            Enablement::Enabled => (
                Some(main_action),
                Some(("enter", main_words(hit, titled))),
                FooterTone::Normal,
            ),
            Enablement::Disabled(_) => (
                None,
                Some(("", tr!("quick.footer.prd_select_first"))),
                FooterTone::ProductionSelectFirst,
            ),
            Enablement::Hidden => (None, None, FooterTone::Normal),
        };
        // A twin of the selected row is counted, unless the footer says
        // that Return waits for a production system to be picked. The search
        // counts no row whose title goes on after the client; next to
        // another row that shows the same system it counts here.
        let twins = hit.twins.max(same_system.len() + 1);
        let tone = if tone == FooterTone::Normal && twins > 1 && !has_news {
            FooterTone::Tie(tp!("quick.results.same_matches", twins))
        } else {
            tone
        };
        // Only what works now: a copy that waits for a production system to
        // be picked is not offered next to the sentence that says so.
        let works = |id| self.enablement(id) == Enablement::Enabled;
        let mut more = Vec::new();
        if primary != Some(CommandId::ENTRY_COPY_PASSWORD) && works(CommandId::ENTRY_COPY_PASSWORD)
        {
            more.push(CommandId::ENTRY_COPY_PASSWORD);
        } else if works(CommandId::ENTRY_COPY_USERNAME) {
            more.push(CommandId::ENTRY_COPY_USERNAME);
        }
        // The footer has room for three, or for two and a sentence.
        let has_room = note.is_none() && !matches!(tone, FooterTone::Tie(_));
        if has_room && works(CommandId::ENTRY_COPY_CODE) {
            more.push(CommandId::ENTRY_COPY_CODE);
        }
        // How to end the wait for a code is the longest of the sentences.
        let waits = self.footer_note == Some(FooterNote::WaitingForCode);
        if primary != Some(CommandId::ENTRY_SHOW_IN_APP) && !waits {
            more.push(CommandId::ENTRY_SHOW_IN_APP);
        }
        FooterModel {
            primary,
            main,
            tone,
            more,
            note,
            confirmed,
            refused,
        }
    }
}

/// What Return does for `hit`, in words: signing in names the system, the
/// client and the user, when the entry has all three and signing in uses
/// exactly that client and user. `titled` says that another row shows the
/// same system under another title; the entry's title stands for the system
/// and the client then.
fn main_words(hit: &Hit, titled: bool) -> SharedString {
    match (hit.main_action(), &hit.kind) {
        (CommandId::ENTRY_SAP_LOGIN, EntryKind::Sap(sap)) => {
            let sid = sap.sid.as_ref().map(|sid| sid.as_str().to_string());
            let login = shown_login(sap).filter(|_| hit.login_as_shown);
            match (sid, login) {
                (Some(sid), Some((client, user))) => {
                    let target = if titled {
                        shortened_in_the_middle(hit.title.trim(), TITLE_SHOWN)
                    } else {
                        tr!("quick.footer.sap_system", sid = sid, client = client)
                    };
                    tr!("quick.footer.sap_login", target = target, user = user)
                }
                _ => registry::primary_label(&hit.selection(true)),
            }
        }
        (CommandId::ENTRY_OPEN_WEBSITE, _) => tr!("quick.footer.open_website"),
        (CommandId::ENTRY_COPY_PASSWORD, _) => tr!("quick.footer.copy_password"),
        _ => registry::primary_label(&hit.selection(true)),
    }
}

/// Whether `query` names `entry` exactly, the way the search puts such an
/// entry first: its whole title, or the SID and client of the SAP system it
/// names, read without its notes and its protected fields. Neither case nor
/// runs of whitespace count. When the SID and the client come from the
/// title, the title has to be them and nothing else, or them and one role
/// word: "NHP 100" and "NHP 100 PRD" name NHP 100, "NHP 100 Nordhafen alt"
/// does not, unless its fields name it.
///
/// The search keeps this rule to itself, in a module the panel cannot reach,
/// and lists the panel's rows without their tiers.
/// `names_exactly_as_the_search_does` in `app::search::panel` holds the two
/// together.
pub fn names_exactly(entry: &VaultEntry, query: &str) -> bool {
    let query = normalize(query);
    if query.is_empty() {
        return false;
    }
    if normalize(&entry.title) == query {
        return true;
    }
    if !query.contains(' ') {
        return false;
    }
    system_named(&shown_fields(entry)).is_some_and(|system| system == query)
}

/// "nhp 100" for the SAP system `entry` names, read from its fields, or
/// from its title when the title names only the system.
fn system_named(entry: &VaultEntry) -> Option<String> {
    let identifier = sid_and_client(&kinds::classify(entry, None))?;
    let Some((sid, client)) = kinds::title_pattern(&entry.title) else {
        return Some(identifier);
    };
    if identifier == identifier_of(&sid, &client)
        && names_only_the_system(&entry.title, &sid, &client)
    {
        return Some(identifier);
    }
    let fields_only = VaultEntry {
        title: String::new(),
        ..entry.clone()
    };
    sid_and_client(&kinds::classify(&fields_only, None))
}

/// Whether `title` is `sid` and `client` and nothing else, or followed by
/// one role word.
fn names_only_the_system(title: &str, sid: &Sid, client: &str) -> bool {
    let mut words = title.split_whitespace();
    words.next() == Some(sid.as_str())
        && words.next() == Some(client)
        && words
            .next()
            .is_none_or(|role| SapRole::parse(role).is_some())
        && words.next().is_none()
}

fn sid_and_client(kind: &EntryKind) -> Option<String> {
    let EntryKind::Sap(kinds::SapSystem {
        sid: Some(sid),
        client: Some(client),
        ..
    }) = kind
    else {
        return None;
    };
    Some(identifier_of(sid, client))
}

fn identifier_of(sid: &Sid, client: &str) -> String {
    normalize(&format!("{} {client}", sid.as_str()))
}

/// Lowercase words joined by single spaces.
fn normalize(text: &str) -> String {
    text.split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The most characters of a name read from the disk the panel shows.
pub const NAME_MAX: usize = 60;

/// `text` as the panel may show a name it read from the disk, such as a
/// vault's file name: without control characters and the characters that
/// turn the writing direction, and cut after [`NAME_MAX`] characters. The
/// open panel and the locked panel both show names through it.
pub fn display_untrusted(text: &str) -> SharedString {
    let mut shown: String = text
        .chars()
        .filter(|c| !c.is_control() && !turns_direction(*c))
        .collect();
    if shown.chars().count() > NAME_MAX {
        shown = shown.chars().take(NAME_MAX).collect();
        shown.push('\u{2026}');
    }
    shown.into()
}

/// The marks that turn the writing direction around, so that a name could
/// read differently from what it is: every character Unicode lists as
/// `Bidi_Control`, the Arabic letter mark U+061C among them.
fn turns_direction(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// The vault's name without `.kdbx`, as the panel shows it.
pub fn vault_name(path: &Path) -> SharedString {
    display_untrusted(
        &path
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
    )
}

/// The address the panel may open for an entry: http and https only, and
/// an address without a scheme as https, the way the main window opens it.
/// Anything else, `javascript:` and `file:` among them, is `None`.
pub fn web_url(url: &str) -> Option<String> {
    let url = url.trim();
    match UrlKind::of(url) {
        UrlKind::Web => {
            let lower = url.to_ascii_lowercase();
            if lower.starts_with("http://") || lower.starts_with("https://") {
                Some(url.to_string())
            } else {
                Some(format!("https://{url}"))
            }
        }
        UrlKind::Empty | UrlKind::Other => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_http_and_https_addresses_open() {
        assert_eq!(
            web_url("https://login.example.com").as_deref(),
            Some("https://login.example.com")
        );
        assert_eq!(
            web_url(" HTTP://intranet.example/start ").as_deref(),
            Some("HTTP://intranet.example/start")
        );
        assert_eq!(
            web_url("mail.example.com/login").as_deref(),
            Some("https://mail.example.com/login"),
            "an address without a scheme opens as https"
        );
        for refused in [
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "file:///etc/passwd",
            "ftp://files.example",
            "data:text/html,hello",
            "vbscript:run",
            "localhost:8080",
            "https://",
            "",
            "   ",
        ] {
            assert_eq!(web_url(refused), None, "{refused:?} would open");
        }
    }

    #[test]
    fn a_search_is_kept_for_two_minutes_after_the_panel_closes() {
        let start = Instant::now();
        let mut vm = PanelVm {
            query: "nh".to_string(),
            explicit: true,
            flashing: Some("1".to_string()),
            ..PanelVm::default()
        };
        vm.remember(start);
        assert!(!vm.is_explicit(), "a pick ends with the panel");
        assert_eq!(vm.flashing, None, "and so does the flash of a copy");
        // Two minutes, written out: the rule, not whatever the constant says.
        vm.forget_if_stale(start + Duration::from_secs(119));
        assert_eq!(vm.query(), "nh");
        vm.forget_if_stale(start + Duration::from_secs(120));
        assert_eq!(vm.query(), "");
        // Never remembered, never forgotten for being old.
        let mut fresh = PanelVm {
            query: "x".to_string(),
            ..PanelVm::default()
        };
        fresh.forget_if_stale(start + Duration::from_secs(1200));
        assert_eq!(fresh.query(), "x");
    }
}
