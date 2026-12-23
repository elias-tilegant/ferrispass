//! The quick access panel's model: what it searched for, what it found,
//! which row is selected, what its bar says and what its action list offers.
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
//!   user has not picked with ↓, ⌘1 to ⌘9 or a click. The bar says so
//!   instead of naming an action, and [`PanelVm::main_action`] is `None`.
//!   The rule itself is the registry's, the availability of those commands;
//!   this model asks it. The first ↓ picks the highlighted production system
//!   and stays on it. A pick counts until the panel closes; the search and
//!   its selection are kept, the pick is not.
//! - The same commands act only on a row that has been fully in view for
//!   300 ms ([`PanelVm::permit`]). The time starts anew when the selection
//!   moves, when the results or the selected row change, when the row is
//!   scrolled away and when the panel opens again. A key that comes earlier
//!   is dropped, never kept.
//! - When the selected row stands for the same system as other rows, the
//!   same SID and client at two customers, say, the bar counts them
//!   ("2 identical matches"), and its sentence names the row's title where
//!   the titles differ. While Return waits for a production system to
//!   be picked, the bar says that instead.
//! - A row is named after its entry: kind and title, the role in words, the
//!   client, the user and the vault. The row shows the role as one word,
//!   such as "Production", never as the letters SAP has for it.
//! - A login is called one only when it has the address of a website, and an
//!   entry with a text and nothing else is a note. What nothing tells is not
//!   called anything.
//! - Rows that would read the same say what tells them apart: the folder
//!   they are in, or the host they lead to.
//! - The panel shows an entry without its notes and its protected custom
//!   fields ([`shown_fields`]): neither reaches a row, the preview or the
//!   bar. Four answers also read the whole entry, each a yes or no: whether
//!   it is a production system, which it is when the fields the row shows
//!   say so or the whole entry does, whether it is a note, whether SAP GUI
//!   has a host and an instance to sign in to, and whether signing in uses
//!   the client and the user the row shows. The bar names them only then.
//! - What Return does follows from what the entry has, in one place
//!   (`registry::primary_command`): the bar, the action list and Return
//!   never disagree, and none promises an action that has to fail.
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
//! - The selected entry shows in a preview next to the list
//!   ([`PanelVm::preview`]), from the first row on, so that nothing moves
//!   when something is typed. The model holds which entry and what of it may
//!   show. It knows that there is a password and a one-time code and holds
//!   neither.
//! - The bar is one line ([`PanelVm::bar`]): at its start what Return does,
//!   or why it waits, or what failed; after it one short state. While that
//!   state is news, such as a copy or a copy that did not happen, the action
//!   stands there in its short word and leaves it the room. Otherwise a
//!   sentence too long for the bar loses the end of a title and of the name
//!   before an `@`, never the system, the client or the user. What failed
//!   ([`PanelError`]) is set by the action and gone with the next key. Its
//!   texts name no entry.
//! - The action list is the command table's view of the selected row
//!   ([`PanelVm::actions`]). While it is open the arrows and Return are its
//!   own, and the bar says what its selected row does. It closes with a new
//!   query, a pick in the results and another selected entry; a change that
//!   leaves the entry selected, as after a sync, makes the list anew with
//!   the arrows on the same command.
//! - Nothing here writes to a log, and no text here holds a password or a
//!   one-time code.

use std::path::Path;
use std::time::{Duration, Instant};

use gpui::{Keystroke, SharedString};

use crate::app::kinds::{self, EntryKind, SapRole, SapSystem, Sid};
use crate::app::registry::{
    self, CommandCtx, CommandId, Enablement, SelectedKind, Selection, Surface, UrlKind,
};
use crate::app::services::copy_clock::CopyShown;
use crate::app::unlock::locked_panel::{
    ReturnGate, exact_hit_takes_return_at_once, return_accepted, row_was_seen,
};
use crate::app::{AppState, VaultStatus};
use crate::domain::{Favicon, FaviconImage, VaultEntry};
use crate::launch::{
    self,
    sap::{KEY_CLIENT, KEY_HOST, KEY_USER, normalize_client},
};
use crate::ui::ds::components::{
    ActionKey, Actions, BarNotice, BarStatus, GivesWay, ListSelection, ResultsDrawn, RowInView,
    RowParts, Shortcut, ThreadState, move_selection, select_by_number,
};
use crate::{tp, tr};

/// The most rows the panel lists, one for each of ⌘1 to ⌘9.
pub const MAX_HITS: usize = 9;

/// How long the panel keeps a search and its selection after it closes.
pub const MEMORY: Duration = Duration::from_secs(2 * 60);

/// One row of the panel: the entry it stands for, by id, and what the row
/// and the bar show of it. Its `Debug` output leaves out everything but
/// the id and the flags: the title, the user and the host stay out of any
/// log a `{:?}` could reach.
#[derive(Clone, PartialEq)]
pub struct Hit {
    pub entry_id: String,
    /// The entry's title, for the preview's heading.
    pub title: SharedString,
    /// The entry's user name field, which Cmd+C copies.
    pub user: SharedString,
    /// What the entry is, under the preview's title: its role or its kind in
    /// words, and the client of an SAP system. Empty when nothing says what
    /// it is.
    pub about: SharedString,
    /// The entry's address. The card that shows it leaves out a password.
    pub address: SharedString,
    /// The folders the entry is in, the outermost first.
    folder: Vec<String>,
    /// Where the entry leads, for a row that would read like another one.
    host: SharedString,
    pub parts: RowParts,
    pub kind: EntryKind,
    /// The icon a web login has in the vault, for its tile.
    pub icon: Option<FaviconImage>,
    /// The word for an SAP system's role at the end of the row, "Quality".
    pub role: Option<SharedString>,
    /// All the entry holds is a text ([`is_note`]).
    pub note: bool,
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
    /// SAP GUI's launch file, so the bar may name them.
    login_as_shown: bool,
}

impl Hit {
    /// The row for `entry`, read from [`shown_fields`]: its notes and its
    /// protected custom fields reach neither the row nor the bar. Four
    /// answers also read the whole entry, protected fields included, each a
    /// yes or no that keeps no value of such a field:
    ///
    /// - Whether the entry is a production system: it is when the fields
    ///   the row shows make it one, or when the whole entry does. A
    ///   production role in a protected `SAP_ROLE` makes it one: a row the
    ///   shown fields make an SAP system says "Production", a row they make
    ///   a web login or remote access says nothing of the kind, and Return
    ///   waits for either as for any production system. A
    ///   protected field can add production but never take it away: a
    ///   protected `SAP_ROLE` of QAS leaves NHP 100, whose SID says
    ///   production, a production system, so an empty search does not sign
    ///   in to it.
    /// - Whether the entry is a note, a text and nothing else ([`is_note`]).
    /// - Whether the entry has the host and the instance SAP GUI needs. The
    ///   launch reads protected fields too, so an entry the row shows as an
    ///   SAP system still signs in when it protects these two.
    /// - Whether signing in puts exactly the client and the user the row
    ///   shows into SAP GUI's launch file, which reads protected fields too
    ///   ([`signs_in_as`]). The bar names them only then, so it never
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
        let role = match &kind {
            EntryKind::Sap(sap) => sap.role.map(role_on_the_row),
            EntryKind::Remote(_) | EntryKind::Web(_) => None,
        };
        let note = is_note(entry, &kind);
        Self {
            entry_id: entry.id.clone(),
            title: shown.title.clone().into(),
            user: shown.username.clone().into(),
            about: about(&kind, UrlKind::of(&shown.url), note),
            address: shown.url.trim().to_string().into(),
            folder: shown.group_path.clone(),
            host: host(&shown, &kind),
            parts: row_parts(&shown, &kind, note, vault),
            icon: match &kind {
                EntryKind::Web(_) => shown.favicon.image.clone(),
                EntryKind::Sap(_) | EntryKind::Remote(_) => None,
            },
            production,
            role,
            note,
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

    /// Puts `word`, which tells the entry from one like it, on the row and
    /// under the preview's title.
    fn say(&mut self, word: SharedString) {
        self.about = if self.about.is_empty() {
            word.clone()
        } else {
            format!("{} \u{b7} {word}", self.about).into()
        };
        self.parts = self.parts.clone().apart(word);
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

    /// What Return does for the entry, once it may. The bar, the action list
    /// and Return all ask here.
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

/// The role as the row shows it, one word at its end.
fn role_on_the_row(role: SapRole) -> SharedString {
    match role {
        SapRole::Prd => tr!("glossary.role_in_a_list.production"),
        SapRole::Qas => tr!("glossary.role_in_a_list.quality"),
        SapRole::Dev => tr!("glossary.role_in_a_list.development"),
        SapRole::Sbx => tr!("glossary.role_in_a_list.sandbox"),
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

/// Whether a text is all `entry` of `kind` holds: there is something in its
/// notes, and it has no user name, password, one-time code, address or field
/// of its own. This reads the whole entry, the notes and the protected fields
/// too, and keeps only the answer.
fn is_note(entry: &VaultEntry, kind: &EntryKind) -> bool {
    let is_empty = |text: &str| text.trim().is_empty();
    matches!(kind, EntryKind::Web(_))
        && !is_empty(&entry.notes)
        && is_empty(&entry.username)
        && is_empty(&entry.url)
        && !entry.has_password
        && !entry.has_otp
        && entry.custom_fields.is_empty()
}

/// The kind of an entry as a word. Every entry that is nothing else counts as
/// a web login, a door code and a membership number too, so it is called a
/// login only when it has the address of a website. A `note` is one because a
/// text is all it holds. Without either there is no word for it.
fn kind_word(kind: &EntryKind, url: UrlKind, note: bool) -> SharedString {
    match kind {
        EntryKind::Sap(_) => tr!("glossary.type.sap_system"),
        EntryKind::Remote(_) => tr!("glossary.type.remote_access"),
        EntryKind::Web(_) if note => tr!("glossary.type.secure_note"),
        EntryKind::Web(_) if url == UrlKind::Web => tr!("glossary.type.web_login"),
        EntryKind::Web(_) => SharedString::default(),
    }
}

/// Where an entry of `kind` leads: the host of an SAP system or of a website.
/// Empty for an address that is not one of a website, which may hold anything.
fn host(entry: &VaultEntry, kind: &EntryKind) -> SharedString {
    if let EntryKind::Sap(_) = kind {
        let host = entry.custom_fields.iter().find(|f| f.key == KEY_HOST);
        return host.map_or_else(SharedString::default, |host| {
            host.value.trim().to_string().into()
        });
    }
    web_url(&entry.url)
        .and_then(|url| url::Url::parse(&url).ok())
        .and_then(|url| url.host_str().map(|host| host.to_string().into()))
        .unwrap_or_default()
}

/// Gives rows that would read the same what tells them apart, the first of
/// these that does it best: the name of the folder, all the folders on the
/// way to it, the host. The panel shows nothing else that could, and when
/// all of it is the same too, the bar still says that there are several.
fn tell_apart(hits: &mut [Hit]) {
    let told: [fn(&Hit) -> SharedString; 3] = [
        |hit| hit.folder.last().cloned().unwrap_or_default().into(),
        |hit| hit.folder.join(" / ").into(),
        |hit| hit.host.clone(),
    ];
    let names: Vec<SharedString> = hits.iter().map(|hit| hit.parts.accessible_name()).collect();
    for (index, name) in names.iter().enumerate() {
        let alike: Vec<usize> = (0..hits.len()).filter(|at| names[*at] == *name).collect();
        // Once for all of them, at the first.
        if alike.len() < 2 || alike[0] != index {
            continue;
        }
        let kinds = |tell: &fn(&Hit) -> SharedString| {
            let mut words: Vec<SharedString> = alike.iter().map(|at| tell(&hits[*at])).collect();
            words.sort();
            words.dedup();
            words.len()
        };
        let mut best = (1, None);
        for tell in &told {
            let count = kinds(tell);
            if count > best.0 {
                best = (count, Some(tell));
            }
        }
        let Some(tell) = best.1 else {
            continue;
        };
        for at in alike {
            let word = tell(&hits[at]);
            if !word.trim().is_empty() {
                hits[at].say(word);
            }
        }
    }
}

/// What an entry of `kind` is, for the line under the preview's title: an
/// SAP system by its role, "Production system · Client 100", and any other
/// entry by its kind.
fn about(kind: &EntryKind, url: UrlKind, note: bool) -> SharedString {
    let EntryKind::Sap(sap) = kind else {
        return kind_word(kind, url, note);
    };
    let word = sap
        .role
        .map_or_else(|| kind_word(kind, url, note), role_word);
    match client_words(sap) {
        Some(client) => format!("{word} \u{b7} {client}").into(),
        None => word,
    }
}

/// The client of an SAP system as it is read, "Client 100", if it has one.
fn client_words(sap: &SapSystem) -> Option<SharedString> {
    sap.client
        .as_deref()
        .map(str::trim)
        .filter(|client| !client.is_empty())
        .map(|client| format!("{} {client}", tr!("glossary.sap_client")).into())
}

/// What a row says about `entry` of `kind` in `vault`: the kind and the
/// title, the role in words, the client, the user and the vault. A part the
/// entry does not have is left out. `note` says that a text is all there is
/// in it ([`is_note`]).
pub fn row_parts(
    entry: &VaultEntry,
    kind: &EntryKind,
    note: bool,
    vault: &SharedString,
) -> RowParts {
    let word = kind_word(kind, UrlKind::of(&entry.url), note);
    let mut parts = RowParts::new(word, entry.title.clone());
    let mut user = entry.username.trim().to_string();
    if let EntryKind::Sap(sap) = kind {
        if let Some(role) = sap.role {
            parts = parts.role_word(role_word(role));
        }
        if let Some(client) = client_words(sap) {
            parts = parts.client(client);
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
/// name or the bar. `Hit::new` reads the whole entry for four answers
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

/// What the bar says after a copy or a key, until the selection or the query
/// changes. What failed is a notice instead ([`PanelError`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarNote {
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

impl BarNote {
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

    /// The note as the bar's status while `copy` is what the clipboard holds
    /// of ours. "Password copied" stands there only as long as that is still
    /// true, with the seconds the thread shows. `None` once it is not.
    fn status(self, copy: CopyShown) -> Option<BarStatus> {
        match self {
            Self::CopiedPassword | Self::CopiedUser | Self::CopiedCode | Self::CopiedAddress => {
                copy.held
                    .then(|| BarStatus::copied(self.text(), copy.seconds()))
            }
            Self::CopiedText => Some(BarStatus::Done(self.text())),
            Self::CopyAgain => Some(BarStatus::Mind(self.text())),
            Self::PickBeforeCopying | Self::WaitingForCode | Self::TypedDropped => {
                Some(BarStatus::Note(self.text()))
            }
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
    /// it goes by: its key, the action list and a click in the preview.
    pub fn command(self) -> CommandId {
        match self {
            Self::Password => CommandId::ENTRY_COPY_PASSWORD,
            Self::User => CommandId::ENTRY_COPY_USERNAME,
            Self::Code => CommandId::ENTRY_COPY_CODE,
            Self::Address => CommandId::ENTRY_COPY_URL,
        }
    }

    /// The value `command` copies, if it is one that copies.
    pub fn copied_by(command: CommandId) -> Option<Self> {
        [Self::Password, Self::User, Self::Code, Self::Address]
            .into_iter()
            .find(|value| value.command() == command)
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

/// What failed, as the bar says it. A failed copy says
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

/// What the preview next to the list shows of the selected entry. It says
/// that there is a password and a one-time code; neither is here. No
/// `Debug`: the title, the user name and the address are an entry's.
#[derive(Clone, PartialEq)]
pub struct PreviewModel {
    pub entry_id: String,
    pub title: SharedString,
    /// What the entry is, under the title.
    pub about: SharedString,
    /// The open vault's name.
    pub vault: SharedString,
    /// The user name in full; the view shortens it to the room it has.
    pub user: Option<SharedString>,
    pub has_password: bool,
    pub has_code: bool,
    /// All the entry holds is a text, which only the main window shows.
    pub note: bool,
    /// The next one-time code is copied when it starts, so the preview
    /// counts down to it.
    pub waits_for_code: bool,
    pub address: Option<SharedString>,
}

/// What Return does, in words, and what of them gives way where the bar gets
/// tight, in this order. The client and the user never do before the rest.
#[derive(Clone, Default, PartialEq)]
struct Sentence {
    words: SharedString,
    gives: Vec<GivesWay>,
}

impl From<SharedString> for Sentence {
    fn from(words: SharedString) -> Self {
        Self {
            words,
            gives: Vec::new(),
        }
    }
}

/// What the bar shows, decided here and drawn by `ActionBar`. No `Debug`: its
/// words name the system and the user.
#[derive(Clone, Default, PartialEq)]
pub struct BarModel {
    /// What Return does: its key and the words, with the target and the user
    /// where the entry has them. `None` when Return does nothing.
    pub action: Option<(&'static str, SharedString)>,
    /// What of the action's words gives way first where the line gets tight.
    pub gives: Vec<GivesWay>,
    /// Why Return waits, or what failed, in the action's place.
    pub notice: Option<BarNotice>,
    pub status: Option<BarStatus>,
    /// The status says what just happened, so it is the action that gives
    /// way where the line gets tight.
    pub news: bool,
    /// The status is the guidance for this opening ([`Hint`]).
    pub shows_hint: bool,
    /// A copy of ours is on the clipboard, so "Clear now" is offered.
    pub clear: bool,
    /// The button "Actions" is there, and whether its list is open.
    pub actions: Option<bool>,
    /// The button that opens the main window is there, in place of
    /// "Actions", which a locked panel has not.
    pub open_app: bool,
}

/// Guidance for this opening only.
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
    /// The user picked the selected row with ↑, ↓, ⌘1 to ⌘9 or a click. A row that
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
    bar_note: Option<BarNote>,
    /// The entry a value was just copied from, by id, while its row flashes.
    flashing: Option<String>,
    /// What failed, for the bar.
    error: Option<PanelError>,
    /// The action list, while it is open.
    actions: Option<Actions>,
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
            .field("bar_note", &self.bar_note)
            .field("error", &self.error)
            .field("actions_open", &self.actions.is_some())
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
            bar_note: None,
            flashing: None,
            error: None,
            actions: None,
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
            self.actions = None;
            self.set_results(Vec::new());
            return;
        };
        let name = vault_name(path);
        self.parked_vaults = state
            .unlocked_paths()
            .iter()
            .filter(|unlocked| *unlocked != path)
            .count();
        let mut hits: Vec<Hit> = state
            .ranked_for_panel(&self.query, MAX_HITS)
            .iter()
            .map(|(entry, twins)| {
                let exact = names_exactly(entry, &self.query);
                Hit::new(entry, *twins, exact, &name)
            })
            .collect();
        tell_apart(&mut hits);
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
        self.bar_note = None;
        self.actions = None;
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
    /// copy of the user name: Return, the copy keys, the rows of the action
    /// list and a click in the preview all ask it. `unlock_under_way` says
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
        let command = self.main_action()?;
        let runs = if command.waits_for_the_row() {
            self.permit(command, unlock_under_way, now) == Permit::Granted
        } else {
            return_accepted(&self.return_gate(unlock_under_way), now)
        };
        runs.then_some(command)
    }

    /// The selected entry's one-time code is about to end: the next one is
    /// copied when it starts, unless something ends the wait before. Asking
    /// for the code picks the row.
    pub fn wait_for_code(&mut self) {
        let Some(hit) = self.selected() else {
            return;
        };
        self.waiting_code = Some(hit.entry_id.clone());
        self.explicit = true;
        self.bar_note = Some(BarNote::WaitingForCode);
        self.error = None;
    }

    /// The entry whose next one-time code is waited for.
    pub fn waiting_code(&self) -> Option<&str> {
        self.waiting_code.as_deref()
    }

    /// Ends the wait for the next one-time code, and what the bar says
    /// about it.
    pub fn cancel_waiting_code(&mut self) {
        self.waiting_code = None;
        if self.bar_note == Some(BarNote::WaitingForCode) {
            self.bar_note = None;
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
                // What the bar said was about the entry that is gone.
                if shown.is_some() {
                    self.bar_note = None;
                }
            }
        }
        // The same entry in the same words, wherever it is listed now: a row
        // that moved has a time of its own.
        if self.selected() != shown.as_ref() {
            self.in_view.clear();
        }
        self.keep_wait_for_selected_only();
        // An open action list is about the selected entry: it goes with it,
        // and follows what changed about it.
        if let Some(open) = self.actions.take() {
            let still = shown.map(|hit| hit.entry_id);
            if self.selected().map(|hit| &hit.entry_id) == still.as_ref() {
                self.actions = Some(self.actions_now().standing_as_in(&open));
            }
        }
    }

    /// ↑ (`-1`) or ↓ (`1`): in the open action list its next row, and
    /// otherwise [`Self::move_selection`].
    pub fn arrow(&mut self, delta: isize) {
        match &mut self.actions {
            Some(actions) => {
                actions.press(&key(if delta < 0 { "up" } else { "down" }));
            }
            None => self.move_selection(delta),
        }
    }

    /// ↑ (`-1`) or ↓ (`1`) in the results. The selection stops at the first
    /// and the last row, and the row it lands on counts as picked. While
    /// Return waits for the highlighted production system to be picked, ↓
    /// picks that one and stays, as the bar says it does; the next ↓ moves on.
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
        self.actions = None;
        self.in_view.reveal();
        self.keep_wait_for_selected_only();
        if self.waiting_code.is_none() {
            self.bar_note = None;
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

    /// A click on the row at `index`: picks it, as ⌘ and its number do.
    pub fn pick(&mut self, index: usize) {
        if index < self.results.len() {
            self.selection = ListSelection::new(Some(index), self.results.len());
            self.picked();
        }
    }

    /// Counts `parked` vaults as unlocked besides the open one, for tests
    /// that cannot park a vault in `AppState`.
    #[cfg(test)]
    pub(crate) fn assume_parked_vaults(&mut self, parked: usize) {
        self.parked_vaults = parked;
    }

    /// Shows `note` in the bar until the selection or the query changes.
    /// An earlier failure is over then, and so is a wait for a one-time
    /// code: the last copy is the one that counts.
    pub fn note(&mut self, note: BarNote) {
        self.bar_note = Some(note);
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

    /// Shows `error` in the bar until the next key. What the bar confirmed
    /// before is no longer the latest news and goes.
    pub fn fail(&mut self, error: PanelError) {
        self.error = Some(error);
        self.bar_note = None;
        self.waiting_code = None;
    }

    /// What failed, until the next key.
    pub fn error(&self) -> Option<PanelError> {
        self.error
    }

    /// A key was pressed: what failed is read. Says whether there was
    /// anything.
    pub fn clear_error(&mut self) -> bool {
        self.error.take().is_some()
    }

    /// The action list, while it is open.
    pub fn actions(&self) -> Option<&Actions> {
        self.actions.as_ref()
    }

    /// ⌘K and the button "Actions": opens the action list, with the arrows
    /// on its first row, or closes it. That row is the entry's main action,
    /// or a new entry where none is selected: never one that locks. The locked panel has none.
    pub fn toggle_actions(&mut self) {
        if !self.close_actions() && self.vault_name.is_some() {
            self.error = None;
            self.actions = Some(self.actions_now());
        }
    }

    /// A click on the row at `index` of the action list that is not
    /// available: the arrows stand there now, and the bar says why.
    pub fn stand_on_action(&mut self, index: usize) {
        if let Some(actions) = &mut self.actions {
            actions.stand_on(index);
        }
    }

    /// Closes the action list. Says whether it was open.
    pub fn close_actions(&mut self) -> bool {
        self.actions.take().is_some()
    }

    /// Return in the open action list: the command of the row the arrows
    /// stand on, or [`ActionKey::Taken`] while that row is not available.
    /// [`ActionKey::Other`] while the list is closed.
    pub fn return_in_actions(&mut self) -> ActionKey {
        self.actions
            .as_mut()
            .map_or(ActionKey::Other, |actions| actions.press(&key("enter")))
    }

    /// What the command table offers for the selected row now. The row of
    /// Return goes by the panel's own answer, as the bar and Return do.
    fn actions_now(&self) -> Actions {
        let main = self.selected().map(Hit::main_action);
        Actions::with_main(Surface::Panel, &self.command_ctx(), main)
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

    /// The preview of the selected entry.
    pub fn preview(&self) -> Option<PreviewModel> {
        let hit = self.selected()?;
        Some(PreviewModel {
            entry_id: hit.entry_id.clone(),
            title: hit.title.clone(),
            about: hit.about.clone(),
            vault: self.vault_name.clone().unwrap_or_default(),
            user: (!hit.user.trim().is_empty()).then(|| hit.user.trim().to_string().into()),
            has_password: hit.has_password,
            has_code: hit.has_otp,
            note: hit.note,
            waits_for_code: self.waiting_code.as_deref() == Some(hit.entry_id.as_str()),
            address: (!hit.address.is_empty()).then(|| hit.address.clone()),
        })
    }

    /// The command Return runs on the selected entry, or `None` when it does
    /// nothing: no row, or a production system nobody picked.
    pub fn main_action(&self) -> Option<CommandId> {
        let hit = self.selected()?;
        (self.returns() == Enablement::Enabled).then(|| hit.main_action())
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
        self.bar_note = None;
        self.error = None;
        self.actions = None;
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

    /// What the bar shows while `copy` is what the clipboard holds of ours.
    /// The view reads `copy` once for a frame, for the thread too, so the
    /// thread, the seconds in words and "Clear now" always agree.
    pub fn bar(&self, copy: CopyShown) -> BarModel {
        if self.vault_name.is_none() {
            return BarModel::default();
        }
        let news = match self.bar_note.and_then(|note| note.status(copy)) {
            // What failed stands alone: a copy the system refused has emptied
            // the clipboard too.
            None if copy.thread == ThreadState::Cleared && self.error.is_none() => {
                Some(BarStatus::cleared())
            }
            news => news,
        };
        let (sentence, notice) = self.lead(news.is_some());
        let (action, gives) = match sentence {
            Some(sentence) => (Some((RETURN, sentence.words)), sentence.gives),
            None => (None, Vec::new()),
        };
        // Next to a sentence that wants to be read, and next to the open
        // action list, there is no room for what can be read later.
        let has_room = news.is_none() && notice.is_none() && self.actions.is_none();
        let hint = self.hint.filter(|_| has_room).map(Hint::text);
        let shows_hint = hint.is_some();
        let later = || {
            hint.or_else(|| {
                // The search counts no row whose title goes on after the
                // client; next to another row that shows the same system it
                // counts here.
                let hit = self.selected()?;
                let twins = hit.twins.max(self.rows_of_the_same_system(hit).len() + 1);
                (twins > 1).then(|| tp!("quick.results.same_matches", twins))
            })
            .or_else(|| {
                // Without a row the page in its place says it.
                let other = self.parked_vaults > 0 && !self.results.is_empty();
                other.then(|| tr!("quick.footer.other_vaults"))
            })
            .map(BarStatus::Note)
        };
        BarModel {
            news: news.is_some(),
            status: news.or_else(|| has_room.then(later).flatten()),
            action,
            gives,
            notice,
            shows_hint,
            clear: copy.held,
            actions: Some(self.actions.is_some()),
            open_app: false,
        }
    }

    /// The start of the bar: what Return does now, with its key, or the
    /// sentence that stands there instead. While the action list is open
    /// Return belongs to its selected row. Next to news the main action goes
    /// by its short word, "Sign in": which system and which user stand in the
    /// preview, and what just happened stands nowhere else.
    fn lead(&self, next_to_news: bool) -> (Option<Sentence>, Option<BarNotice>) {
        let main_words = |hit: &Hit| {
            if next_to_news {
                registry::primary_label(&hit.selection(true)).into()
            } else {
                self.main_words(hit)
            }
        };
        if let Some(actions) = &self.actions {
            let Some(row) = actions.selected_row() else {
                return (None, None);
            };
            if let Some(reason) = &row.reason {
                return (None, Some(BarNotice::Waits(reason.clone())));
            }
            let words = match self.selected() {
                Some(hit) if self.main_action() == Some(row.command) => main_words(hit),
                _ => row.label.clone().into(),
            };
            return (Some(words), None);
        }
        if let Some(error) = self.error {
            return (None, Some(BarNotice::Failed(error.text())));
        }
        match (self.returns(), self.selected()) {
            (Enablement::Enabled, Some(hit)) => (Some(main_words(hit)), None),
            (Enablement::Disabled(reason), _) => {
                let reason = crate::i18n::command_reason(reason);
                (None, Some(BarNotice::Waits(reason)))
            }
            _ => (None, None),
        }
    }

    /// What Return does for `hit`, in words. Where another row shows the same
    /// system under another title, the sentence names the title.
    fn main_words(&self, hit: &Hit) -> Sentence {
        let titled = self
            .rows_of_the_same_system(hit)
            .iter()
            .any(|other| other.title.trim() != hit.title.trim());
        main_words(hit, titled)
    }
}

/// The key the bar's sentence is about.
const RETURN: &str = "enter";

/// A press of `name` without modifiers.
fn key(name: &str) -> Keystroke {
    Keystroke {
        key: name.to_string(),
        ..Keystroke::default()
    }
}

impl Hint {
    /// The one line the bar has for it, in the open and in the locked panel.
    pub fn text(self) -> SharedString {
        match self {
            Self::MenuBarOverflow => {
                tr!("menubar.notch.maybe_hidden", shortcut = quick_access_keys())
            }
        }
    }
}

/// The keys of the global shortcut as the bar prints them. The shortcut uses
/// physical key names and '+' where GPUI expects a key and '-' separators.
fn quick_access_keys() -> SharedString {
    let keys = crate::app::services::hotkeys::QUICK_ACCESS_HOTKEY
        .split('+')
        .map(|part| match part {
            "super" => "cmd",
            key => key.strip_prefix("Key").unwrap_or(key),
        })
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    Shortcut::from_keystroke(&keys, tr!("action.quick_access.label")).keys_text()
}

/// What Return does for `hit`, in words: signing in names the system, the
/// client and the user, when the entry has all three and signing in uses
/// exactly that client and user. `titled` says that another row shows the
/// same system under another title; the entry's title stands for the system
/// and the client then.
fn main_words(hit: &Hit, titled: bool) -> Sentence {
    let words = match (hit.main_action(), &hit.kind) {
        (CommandId::ENTRY_SAP_LOGIN, EntryKind::Sap(sap)) => {
            let sid = sap.sid.as_ref().map(|sid| sid.as_str().to_string());
            let login = shown_login(sap).filter(|_| hit.login_as_shown);
            match (sid, login) {
                (Some(sid), Some((client, user))) => {
                    return if titled {
                        sign_in_words(hit.title.trim(), after_the_system(hit.title.trim()), user)
                    } else {
                        let system = tr!("quick.footer.sap_system", sid = sid, client = client);
                        sign_in_words(&system, None, user)
                    };
                }
                _ => registry::primary_label(&hit.selection(true)),
            }
        }
        (CommandId::ENTRY_OPEN_WEBSITE, _) => tr!("quick.footer.open_website"),
        (CommandId::ENTRY_COPY_PASSWORD, _) => tr!("quick.footer.copy_password"),
        _ => registry::primary_label(&hit.selection(true)),
    };
    words.into()
}

/// Where in `title` the words begin that are more than the system and its
/// client: at the customer in "NHP 100 Nordhafen", and at the start when the
/// title does not begin with a system. `None` when there are none.
fn after_the_system(title: &str) -> Option<usize> {
    let Some((_, client)) = kinds::title_pattern(title) else {
        return Some(0);
    };
    let end = title.find(client.as_str())? + client.len();
    let more = title[end..].trim_start();
    (!more.is_empty()).then(|| title.len() - more.len())
}

/// "Sign in to NHP 100 Nordhafen as N.WEISS". Where that is too long, first
/// the words of `target` from `name` on give way, then the part of a user
/// name before its `@`.
fn sign_in_words(target: &str, name: Option<usize>, user: &str) -> Sentence {
    // Stand-ins, since each language puts the two where it needs them.
    const TARGET: char = '\u{E000}';
    const USER: char = '\u{E001}';
    let sentence = tr!("quick.footer.sap_login", target = TARGET, user = USER);
    let mut words = String::new();
    let (mut target_gives, mut user_gives) = (None, None);
    for piece in sentence.split_inclusive([TARGET, USER]) {
        let text = piece.trim_end_matches([TARGET, USER]);
        words.push_str(text);
        let start = words.len();
        match piece[text.len()..].chars().next() {
            Some(TARGET) => {
                words.push_str(target);
                target_gives = name.map(|name| GivesWay::name(start + name..words.len()));
            }
            Some(_) => {
                words.push_str(user);
                user_gives = GivesWay::user(user, start);
            }
            None => {}
        }
    }
    Sentence {
        words: words.into(),
        gives: target_gives.into_iter().chain(user_gives).collect(),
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
