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
//! - Every command goes through [`PanelVm::press`], and no press is without
//!   an answer: it runs, or the bar says what it waits for.
//! - Before a sign-in to a production system the bar asks, and the same press
//!   again is the answer. It asks once for each system until its vault locks,
//!   with or without a search, whether or not the user picked the row. From
//!   an empty search everything else that touches a secret, the copy of the
//!   user name and Return ask in the same way on a production system the user
//!   has not picked with an arrow key, ⌘1 to ⌘9 or a click; the answer picks
//!   it. A pick counts until the panel closes; the search and its selection
//!   are kept, the pick is not. Which commands ask is the registry's rule
//!   (`registry::asks_first`).
//! - The question takes an answer once it has been drawn for 300 ms
//!   (`vm::question`), and only from the same press, Return, the same keys or
//!   a click, on the same entry. Another selection, another command, the
//!   action list opening or closing, Tab, Escape, a new search, any change of
//!   the vault and closing the panel take it back.
//! - What touches a secret, and the copy of the user name, act only on a row
//!   that has been fully in view for 300 ms. The time starts anew when the
//!   selection moves, when the results or the selected row change, when the
//!   row is scrolled away and when the panel opens again. A key that comes
//!   earlier is dropped, never kept, and the bar says to press it again.
//! - When the selected row stands for the same system as other rows, the
//!   same SID and client at two customers, say, the bar counts them
//!   ("2 identical matches"), and its sentence names the row's title where
//!   the titles differ. While the bar asks, it does not count.
//! - A row is named after its entry: kind and title, the role in words, the
//!   client, the user and the vault. The row shows the role as one word,
//!   such as "Production", never as the letters SAP has for it.
//! - A login is called one only when it has the address of a website, and an
//!   entry with a text and nothing else is a note. What nothing tells is not
//!   called anything.
//! - Rows that would read the same say what tells them apart: the folder
//!   they are in, or the host they lead to.
//! - The panel shows an entry without its notes and its protected custom
//!   fields ([`identifier_view`]): neither reaches a row, the preview or the
//!   bar. Six answers also read the whole entry. Five are a yes or no:
//!   whether it is a production system, which it is when the fields the row
//!   shows say so or the whole entry does, whether it is a note, whether SAP
//!   GUI has a host and an instance to sign in to, whether a protected field
//!   says who signs in, and whether signing in uses the client and the user
//!   the row shows. The bar names them only then. The sixth is whether it is
//!   a card or a Wi-Fi network, whose own fields are protected; the row says
//!   that and no more.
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
//!   code starts, [`PanelVm::may_run`] is asked before it is copied.
//! - A copy is what somebody came for: after one, Escape closes the panel and
//!   keeps the search ([`PanelVm::escape_empties_the_search`]), whichever row
//!   is selected by then. The last try counts, so a copy that was refused
//!   leaves Escape as it was. Typing and an empty search do too.
//! - The selected entry shows in a preview next to the list
//!   ([`PanelVm::preview`]), from the first row on, so that nothing moves
//!   when something is typed. The model holds which entry and what of it may
//!   show. It knows that there is a password and a one-time code and holds
//!   neither.
//! - The bar is one line ([`PanelVm::bar`]): at its start what Return does,
//!   or the question, or what failed; after it one short state. While that
//!   state is news, such as a copy or a copy that did not happen, the action
//!   stands there in its short word and leaves it the room. Otherwise a
//!   sentence too long for the bar loses the middle of a title and the end of
//!   an address, never the system, the client or the person. What failed
//!   ([`PanelError`]) is set by the action and gone with the next key. Its
//!   texts name no entry.
//! - The action list is the command table's view of the selected row
//!   ([`PanelVm::actions`]). While it is open the arrows and Return are its
//!   own, and the bar says what its selected row does. It closes with a new
//!   query, a pick in the results and another selected entry; a change that
//!   leaves the entry selected, as after a sync, makes the list anew with
//!   the arrows on the same command. What failed closes it too, so that the
//!   bar can say so.
//! - When the panel closes, the entries it listed are dropped. Only the
//!   search and the id of the selected entry are kept, for [`MEMORY`]. When
//!   another vault takes the place of the open one, the panel closes and
//!   forgets both (`state_changed` in `ui::windows::panel`), unless it was the
//!   panel that went on to it.
//! - A search without a match can go on in another vault that is unlocked
//!   ([`other_vaults`]). The words of the search go along and nothing else
//!   does ([`PanelVm::go_on_in_the_vault_that_is_shown`]).
//! - Nothing here writes to a log, and no text here holds a password or a
//!   one-time code.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use gpui::{Keystroke, SharedString};

use crate::app::confirmed::{Confirmed, SignInTarget};
use crate::app::kinds::{self, EntryKind, RemoteAccess, RemoteProgram, SapRole, SapSystem};
use crate::app::read::VaultSession;
use crate::app::registry::{
    self, AsksFirst, CommandCtx, CommandId, Enablement, SelectedKind, Selection, Surface, UrlKind,
};
use crate::app::search::rank::{identifier_view, names_exactly, sid_and_client};
use crate::app::services::copy_clock::CopyShown;
use crate::app::unlock::locked_panel::{
    ReturnGate, exact_hit_takes_return_at_once, return_accepted, row_was_seen,
};
use crate::app::{AppState, VaultStatus};
use crate::domain::{FaviconImage, VaultEntry, VaultSnapshot, shows_nothing_alone, web_address};
use crate::launch::{
    self,
    sap::{client_of, user_field, user_of},
};
use crate::ui::ds::components::{
    ActionKey, Actions, BarNotice, BarStatus, GivesWay, ListSelection, ResultsDrawn, RowInView,
    RowParts, Shortcut, ThreadState, move_selection, select_by_number, without_password,
};
use crate::ui::shown::{joined, line};
use crate::ui::vm::lock::shown_name;
use crate::ui::vm::question::Question;
use crate::ui::vm::readable::{entry_title_in_words, looks_like, readable, readable_up_to};
use crate::{tp, tr};

pub mod other_vaults;

use other_vaults::{OtherVault, OtherVaults};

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
    /// The folders the entry is in, the outermost first, without the spaces
    /// around a name: nobody sees those.
    folder: Vec<String>,
    /// Where the entry leads, for a row that would read like another one.
    host: SharedString,
    pub parts: RowParts,
    pub kind: EntryKind,
    /// The icon a web login has in the vault, for its tile.
    pub icon: Option<FaviconImage>,
    /// The word for an SAP system's role at the end of the row, "Quality".
    pub role: Option<SharedString>,
    /// All the entry holds is a text ([`kinds::is_note`]).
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
    /// What a sign-in goes to, for a production system.
    target: Option<SignInTarget>,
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
    /// The row for `entry`, read from [`identifier_view`]: its notes and its
    /// protected custom fields reach neither the row nor the bar. Of long
    /// texts that is a copy of the start, and the row shows still less of
    /// them: rows are made with every key. A copy takes its value from the
    /// vault. Six answers also read the whole entry, protected fields
    /// included. None keeps a value of such a field:
    ///
    /// - Whether the entry is a card or a Wi-Fi network: the number of a card
    ///   is protected, and so is all else that tells one.
    /// - Whether the entry is a production system: it is when the fields
    ///   the row shows make it one, or when the whole entry does. A
    ///   production role in a protected `SAP_ROLE` makes it one: a row the
    ///   shown fields make an SAP system says "Production", a row they make
    ///   a web login or remote access says nothing of the kind, and the panel
    ///   asks before either as before any production system. A
    ///   protected field can add production but never take it away: a
    ///   protected `SAP_ROLE` of QAS leaves NHP 100, whose SID says
    ///   production, a production system, so the panel asks before it signs
    ///   in to it.
    /// - Whether the entry is a note ([`kinds::is_note`]).
    /// - Whether the entry has the host and the instance SAP GUI needs. The
    ///   launch reads protected fields too, so an entry the row shows as an
    ///   SAP system still signs in when it protects these two. A row that
    ///   shows no SAP system does not say that there is one to sign in to.
    /// - Whether a protected `SAP_USER` says who signs in. The row then names
    ///   nobody, and not the user name of the entry.
    /// - Whether signing in puts exactly the client and the user the row
    ///   shows into SAP GUI's launch file, which reads protected fields too
    ///   ([`signs_in_as`]). The bar names them only then, so it never
    ///   names a login other than the one the launch uses.
    fn new(entry: &VaultEntry, twins: usize, exact: bool, vault: &SharedString) -> Self {
        let mut shown = identifier_view(entry);
        let whole = kinds::classify(entry, None);
        let mut kind = match &whole {
            EntryKind::Card(_) | EntryKind::Wifi(_) => whole.clone(),
            _ => kinds::classify(&shown, None),
        };
        shorten(&mut kind);
        if let EntryKind::Sap(sap) = &mut kind {
            // The launch takes whatever is in that field and goes on to the
            // user name of the entry only without it, so the row does too.
            sap.user = match user_field(entry) {
                Some(field) if field.protected => None,
                Some(field) => in_a_line(&field.value),
                None => in_a_line(&entry.username),
            };
        }
        shown.title = in_a_line(&entry.title).unwrap_or_default();
        shown.username = in_a_line(&entry.username).unwrap_or_default();
        // It can hold a password. What the row says of it is whether a browser
        // opens it, and the host that one goes to. So it is all of it or
        // nothing. The kind comes from its start, as it does for the search
        // and the main window.
        let url = web_address::read(&entry.url).unwrap_or_default();
        shown.url = url.to_string();
        let production = kind.is_production() || whole.is_production();
        if production && let EntryKind::Sap(sap) = &mut kind {
            sap.role = Some(SapRole::Prd);
        }
        let login_as_shown = match &kind {
            EntryKind::Sap(sap) => {
                shown_login(sap).is_some_and(|(client, user)| signs_in_as(entry, client, user))
            }
            _ => false,
        };
        let role = match &kind {
            EntryKind::Sap(sap) => sap.role.map(role_on_the_row),
            _ => None,
        };
        let note = matches!(kind, EntryKind::Web(_)) && kinds::is_note(entry);
        Self {
            entry_id: entry.id.clone(),
            title: entry_title_in_words(&shown.title),
            has_username: !shown.username.is_empty(),
            user: shown.username.clone().into(),
            about: about(&kind, UrlKind::of(&shown.url), note),
            address: shown_address(&entry.url),
            folder: shown
                .group_path
                .iter()
                .map(|name| in_a_line(name).unwrap_or_default())
                .collect(),
            host: host(&shown.url, &kind),
            parts: row_parts(&shown, &kind, note, vault),
            icon: match &kind {
                EntryKind::Web(_)
                | EntryKind::Server(_)
                | EntryKind::Wifi(_)
                | EntryKind::Card(_) => shown.favicon.image.clone(),
                EntryKind::Sap(_) | EntryKind::Remote(_) => None,
            },
            production,
            role,
            note,
            url: UrlKind::of(&entry.url),
            has_password: shown.has_password,
            has_otp: shown.has_otp,
            sap_connection: matches!(kind, EntryKind::Sap(_))
                && launch::primary_launcher_for(entry).is_some(),
            target: SignInTarget::of(entry, &whole).filter(|_| production),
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
            EntryKind::Remote(_) | EntryKind::Server(_) => SelectedKind::Remote,
            EntryKind::Wifi(_) => SelectedKind::Wifi,
            EntryKind::Card(card) => SelectedKind::Card {
                pin: card.has_pin,
                security_code: card.has_security_code,
            },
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
    /// system when the whole entry is one, and the panel asks before it too.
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

/// The client and the user a row shows for `sap`, when it shows both and
/// nothing is in them that nobody sees.
fn shown_login(sap: &SapSystem) -> Option<(&str, &str)> {
    let is_seen = |name: &&str| !name.contains(|c| c != ' ' && shows_nothing_alone(c));
    Some((
        sap.client.as_deref().filter(is_seen)?,
        sap.user.as_deref().filter(is_seen)?,
    ))
}

/// Whether signing in to `entry` puts exactly `client` and `user` into SAP
/// GUI's launch file. The launch itself says what it takes, from every field,
/// the protected ones too. It only compares, so no value of a protected field
/// leaves it.
fn signs_in_as(entry: &VaultEntry, client: &str, user: &str) -> bool {
    client_of(entry).is_ok_and(|launched| launched == client)
        && user_of(entry).is_ok_and(|launched| launched == user)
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

/// The kind of an entry as a word. Every entry that is nothing else counts as
/// a web login, a door code and a membership number too, so it is called a
/// login only when it has the address of a website. A `note` is one because a
/// text is all it holds. Without either there is no word for it.
fn kind_word(kind: &EntryKind, url: UrlKind, note: bool) -> SharedString {
    match kind {
        EntryKind::Sap(_) => tr!("glossary.type.sap_system"),
        EntryKind::Remote(_) => tr!("glossary.type.remote_access"),
        EntryKind::Server(_) => tr!("glossary.type.server"),
        EntryKind::Wifi(_) => tr!("glossary.type.wifi"),
        EntryKind::Card(_) => tr!("glossary.type.card"),
        EntryKind::Web(_) if note => tr!("glossary.type.secure_note"),
        EntryKind::Web(_) if url == UrlKind::Web => tr!("glossary.type.web_login"),
        EntryKind::Web(_) => SharedString::default(),
    }
}

/// Where an entry of `kind` with the address `url` leads: the host of an SAP
/// system or of a website. Empty for an address that is not one of a website,
/// which may hold anything.
fn host(url: &str, kind: &EntryKind) -> SharedString {
    if let EntryKind::Sap(sap) = kind {
        return sap.host.clone().unwrap_or_default().into();
    }
    web_address::website(url)
        .and_then(|url| url.host_str().map(|host| line(host).into()))
        .unwrap_or_default()
}

/// Gives rows that would read the same what tells them apart, the first of
/// these that does it best: the name of the folder, all the folders on the
/// way to it, the host. The panel shows nothing else that could, and when
/// all of it is the same too, the bar still says that there are several.
fn tell_apart(hits: &mut [Hit]) {
    let told: [fn(&Hit) -> SharedString; 3] = [
        |hit| hit.folder.last().cloned().unwrap_or_default().into(),
        |hit| {
            let folders: Vec<&str> = hit.folder.iter().map(String::as_str).collect();
            joined(&folders, " / ").into()
        },
        |hit| hit.host.clone(),
    ];
    let names = hits
        .iter()
        .map(|hit| looks_like(&hit.parts.accessible_name()));
    let names: Vec<String> = names.collect();
    for (index, name) in names.iter().enumerate() {
        let alike: Vec<usize> = (0..hits.len()).filter(|at| names[*at] == *name).collect();
        // Once for all of them, at the first.
        if alike.len() < 2 || alike[0] != index {
            continue;
        }
        let kinds = |tell: &fn(&Hit) -> SharedString| {
            let mut words: Vec<_> = alike
                .iter()
                .map(|at| looks_like(&tell(&hits[*at])))
                .collect();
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
            if !word.is_empty() {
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
        .map(|client| format!("{} {client}", tr!("glossary.sap_client")).into())
}

/// What a row says about `entry` of `kind` in `vault`: the kind and the
/// title, the role in words, the client, the user and the vault. A part the
/// entry does not have is left out. `note` says that a text is all there is
/// in it ([`kinds::is_note`]).
pub fn row_parts(
    entry: &VaultEntry,
    kind: &EntryKind,
    note: bool,
    vault: &SharedString,
) -> RowParts {
    let word = kind_word(kind, UrlKind::of(&entry.url), note);
    let mut parts = RowParts::new(word, entry_title_in_words(&entry.title));
    let mut user = Some(entry.username.as_str());
    if let EntryKind::Sap(sap) = kind {
        if let Some(role) = sap.role {
            parts = parts.role_word(role_word(role));
        }
        if let Some(client) = client_words(sap) {
            parts = parts.client(client);
        }
        user = sap.user.as_deref();
    }
    if let Some(user) = user.filter(|user| !user.is_empty()) {
        parts = parts.user(user.to_string());
    }
    if !vault.trim().is_empty() {
        parts = parts.vault(vault.clone());
    }
    parts
}

/// What the bar says after a copy or a key, until the selection or the query
/// changes. What failed is a notice instead ([`PanelError`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarNote {
    CopiedPassword,
    CopiedUser,
    CopiedCode,
    CopiedAddress,
    CopiedNetwork,
    CopiedCardNumber,
    CopiedPin,
    CopiedSecurityCode,
    /// Text selected in the search, which the field copies itself.
    CopiedText,
    /// A copy key or a click came before the row had been in view for a
    /// moment. The clipboard is as it was, and someone about to paste should
    /// know; the next press works.
    CopyAgain,
    /// Return came as early, for anything else than a copy.
    PressAgain,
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
            Self::CopiedNetwork => tr!("quick.footer.copied.network"),
            Self::CopiedCardNumber => tr!("quick.footer.copied.card_number"),
            Self::CopiedPin => tr!("quick.footer.copied.pin"),
            Self::CopiedSecurityCode => tr!("quick.footer.copied.security_code"),
            Self::CopiedText => tr!("quick.footer.copied.text"),
            Self::CopyAgain => tr!("quick.footer.nothing_copied.again"),
            Self::PressAgain => tr!("quick.footer.press_again"),
            Self::WaitingForCode => tr!("quick.footer.waiting_for_code"),
            Self::TypedDropped => tr!("quick.footer.typed_dropped"),
        }
    }

    /// The note as the bar's status while `copy` is what the clipboard holds
    /// of ours. "Password copied" stands there only as long as that is still
    /// true, with the seconds the thread shows. `None` once it is not.
    fn status(self, copy: CopyShown) -> Option<BarStatus> {
        match self {
            Self::CopiedPassword
            | Self::CopiedUser
            | Self::CopiedCode
            | Self::CopiedAddress
            | Self::CopiedNetwork
            | Self::CopiedCardNumber
            | Self::CopiedPin
            | Self::CopiedSecurityCode => copy
                .held
                .then(|| BarStatus::copied(self.text(), copy.seconds())),
            Self::CopiedText => Some(BarStatus::Done(self.text())),
            Self::CopyAgain | Self::PressAgain => Some(BarStatus::Mind(self.text())),
            Self::WaitingForCode | Self::TypedDropped => Some(BarStatus::Note(self.text())),
        }
    }

    /// Whether the last press put on the clipboard what somebody asked for.
    /// `None` for a note that says nothing about that. A press that came too
    /// early did not, whatever it was for.
    fn was_copied(self) -> Option<bool> {
        match self {
            Self::CopiedPassword
            | Self::CopiedUser
            | Self::CopiedCode
            | Self::CopiedAddress
            | Self::CopiedNetwork
            | Self::CopiedCardNumber
            | Self::CopiedPin
            | Self::CopiedSecurityCode
            | Self::CopiedText => Some(true),
            Self::CopyAgain | Self::PressAgain => Some(false),
            Self::WaitingForCode | Self::TypedDropped => None,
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
    /// The name of a Wi-Fi network.
    Network,
    /// The next three are those of a card.
    CardNumber,
    Pin,
    SecurityCode,
}

impl Value {
    const ALL: [Self; 8] = [
        Self::Password,
        Self::User,
        Self::Code,
        Self::Address,
        Self::Network,
        Self::CardNumber,
        Self::Pin,
        Self::SecurityCode,
    ];

    /// The command that copies this value, whose rules every way of copying
    /// it goes by: its key, the action list and a click in the preview.
    pub fn command(self) -> CommandId {
        match self {
            Self::Password => CommandId::ENTRY_COPY_PASSWORD,
            Self::User => CommandId::ENTRY_COPY_USERNAME,
            Self::Code => CommandId::ENTRY_COPY_CODE,
            Self::Address => CommandId::ENTRY_COPY_URL,
            Self::Network => CommandId::ENTRY_COPY_NETWORK,
            Self::CardNumber => CommandId::ENTRY_COPY_NUMBER,
            Self::Pin => CommandId::ENTRY_COPY_PIN,
            Self::SecurityCode => CommandId::ENTRY_COPY_SECURITY_CODE,
        }
    }

    /// The value `command` copies, if it is one that copies.
    pub fn copied_by(command: CommandId) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|value| value.command() == command)
    }
}

/// How a command was given. A question names it, since only the same press
/// again is the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressedBy {
    /// Return, on the main action, a row of the action list or a card.
    Return,
    /// The command's own keys.
    Keys,
    /// The mouse, or VoiceOver, wherever the keyboard is.
    Click,
}

/// What a press means right now ([`PanelVm::press`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// This command runs.
    Run(CommandId),
    /// The bar asks first, or still does.
    Asked,
    /// The row has not been fully in view for long enough.
    NotSeenYet,
    /// The command does not apply: no row, or the entry lacks what it needs.
    NotOffered,
}

/// What the bar asks about: this press, on this entry.
#[derive(Clone, PartialEq)]
struct Asked {
    /// [`CommandId::ENTRY_PRIMARY`] for what Return does.
    command: CommandId,
    by: PressedBy,
    entry_id: String,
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
}

impl PanelError {
    pub fn text(self) -> SharedString {
        match self {
            Self::CopyFailed(value) => match value {
                Value::Password => tr!("quick.error.copy_failed.password"),
                Value::User => tr!("quick.error.copy_failed.user"),
                Value::Code => tr!("quick.error.copy_failed.one_time_code"),
                Value::Address => tr!("quick.error.copy_failed.address"),
                Value::Network => tr!("quick.error.copy_failed.network"),
                Value::CardNumber => tr!("quick.error.copy_failed.card_number"),
                Value::Pin => tr!("quick.error.copy_failed.pin"),
                Value::SecurityCode => tr!("quick.error.copy_failed.security_code"),
            },
            Self::NothingToCopy(value) => match value {
                Value::Password => tr!("quick.error.nothing_to_copy.password"),
                Value::User => tr!("quick.error.nothing_to_copy.user"),
                Value::Code => tr!("quick.error.nothing_to_copy.one_time_code"),
                Value::Address => tr!("quick.error.nothing_to_copy.address"),
                Value::Network => tr!("quick.error.nothing_to_copy.network"),
                Value::CardNumber => tr!("quick.error.nothing_to_copy.card_number"),
                Value::Pin => tr!("quick.error.nothing_to_copy.pin"),
                Value::SecurityCode => tr!("quick.error.nothing_to_copy.security_code"),
            },
            Self::WebsiteFailed => tr!("quick.error.website_failed"),
            Self::SignInFailed => tr!("quick.error.sign_in_failed"),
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
    /// Decides which keys copy what, see [`registry::keys_on`].
    pub kind: SelectedKind,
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
    /// The question before a production system, or what failed, in the
    /// action's place.
    pub notice: Option<BarNotice>,
    pub status: Option<BarStatus>,
    /// Another number for each thing the bar has to say.
    pub said: usize,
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
    /// With the keys that open the panel.
    MenuBarOverflow(crate::app::shortcuts::Combo),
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
    /// The user picked the selected row with ↑, ↓, ⌘1 to ⌘9 or a click, or
    /// answered a question about it. A row that is selected because it came
    /// first is not picked.
    explicit: bool,
    /// What the bar asks before a press on a production system runs.
    question: Option<Question<Asked>>,
    /// The production systems a sign-in was confirmed for, here or in the
    /// main window, until their vault locks.
    confirmed: Confirmed,
    /// When the results came on the screen, or the ways on in their place.
    drawn: ResultsDrawn,
    /// Since when the selected row has been fully in view.
    in_view: RowInView,
    /// The entry whose next one-time code is copied as soon as it starts.
    waiting_code: Option<String>,
    /// When the panel last closed, on GPUI's clock.
    remembered_at: Option<Instant>,
    /// The entry that was selected when the panel closed, by id.
    remembered_entry: Option<String>,
    /// The open vault's file.
    vault_path: Option<PathBuf>,
    /// The open vault for as long as it is unlocked.
    vault: VaultSession,
    /// The state of the vault the results were read from. Every change of a
    /// vault makes a new snapshot.
    read_from: Weak<VaultSnapshot>,
    /// The name of the open vault, or `None` while no vault is open.
    vault_name: Option<SharedString>,
    /// Those unlocked besides the open one. The panel searches the open one
    /// only.
    others: OtherVaults,
    bar_note: Option<BarNote>,
    /// Something was copied since the search was typed, and the last try to
    /// copy worked.
    copied: bool,
    /// Counts what the bar had to say, so that VoiceOver reads the same words
    /// again when the same thing happens again.
    said: usize,
    /// The entry a value was just copied from, by id, while its row flashes.
    flashing: Option<String>,
    /// What failed, for the bar.
    error: Option<PanelError>,
    /// The action list, while it is open.
    actions: Option<Actions>,
    /// The query was there before the vault it is searched in: the vault was
    /// unlocked from the panel for it, or somebody went on to it. Or a sync has
    /// put another entry under Return since it was typed.
    vault_came_after_query: bool,
}

impl std::fmt::Debug for PanelVm {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PanelVm")
            .field("query_len", &self.query.chars().count())
            .field("results", &self.results)
            .field("selection", &self.selection)
            .field("explicit", &self.explicit)
            .field("asks", &self.asks())
            .field("waiting_code", &self.waiting_code.is_some())
            .field("remembered_at", &self.remembered_at)
            .field("vault_open", &self.vault_name.is_some())
            .field("other_vaults", &self.others.rows().len())
            .field("bar_note", &self.bar_note)
            .field("copied", &self.copied)
            .field("error", &self.error)
            .field("actions_open", &self.actions.is_some())
            .field("vault_came_after_query", &self.vault_came_after_query)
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
            question: None,
            confirmed: Confirmed::default(),
            drawn: ResultsDrawn::new(),
            in_view: RowInView::new(),
            waiting_code: None,
            remembered_at: None,
            remembered_entry: None,
            vault_path: None,
            vault: VaultSession::default(),
            read_from: Weak::new(),
            vault_name: None,
            others: OtherVaults::default(),
            bar_note: None,
            copied: false,
            said: 0,
            flashing: None,
            error: None,
            actions: None,
            vault_came_after_query: false,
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

    /// The file of the vault the panel shows, or showed when it closed.
    pub fn vault_path(&self) -> Option<&Path> {
        self.vault_path.as_deref()
    }

    /// The other vaults that are unlocked, with a row for each on the page of a
    /// search without a match.
    pub fn other_vaults(&self) -> &OtherVaults {
        &self.others
    }

    /// The vault Return goes on in, while the search finds nothing in this one.
    pub fn next_vault(&self) -> Option<&OtherVault> {
        let waits = self.no_match() && self.actions.is_none();
        let at = self.others.selected().filter(|_| waits)?;
        self.others.rows().get(at)
    }

    /// Whether a press at `now` may go on to another vault: its row has to be
    /// on the screen for a moment, as a result has.
    pub fn may_go_on(&self, unlock_under_way: bool, now: Instant) -> bool {
        return_accepted(&self.return_gate(unlock_under_way), now)
    }

    /// The state shows another vault now, because somebody wants the search to
    /// go on in it. The search, where it has been and the guidance for this
    /// opening stay. All else was about the vault before.
    pub fn go_on_in_the_vault_that_is_shown(&mut self, state: &AppState) {
        let before = std::mem::take(self);
        let mut others = before.others;
        if let Some(path) = before.vault_path {
            others.went_on_from(path);
        }
        self.query = before.query;
        self.others = others;
        self.hint = before.hint;
        self.said = before.said;
        self.vault_came_after_query = true;
        self.refresh(state);
    }

    /// Reads the open vault again for the current query. The selected entry
    /// stays selected where it is still listed; otherwise the first row is.
    pub fn refresh(&mut self, state: &AppState) {
        let VaultStatus::Open { path, document, .. } = state.vault_status() else {
            self.vault_name = None;
            self.vault_path = None;
            self.others = OtherVaults::default();
            self.actions = None;
            self.question = None;
            self.copied = false;
            self.set_results(Vec::new());
            return;
        };
        // A question is about the entry as it was. Any change of the vault
        // may be one of the entry.
        let read_from = Arc::downgrade(&document.snapshot_rc());
        let has_changed = !read_from.ptr_eq(&self.read_from);
        if has_changed {
            self.question = None;
        }
        self.read_from = read_from;
        self.vault_path = Some(path.clone());
        self.vault = state
            .open_vault()
            .map(|vault| vault.id().session())
            .unwrap_or_default();
        self.confirmed = state.confirmed();
        let unlocked = state.unlocked_paths();
        let name = shown_name(path, unlocked.iter().map(PathBuf::as_path));
        let others_changed = self.others.read(path, &unlocked);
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
        let entry = |vm: &Self| vm.selected().map(|hit| hit.entry_id.clone());
        let before = entry(self);
        self.set_results(hits);
        if has_changed && !self.query.is_empty() && entry(self) != before {
            self.vault_came_after_query = true;
        }
        // Return would mean another row than the one somebody has seen.
        if others_changed && self.results.is_empty() {
            self.drawn.clear();
        }
        // The main window has asked the same by now, and somebody said yes.
        let asks = |question: &Question<Asked>| self.asks_first(question.about().command);
        if self.question.as_ref().is_some_and(|q| asks(q).is_none()) {
            self.question = None;
        }
    }

    /// A new query: the results for it, with the first row selected.
    pub fn set_query(&mut self, query: impl Into<String>, state: &AppState) {
        let query = query.into();
        if query == self.query {
            return;
        }
        self.query = query;
        self.others.begin_again();
        self.drawn.clear();
        self.results.clear();
        self.selection = ListSelection::first(0);
        self.explicit = false;
        self.in_view.clear();
        // The first row is selected again. If it was before, the list would
        // stay where it was scrolled to and hide the row.
        self.in_view.reveal();
        self.waiting_code = None;
        self.bar_note = None;
        self.copied = false;
        self.actions = None;
        self.question = None;
        self.vault_came_after_query = false;
        self.refresh(state);
    }

    /// The query was typed while the vault was locked, and the panel has
    /// just unlocked it: the vault was not open before this search.
    pub fn note_unlocked_for_query(&mut self) {
        self.vault_came_after_query = true;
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
                    && exact_hit_takes_return_at_once(
                        exact,
                        !self.vault_came_after_query,
                        &hit.kind,
                    )
            }),
        }
    }

    /// What a press of `command` on the selected row means at `now`: Return
    /// as [`CommandId::ENTRY_PRIMARY`], a copy key, a row of the action list
    /// or a click in the preview. The one question in front of everything the
    /// panel does with an entry. `unlock_under_way` says whether a vault is
    /// still being unlocked.
    ///
    /// First whether the command applies, then whether it has to ask
    /// ([`Self::asks_first`]), then whether the row has been in view for long
    /// enough. The question may come before that: it runs nothing, and it is
    /// an answer for someone who presses Return as soon as the panel is there.
    pub fn press(
        &mut self,
        command: CommandId,
        by: PressedBy,
        unlock_under_way: bool,
        now: Instant,
    ) -> Press {
        let runs = if command == CommandId::ENTRY_PRIMARY {
            self.main_action()
        } else {
            Some(command)
        };
        let Some(runs) = runs.filter(|_| self.enablement(command) == Enablement::Enabled) else {
            self.question = None;
            return Press::NotOffered;
        };
        let asked = self.selected().map(|hit| Asked {
            command,
            by,
            entry_id: hit.entry_id.clone(),
        });
        let seen = self.was_seen(command, runs, unlock_under_way, now);
        if let (Some(why), Some(asked)) = (self.asks_first(command), asked)
            && !unlock_under_way
        {
            match &self.question {
                Some(question) if *question.about() == asked => {
                    if !seen || !question.is_answered_by(&asked, now) {
                        return Press::Asked;
                    }
                }
                _ => {
                    self.question = Some(Question::new(asked));
                    self.said += 1;
                    return Press::Asked;
                }
            }
            self.answered(why);
        } else if !seen {
            self.question = None;
            return Press::NotSeenYet;
        }
        self.question = None;
        Press::Run(runs)
    }

    /// Whether `command` may run at `now` without another press, for a copy
    /// that waited for the next one-time code: it asks nothing, since the key
    /// was pressed seconds ago.
    pub fn may_run(&self, command: CommandId, unlock_under_way: bool, now: Instant) -> bool {
        self.enablement(command) == Enablement::Enabled
            && self.asks_first(command).is_none()
            && self.was_seen(command, command, unlock_under_way, now)
    }

    /// Whether what `command` runs may act on what is on screen at `now`. What
    /// touches a secret, and the copy of the user name, wait for the row
    /// itself; the rest of what Return does goes by [`Self::return_gate`],
    /// which lets one exact match through at once; any other command does not
    /// wait.
    fn was_seen(
        &self,
        command: CommandId,
        runs: CommandId,
        unlock_under_way: bool,
        now: Instant,
    ) -> bool {
        if runs.waits_for_the_row() {
            let since = self
                .selection
                .index()
                .and_then(|index| self.in_view.since(index));
            row_was_seen(since, !unlock_under_way, now)
        } else if command == CommandId::ENTRY_PRIMARY {
            return_accepted(&self.return_gate(unlock_under_way), now)
        } else {
            true
        }
    }

    /// Whether the bar has to ask before `command` acts on the selected row,
    /// by the registry's rule. A sign-in to a system that was confirmed asks no
    /// more, whichever entry or window it was confirmed with.
    fn asks_first(&self, command: CommandId) -> Option<AsksFirst> {
        let hit = self.selected()?;
        let ctx = CommandCtx {
            selection: Some(Selection {
                kind: hit.kind_for_the_production_rule(),
                ..hit.selection(self.explicit)
            }),
            ..self.command_ctx()
        };
        let why = registry::asks_first(command, &ctx)?;
        let confirmed = why == AsksFirst::SignIn
            && hit
                .target
                .is_some_and(|target| self.confirmed.contains(self.vault, target));
        (!confirmed).then_some(why)
    }

    /// The question was answered: the row counts as picked, and a sign-in to
    /// the same system is not asked about again until the vault locks.
    fn answered(&mut self, why: AsksFirst) {
        self.explicit = true;
        if why == AsksFirst::SignIn
            && let Some(target) = self.selected().and_then(|hit| hit.target)
        {
            self.confirmed.add(self.vault, target);
        }
    }

    /// The question is on the screen at `now`. The view says so with every
    /// frame that shows it; without that no press is an answer.
    pub fn question_drawn(&mut self, now: Instant) {
        if let Some(question) = &mut self.question {
            question.question_drawn(now);
        }
    }

    /// Whether the bar asks about a production system.
    pub fn asks(&self) -> bool {
        self.question.is_some()
    }

    /// Escape, or anything else that is no answer: takes the question back.
    /// Says whether there was one.
    pub fn answer_no(&mut self) -> bool {
        self.question.take().is_some()
    }

    /// The search has the keyboard again. Return means what the bar says there
    /// and no longer the card it was on, so a question about that card goes.
    /// Says whether there was one.
    pub fn keyboard_left_the_card(&mut self) -> bool {
        self.question
            .take_if(|question| {
                let asked = question.about();
                asked.by == PressedBy::Return && asked.command != CommandId::ENTRY_PRIMARY
            })
            .is_some()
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
        self.said += 1;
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

    /// The same for a question about another entry.
    fn keep_question_for_selected_only(&mut self) {
        let selected = self.selected().map(|hit| hit.entry_id.clone());
        self.question
            .take_if(|question| Some(&question.about().entry_id) != selected.as_ref());
    }

    fn set_results(&mut self, hits: Vec<Hit>) {
        let shown = self.selected().cloned();
        let remembered = self.remembered_entry.take();
        let kept = shown.as_ref().map(|hit| hit.entry_id.clone());
        let kept = kept.or(remembered);
        let same_rows = hits.len() == self.results.len()
            && hits
                .iter()
                .zip(&self.results)
                .all(|(new, old)| new.entry_id == old.entry_id);
        self.results = hits;
        let index = kept.and_then(|id| self.results.iter().position(|hit| hit.entry_id == id));
        match index {
            Some(index) => {
                self.selection = ListSelection::new(Some(index), self.results.len());
                // What was picked was no production system.
                let was = shown.as_ref().is_some_and(|hit| hit.production);
                if !was && self.selected().is_some_and(|hit| hit.production) {
                    self.explicit = false;
                }
            }
            None => {
                self.selection = ListSelection::first(self.results.len());
                self.explicit = false;
                // What the bar said was about the entry that is gone, and so
                // was what failed.
                if shown.is_some() {
                    self.bar_note = None;
                    self.error = None;
                }
            }
        }
        // The same entry in the same words, wherever it is listed now: a row
        // that moved has a time of its own.
        let same_entry = self.selected() == shown.as_ref();
        if !same_entry {
            self.in_view.clear();
        }
        if !same_rows || !same_entry {
            self.drawn.clear();
        }
        self.keep_wait_for_selected_only();
        self.keep_question_for_selected_only();
        // An open action list is about the selected entry: it goes with it,
        // and follows what changed about it.
        if let Some(open) = self.actions.take() {
            let still = shown.map(|hit| hit.entry_id);
            if self.selected().map(|hit| &hit.entry_id) == still.as_ref() {
                self.actions = Some(self.actions_now().standing_as_in(&open));
            }
        }
    }

    /// ↑ (`-1`) or ↓ (`1`): in the open action list its next row, on the page
    /// without a match the next vault, and otherwise [`Self::move_selection`].
    pub fn arrow(&mut self, delta: isize) {
        let finds_nothing = self.no_match();
        match &mut self.actions {
            Some(actions) => {
                actions.press(&key(if delta < 0 { "up" } else { "down" }));
                self.question = None;
            }
            None if finds_nothing => {
                self.others.step(delta);
                self.bar_note = None;
            }
            None => self.move_selection(delta),
        }
    }

    /// ↑ (`-1`) or ↓ (`1`) in the results. The selection stops at the first
    /// and the last row, and the row it lands on counts as picked.
    pub fn move_selection(&mut self, delta: isize) {
        if self.results.is_empty() {
            return;
        }
        self.selection = move_selection(self.selection, delta);
        self.picked();
    }

    /// The user picked the row that is selected now. The list scrolls to it,
    /// also when it was selected before and had been scrolled away.
    fn picked(&mut self) {
        self.explicit = true;
        self.actions = None;
        self.question = None;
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

    /// Shows `note` in the bar until the selection or the query changes.
    /// An earlier failure is over then, and so is a wait for a one-time
    /// code: the last copy is the one that counts.
    pub fn note(&mut self, note: BarNote) {
        self.copied = note.was_copied().unwrap_or(self.copied);
        self.bar_note = Some(note);
        self.said += 1;
        self.error = None;
        self.waiting_code = None;
        self.question = None;
    }

    /// Whether Escape empties the search before it closes the panel. After a
    /// copy it closes and the search stays, as with ⌘W. Without a row the
    /// page in its place says that Escape empties the search, and it does.
    pub fn escape_empties_the_search(&self) -> bool {
        !self.query.is_empty() && (!self.copied || self.results.is_empty())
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
    /// before is no longer the latest news and goes, and so does the action
    /// list, in whose place the bar says it.
    pub fn fail(&mut self, error: PanelError) {
        if matches!(
            error,
            PanelError::CopyFailed(_) | PanelError::NothingToCopy(_)
        ) {
            self.copied = false;
        }
        self.error = Some(error);
        self.said += 1;
        self.actions = None;
        self.bar_note = None;
        self.waiting_code = None;
        self.question = None;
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
    /// or a new entry where none is selected: never one that locks. The
    /// locked panel has no list.
    pub fn toggle_actions(&mut self) {
        if !self.close_actions() && self.vault_name.is_some() {
            self.error = None;
            self.question = None;
            self.actions = Some(self.actions_now());
        }
    }

    /// The bar asks about the row of `command` in the open action list, which
    /// was clicked: the arrows stand there now, as Return would mean it.
    pub fn stand_on_action(&mut self, command: CommandId) {
        if let Some(actions) = &mut self.actions {
            actions.stand_on(command);
        }
    }

    /// Closes the action list, and takes a question back that was asked over
    /// it. Says whether the list was open.
    pub fn close_actions(&mut self) -> bool {
        let was_open = self.actions.take().is_some();
        if was_open {
            self.question = None;
        }
        was_open
    }

    /// Return in the open action list: the command of the row the arrows
    /// stand on. [`ActionKey::Other`] while the list is closed.
    pub fn return_in_actions(&mut self) -> ActionKey {
        self.actions
            .as_mut()
            .map_or(ActionKey::Other, |actions| actions.press(&key("enter")))
    }

    /// What the command table offers for the selected row now.
    fn actions_now(&self) -> Actions {
        Actions::on(Surface::Panel, &self.command_ctx())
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
            user: Some(hit.user.clone()).filter(|user| !user.is_empty()),
            has_password: hit.has_password,
            has_code: hit.has_otp,
            note: hit.note,
            kind: hit.selected_kind(),
            waits_for_code: self.waiting_code.as_deref() == Some(hit.entry_id.as_str()),
            address: (!hit.address.is_empty()).then(|| hit.address.clone()),
        })
    }

    /// The command Return runs on the selected entry, or `None` without one.
    pub fn main_action(&self) -> Option<CommandId> {
        self.selected().map(Hit::main_action)
    }

    /// What the keys of `command` do on the selected row, see
    /// [`registry::by_the_same_keys`].
    pub fn meant_by_keys(&self, command: CommandId) -> CommandId {
        self.selected().map_or(command, |hit| {
            registry::by_the_same_keys(command, hit.selected_kind())
        })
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
            selection: self.selected().map(|hit| hit.selection(self.explicit)),
        }
    }

    /// The panel closed at `now`. What was on screen is gone with it, the
    /// entries too: the next window reads them again, and has to show the
    /// results, and the selected row, anew. That row is found again by its id
    /// but is not picked any more, so that nothing acts unasked on a
    /// production system nobody picked in the opening it happens in.
    pub fn remember(&mut self, now: Instant) {
        self.remembered_entry = self.selected().map(|hit| hit.entry_id.clone());
        self.results = Vec::new();
        self.selection = ListSelection::first(0);
        self.question = None;
        self.drawn.clear();
        self.in_view.clear();
        self.explicit = false;
        self.waiting_code = None;
        // The timer that ends the flash went with the panel's view.
        self.flashing = None;
        self.hint = None;
        self.others.begin_again();
        self.remembered_at = Some(now);
        self.bar_note = None;
        self.copied = false;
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

    /// Forgets the search, the results and the selection. Which sign-ins were
    /// confirmed is not this model's to forget: it counts until the lock.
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
            // The question stands alone too, and what happened before it is
            // there again when it is taken back.
            _ if self.asks() => None,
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
                let other = !self.others.rows().is_empty() && !self.results.is_empty();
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
            said: self.said,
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
        if let Some(question) = self.question_notice() {
            return (None, Some(question));
        }
        if let Some(actions) = &self.actions {
            let Some(row) = actions.selected_row() else {
                return (None, None);
            };
            let words = match self.selected() {
                Some(hit) if self.main_action() == Some(row.command) => main_words(hit),
                _ => row.label.clone().into(),
            };
            return (Some(words), None);
        }
        if let Some(error) = self.error {
            return (None, Some(BarNotice::Failed(error.text())));
        }
        let goes_on = || {
            let (words, gives) = self.next_vault()?.label();
            Some(Sentence { words, gives })
        };
        (self.selected().map(main_words).or_else(goes_on), None)
    }

    /// The question in words: what the same press does when it comes again,
    /// and to which system and user.
    fn question_notice(&self) -> Option<BarNotice> {
        let asked = self.question.as_ref()?.about();
        let hit = self.selected()?;
        let runs = match asked.command {
            CommandId::ENTRY_PRIMARY => hit.main_action(),
            command => command,
        };
        let keys = match asked.by {
            PressedBy::Return => Some(RETURN),
            PressedBy::Keys => {
                registry::command(asked.command).and_then(|spec| spec.keys.first().copied())
            }
            PressedBy::Click => None,
        };
        let word = registry::primary_label(&hit.selection(true));
        let keys = keys.map(|keys| Shortcut::from_keystroke(keys, word).keys_text());
        let question = match keys {
            None => tr!("quick.question.click"),
            Some(keys) if runs == CommandId::ENTRY_SAP_LOGIN => {
                tr!("quick.question.sign_in", keys = keys)
            }
            Some(keys) if Value::copied_by(runs).is_some() => {
                tr!("quick.question.copy", keys = keys)
            }
            Some(keys) => tr!("quick.question.open", keys = keys),
        };
        let about = match login(hit, self.has_a_twin_with_another_title(hit)) {
            Some(login) => login.briefly(),
            None => {
                let title = hit.title.trim().to_string();
                Sentence {
                    gives: vec![GivesWay::name(0..title.len())],
                    words: title.into(),
                }
            }
        };
        Some(BarNotice::Asks {
            question,
            about: about.words,
            gives: about.gives,
        })
    }

    /// What Return does for `hit`, in words. Where another row shows the same
    /// system under another title, the sentence names the title.
    fn main_words(&self, hit: &Hit) -> Sentence {
        main_words(hit, self.has_a_twin_with_another_title(hit))
    }

    /// Whether another row shows the system of `hit` under another title.
    fn has_a_twin_with_another_title(&self, hit: &Hit) -> bool {
        self.rows_of_the_same_system(hit)
            .iter()
            .any(|other| other.title.trim() != hit.title.trim())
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
            Self::MenuBarOverflow(keys) => {
                tr!("menubar.notch.maybe_hidden", shortcut = keys.text())
            }
        }
    }
}

/// What Return does for `hit`, in words: signing in names the system, the
/// client and the user, when the entry has all three and signing in uses
/// exactly that client and user. `titled` says that another row shows the
/// same system under another title.
fn main_words(hit: &Hit, titled: bool) -> Sentence {
    match hit.main_action() {
        CommandId::ENTRY_SAP_LOGIN => {
            if let Some(login) = login(hit, titled) {
                return login.in_words(|target, user| {
                    tr!("quick.footer.sap_login", target = target, user = user)
                });
            }
            registry::primary_label(&hit.selection(true)).into()
        }
        CommandId::ENTRY_OPEN_WEBSITE => tr!("quick.footer.open_website").into(),
        CommandId::ENTRY_COPY_PASSWORD => tr!("quick.footer.copy_password").into(),
        CommandId::ENTRY_COPY_NUMBER => tr!("quick.footer.copy_card_number").into(),
        _ => registry::primary_label(&hit.selection(true)).into(),
    }
}

/// Where a sign-in goes, as a sentence names it.
struct Login<'a> {
    /// The system and its client in two words, "NHP 100".
    system: String,
    target: String,
    /// Where in `target` the words begin that say more than the system and
    /// its client.
    name: Option<usize>,
    user: &'a str,
}

/// The login of `hit`, when the row shows its system, client and user and
/// signing in uses exactly these. The target is "NHP, client 100". `titled`
/// asks for the title too, which tells the entry from another one for the
/// same system: a title that begins with the system stands alone, "NHP 100
/// Nordhafen", and any other one behind it, "NHP 100 Finance".
fn login(hit: &Hit, titled: bool) -> Option<Login<'_>> {
    let EntryKind::Sap(sap) = &hit.kind else {
        return None;
    };
    let sid = sap.sid.as_ref()?.as_str();
    let (client, user) = shown_login(sap).filter(|_| hit.login_as_shown)?;
    let system = format!("{sid} {client}");
    let title = hit.title.trim();
    if !titled {
        return Some(Login {
            system,
            target: tr!("quick.footer.sap_system", sid = sid, client = client).to_string(),
            name: None,
            user,
        });
    }
    let begins_with_it = kinds::title_pattern(title)
        .is_some_and(|(named, in_client)| named.as_str() == sid && in_client == client);
    let (target, name) = if begins_with_it {
        (title.to_string(), after_the_client(title, client))
    } else {
        (format!("{system} {title}"), Some(system.len() + 1))
    };
    Some(Login {
        system,
        target,
        name,
        user,
    })
}

/// Where in `title`, which begins with a system and `client`, the words begin
/// that are more than that: at the customer in "NHP 100 Nordhafen". `None`
/// when there are none.
fn after_the_client(title: &str, client: &str) -> Option<usize> {
    let end = title.find(client)? + client.len();
    let more = title[end..].trim_start();
    (!more.is_empty()).then(|| title.len() - more.len())
}

impl Login<'_> {
    /// "NHP 100 as N.WEISS", for the bar while it asks: the question takes
    /// most of the line. Where the rest is too short even for this, the user
    /// name gives way as a whole before the system does.
    fn briefly(mut self) -> Sentence {
        if self.name.is_none() {
            self.target.clone_from(&self.system);
        }
        let mut about =
            self.in_words(|target, user| tr!("quick.question.about", target = target, user = user));
        if let Some(at) = about.words.rfind(self.user) {
            about.gives.push(GivesWay::name(at..at + self.user.len()));
        }
        about
    }

    /// `sentence` with the target and the user in it, such as "Sign in to NHP
    /// 100 Nordhafen as N.WEISS". Where that is too long, first the words
    /// that are more than the system give way, then the end of a user name
    /// that is an address.
    fn in_words(&self, sentence: impl Fn(char, char) -> SharedString) -> Sentence {
        // Stand-ins, since each language puts the two where it needs them.
        const TARGET: char = '\u{E000}';
        const USER: char = '\u{E001}';
        let mut words = String::new();
        let (mut target_gives, mut user_gives) = (None, None);
        for piece in sentence(TARGET, USER).split_inclusive([TARGET, USER]) {
            let text = piece.trim_end_matches([TARGET, USER]);
            words.push_str(text);
            let start = words.len();
            match piece[text.len()..].chars().next() {
                Some(TARGET) => {
                    words.push_str(&self.target);
                    target_gives = self
                        .name
                        .map(|name| GivesWay::name(start + name..words.len()));
                }
                Some(_) => {
                    words.push_str(self.user);
                    user_gives = GivesWay::user(self.user, start);
                }
                None => {}
            }
        }
        Sentence {
            words: words.into(),
            gives: target_gives.into_iter().chain(user_gives).collect(),
        }
    }
}

/// `name` as far as a line has room for it ([`line`]): a row is drawn as a
/// whole in every frame. `None` when it cannot be read.
fn in_a_line(name: &str) -> Option<String> {
    readable(name).map(|name| line(&name))
}

/// Leaves of the texts of a kind what a row shows of them ([`in_a_line`]).
fn shorten(kind: &mut EntryKind) {
    let texts = match kind {
        EntryKind::Sap(SapSystem {
            sid: _,
            client,
            role: _,
            line,
            host,
            instance,
            user,
            lang,
            source: _,
        }) => vec![client, line, host, instance, user, lang],
        EntryKind::Remote(RemoteAccess {
            program: Some(RemoteProgram::Other(name)),
            source: _,
        }) => {
            *name = in_a_line(name).unwrap_or_default();
            Vec::new()
        }
        EntryKind::Remote(_)
        | EntryKind::Server(_)
        | EntryKind::Wifi(_)
        | EntryKind::Card(_)
        | EntryKind::Web(_) => Vec::new(),
    };
    for text in texts {
        *text = text.as_deref().and_then(in_a_line);
    }
}

/// An address for the preview. A password in it is taken out before the
/// address is cut: without the `@` behind it nobody could tell it is one.
fn shown_address(url: &str) -> SharedString {
    line(without_password(url).trim_end()).into()
}

/// The most characters of a name read from the disk the panel shows.
pub const NAME_MAX: usize = 60;

/// `text` as the panel may show a name it read from the disk, such as a
/// vault's file name ([`readable_up_to`]). It is empty when nobody could read
/// it. The open panel and the locked panel both show names through it.
pub fn display_untrusted(text: &str) -> SharedString {
    readable_up_to(NAME_MAX, text).unwrap_or_default()
}

/// The vault's name without `.kdbx`, as the windows show it. The name of a file
/// can have nothing in it that shows, and a row without a name cannot be drawn.
pub fn vault_name(path: &Path) -> SharedString {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    readable_up_to(NAME_MAX, &name).unwrap_or_else(|| tr!("main.place.unnamed_vault"))
}

/// The address the panel may open for an entry: http and https only, and
/// an address without a scheme as https, the way the main window opens it.
/// Anything else, `javascript:` and `file:` among them, is `None`, and so is an
/// address that nobody can read whole. It is written as the app has read it,
/// so the host the row shows is the one that opens ([`web_address::website`]).
pub fn web_url(url: &str) -> Option<String> {
    web_address::website(url).map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::CustomField;

    /// Every row is drawn as a whole in every frame, and a text in a vault can
    /// have a hundred million letters.
    #[test]
    fn a_row_has_the_start_of_a_long_text() {
        let long = "\u{e4}".repeat(100_000);
        let entry = VaultEntry {
            title: long.clone(),
            username: long.clone(),
            url: format!("https://example.com/{long}"),
            tags: vec![long.clone()],
            group_path: ["Root".into(), long.as_str().into()].into(),
            ..VaultEntry::default()
        };
        let hit = Hit::new(&entry, 0, false, &"Vault".into());
        let folder = hit.folder.iter().map(String::as_str);
        let shown = [&hit.title, &hit.user, &hit.address, &hit.about, &hit.host];
        for text in shown.into_iter().map(|text| text.as_ref()).chain(folder) {
            assert!(text.len() < 1_100, "{} bytes", text.len());
        }
        // Behind the start there can be another host.
        assert_eq!((&*hit.address, &*hit.host), ("\u{2026}", ""));
        assert!(hit.title.starts_with('\u{e4}') && hit.title.ends_with('\u{2026}'));
    }

    /// Hundreds of signs nobody sees in front of a name take no room from it,
    /// and alone they are no name.
    #[test]
    fn what_nobody_sees_takes_no_room_in_a_row() {
        let unseen = "\u{200b}".repeat(500);
        let name = |name: &str| format!("{unseen}{name}");
        let field = |key: &str, value: String| CustomField {
            key: key.into(),
            value,
            protected: false,
        };
        let entry = VaultEntry {
            title: name("Finance"),
            username: name(""),
            group_path: ["Root".into(), name("Work").into()].into(),
            custom_fields: vec![
                field("SAP_SID", "NHP".into()),
                field("SAP_HOST", name("nhp.example")),
                field("SAP_USER", name("N.WEISS")),
            ],
            ..VaultEntry::default()
        };
        let hit = Hit::new(&entry, 0, false, &"Vault".into());
        assert_eq!((&*hit.title, &*hit.host), ("Finance", "nhp.example"));
        assert_eq!(hit.folder.last().map(String::as_str), Some("Work"));
        assert!(hit.parts.accessible_name().contains(", N.WEISS,"));
        assert!(!hit.has_username && hit.user.is_empty());
    }

    /// Of a very long name only the start is read. The row says that something
    /// is left out, or somebody else would sign in than the one it names.
    #[test]
    fn a_row_does_not_call_the_start_of_a_user_the_user() {
        let long = format!("N.WEISS{}ADMIN", "\u{200b}".repeat(20_000));
        let field = |key: &str, value: &str| CustomField {
            key: key.into(),
            value: value.into(),
            protected: false,
        };
        let system = field("SAP_SID", "NHP");
        let user = field("SAP_USER", &long);
        for (username, custom_fields) in [
            ("OTTO".to_string(), vec![system.clone(), user]),
            (long, vec![system]),
        ] {
            let entry = VaultEntry {
                title: "Finance".into(),
                username,
                custom_fields,
                ..VaultEntry::default()
            };
            let hit = Hit::new(&entry, 0, false, &"Vault".into());
            let name = hit.parts.accessible_name();
            assert!(name.contains(", N.WEISS\u{2026},"));
        }
    }

    /// A text is a note when nothing else is there that somebody could see.
    #[test]
    fn what_nobody_sees_neither_makes_a_note_nor_keeps_one_from_being_one() {
        let is_a_note = |notes: &str, username: &str| {
            let entry = VaultEntry {
                title: "Door".into(),
                notes: notes.into(),
                username: username.into(),
                ..VaultEntry::default()
            };
            Hit::new(&entry, 0, false, &"Vault".into()).note
        };
        assert!(is_a_note("4711", "") && is_a_note("4711", "\u{200b}"));
        assert!(!is_a_note("4711", "nora") && !is_a_note("\u{200b}\n", ""));
    }

    /// Every text of a row and of the preview beside it.
    fn texts(hit: &Hit) -> Vec<String> {
        let mut texts: Vec<String> = [&hit.title, &hit.user, &hit.about, &hit.address, &hit.host]
            .map(ToString::to_string)
            .into();
        texts.push(hit.parts.accessible_name().to_string());
        texts.extend(hit.folder.iter().cloned());
        texts
    }

    /// The preview leaves out a password in an address, by the `@` behind it.
    /// Without its end an address would show the start of the password.
    #[test]
    fn a_cut_address_shows_no_password() {
        let spaces = ["", " ", "\t\u{a0}", &" ".repeat(9_990), &" ".repeat(20_000)];
        for (length, space) in [1, 500, 5_000]
            .into_iter()
            .flat_map(|length| spaces.map(|space| (length, space)))
        {
            let password = "secret".repeat(length);
            for url in [
                format!("//ida:{password}@example.com/"),
                format!("https://ida:a@{password}.x"),
                format!("https://ida:{password}@example.com/"),
                // A `/` in a password typed by hand, and an `@`.
                format!("https://ida:ge/{password}@example.com/"),
                format!("https://ida:ge@{password}@example.com/"),
                format!("https://ida:20/{password}@example.com/"),
                format!("ida:{password}@example.com"),
                format!("https://{password}:{password}@example.com"),
            ] {
                // In these two it stands where the user or the host does, and
                // all of it is looked at.
                let is_whole = space.len() + url.len() <= 10_000;
                let is_no_password =
                    is_whole && (url.starts_with("https://secret") || url.ends_with(".x"));
                let entry = VaultEntry {
                    url: format!("{space}{url}"),
                    ..VaultEntry::default()
                };
                let hit = Hit::new(&entry, 0, false, &"Vault".into());
                for text in texts(&hit) {
                    assert!(is_no_password || !text.contains("secret"), "{text}");
                }
            }
        }
    }

    proptest::proptest! {
        /// The bar names a login only when it is the one that is used, and a
        /// production system is always one the panel asks before.
        #[test]
        fn a_row_names_the_system_it_opens(
            entry in crate::app::confirmed::tests::prepared_entries(),
        ) {
            use crate::app::confirmed::tests::{is_production_in_full, launched};
            let hit = Hit::new(&entry, 0, false, &"Vault".into());
            let Some(says) = launched(&entry) else {
                return Ok(());
            };
            proptest::prop_assert!(hit.production || !is_production_in_full(&entry));
            if let Some(login) = login(&hit, false) {
                let system = format!("{} {}", says("clnt"), says("user"));
                let named = login.system.split_once(' ').map(|(_, client)| client);
                let named = format!("{} {}", named.unwrap_or_default(), login.user);
                proptest::prop_assert_eq!(named, system);
            }
        }
    }

    /// The host a browser goes to. macOS reads what it gets by the rules of
    /// RFC 3986, and so does this.
    fn browsed(url: &str) -> Option<String> {
        let opens = web_url(url)?;
        let host = web_address::tests::host_by_the_rfc(&opens);
        let host = host.unwrap_or_else(|| panic!("nothing opens for {opens}"));
        Some(host.to_string())
    }

    proptest::proptest! {
        /// The host on the row and in the preview is the one of the address
        /// the browser gets, or none. Nothing of a password shows.
        #[test]
        fn a_row_names_the_host_that_opens(
            blanks in proptest::prop_oneof![3 => 0..3_usize, 1 => 9_900..10_010_usize],
            scheme in proptest::sample::select(vec![
                "", "https://", "http:///", "//", "\\\\", "HTTPS:\\", "https:\\\\", "smb://", "https:",
                "https:// /",
            ]),
            user in "[a-d.\\\\]{0,8}",
            password in proptest::collection::vec(
                proptest::sample::select(vec!["q", "7", "20", "/", "\\", "@", ":", "?", "#", "%", "[", " ", "\t", "\n"]),
                0..8,
            ),
            colon in proptest::sample::select(vec![":", "", ".example", ":443\t"]),
            filler in proptest::sample::select(vec![("", 0_usize), ("y", 9_990), ("a", 12_000), ("\t", 10_000)]),
        ) {
            let password = password.concat();
            let url = format!(
                "{}{scheme}{user}{colon}{password}{}@host.example/x",
                " ".repeat(blanks),
                filler.0.repeat(filler.1),
            );
            let entry = VaultEntry { url: url.clone(), ..VaultEntry::default() };
            let hit = Hit::new(&entry, 0, false, &"Vault".into());
            let opens = browsed(&url);
            let is_right = opens.as_deref().unwrap_or_default() == &*hit.host;
            proptest::prop_assert!(is_right, "{:?} of {}", hit.host, url);
            proptest::prop_assert_eq!(hit.url == UrlKind::Web, opens.is_some(), "{}", url);
            if opens.is_some() && !hit.address.ends_with('\u{2026}') {
                proptest::prop_assert_eq!(browsed(&hit.address), opens, "{}", url);
            }
            // Behind an `@` it is the host, whoever meant it as a password, and
            // so it is behind `ab://`.
            let is_a_scheme = scheme.is_empty()
                && password.starts_with("//")
                && user.starts_with(char::is_alphabetic)
                && !user.contains('\\');
            for text in texts(&hit) {
                let is_hidden = password.contains('@')
                    || is_a_scheme
                    || !colon.starts_with(':')
                    || !text.contains('q');
                proptest::prop_assert!(is_hidden, "{} of {}", text, url);
            }
        }
    }

    /// Rows are made with every key, for every entry that is found. Reading
    /// what no row shows would stop the window. How long a row takes here says
    /// nothing, only that two hundred times the text takes no longer.
    #[test]
    fn a_row_costs_the_same_however_long_the_texts_are() {
        let best_of_ten = |letters: usize| {
            let long = "\u{e4} ".repeat(letters);
            let entry = VaultEntry {
                title: long.clone(),
                username: long.clone(),
                url: format!("https://example.com/{long}"),
                tags: vec![long.clone(); 2],
                group_path: [long.as_str().into(), " ".repeat(3 * letters).into()].into(),
                custom_fields: ["SAP_HOST", "SAP_CLIENT", "Comment"]
                    .map(|key| CustomField {
                        key: key.into(),
                        value: long.clone(),
                        protected: false,
                    })
                    .into(),
                ..VaultEntry::default()
            };
            let row = || {
                let start = Instant::now();
                Hit::new(&entry, 0, names_exactly(&entry, "a b"), &"Vault".into());
                start.elapsed()
            };
            (0..10).map(|_| row()).min().expect("ten rounds")
        };
        let (long, longer) = (best_of_ten(10_000), best_of_ten(2_000_000));
        assert!(longer < 4 * long, "{longer:?} instead of {long:?}");
    }

    /// The search and the row read one start of a text, and the row reads it
    /// before it is cut to what it shows.
    #[test]
    fn a_row_and_the_search_agree_about_the_kind() {
        let far = "word ".repeat(1_000);
        let remote = VaultEntry {
            title: format!("{far}VPN"),
            ..VaultEntry::default()
        };
        let hit = Hit::new(&remote, 0, false, &"Vault".into());
        assert!(matches!(hit.kind, EntryKind::Remote(_)));

        // Nobody can read this address whole, but where it leads is no website.
        let desktop = VaultEntry {
            url: format!("rdp://ts1.example/{}", "a".repeat(10_000)),
            ..VaultEntry::default()
        };
        let hit = Hit::new(&desktop, 0, false, &"Vault".into());
        assert!(matches!(hit.kind, EntryKind::Server(_)));
        assert_eq!((&*hit.host, &*hit.address), ("", "\u{2026}"));

        let field = |key: &str, value: String| CustomField {
            key: key.into(),
            value,
            protected: false,
        };
        let system = VaultEntry {
            username: "u".repeat(5_000),
            custom_fields: vec![
                field("SAP_SID", format!("{}NHP", " ".repeat(2_000))),
                field("SAP_CLIENT", "100".into()),
            ],
            ..VaultEntry::default()
        };
        let hit = Hit::new(&system, 0, false, &"Vault".into());
        assert!(hit.production, "NHP is a production system");
        assert!(!hit.login_as_shown, "the row does not show the whole user");
        let EntryKind::Sap(sap) = &hit.kind else {
            panic!("the fields name a system");
        };
        assert!(sap.user.as_ref().is_some_and(|user| user.len() < 1_100));
    }

    #[test]
    fn of_a_name_without_a_letter_only_the_start_is_looked_at() {
        assert_eq!(display_untrusted("\n\u{202e}Vault"), "Vault");
        let blanks = "\n".repeat(20_000);
        assert_eq!(display_untrusted(&format!("{blanks}Vault")), "\u{2026}");
        assert_eq!(
            display_untrusted(&format!("Vault{blanks}")),
            "Vault\u{2026}"
        );
    }

    #[test]
    fn a_vault_has_a_name_whatever_its_file_is_called() {
        for file in [
            "\u{202e}.kdbx",
            " \u{7}.kdbx",
            "\u{200b}.kdbx",
            "  .kdbx",
            "",
        ] {
            assert_eq!(vault_name(Path::new(file)), "Untitled vault", "{file:?}");
        }
        let unseen = "\u{200b}".repeat(NAME_MAX);
        for file in ["/a/ Work.kdbx", &format!("/a/{unseen}Work \u{fe0f}.kdbx")] {
            assert_eq!(vault_name(Path::new(file)), "Work");
        }
    }

    #[test]
    fn only_http_and_https_addresses_open() {
        assert_eq!(
            web_url("https://login.example.com").as_deref(),
            Some("https://login.example.com/")
        );
        assert_eq!(
            web_url(" HTTP://intranet.example/my file ").as_deref(),
            Some("http://intranet.example/my%20file")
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
            "https://{host}.example",
            "",
            "   ",
        ] {
            assert_eq!(web_url(refused), None, "{refused:?} would open");
        }
    }

    /// Behind what a row can look at there may be an `@`, and then the host is
    /// what follows it. A tab or a line break is nothing to a browser, and on
    /// the screen it reads as the end of the address.
    #[test]
    fn an_address_nobody_can_read_whole_has_no_host_and_does_not_open() {
        let far = |sign: &str| sign.repeat(10_000);
        for url in [
            format!("https://bank.example.{}@evil.example/x", far("a")),
            format!("https://bank.example:443{}@evil.example/x", far("\t")),
            format!("https://bank.example:443{}@evil.example/x", far("\n")),
            format!("https://bank.example/{}", far("a")),
            format!("{}https://bank.example", far(" ")),
            "https://bank.example\t@evil.example/x".into(),
            "https://bank.example\r\n@evil.example/x".into(),
            "https://bank.example\n.evil.example/x".into(),
            "bank.example\t.evil.example/x".into(),
            format!("https://bank.example{}@evil.example", " ".repeat(300)),
            "https://bank.example\u{2028}@evil.example".into(),
            "https://\u{202e}elpmaxe.knab@evil.example".into(),
        ] {
            let entry = VaultEntry {
                url: url.clone(),
                ..VaultEntry::default()
            };
            let hit = Hit::new(&entry, 0, false, &"Vault".into());
            let start: String = url.trim_start().chars().take(40).collect();
            assert_eq!((&*hit.host, &*hit.address), ("", "\u{2026}"), "{start:?}");
            assert_eq!(hit.url, UrlKind::Other, "{start:?}");
            assert_eq!(web_url(&url), None, "{start:?}");
        }
        // Around an address they come from copying it.
        let copied = "\thttps://bank.example/x\r\n";
        assert_eq!(web_url(copied).as_deref(), Some("https://bank.example/x"));
        assert_eq!(shown_address(copied), "https://bank.example/x");
    }

    /// macOS takes what is in front of the `@` for a login, and opens nothing
    /// for the other two.
    #[test]
    fn without_a_scheme_a_backslash_makes_no_website() {
        for typed in [
            "bank.example\\@evil.example",
            "bank.example\\team",
            "CORP\\nora",
        ] {
            let entry = VaultEntry {
                url: typed.into(),
                ..VaultEntry::default()
            };
            let hit = Hit::new(&entry, 0, false, &"Vault".into());
            assert_eq!((&*hit.host, hit.url), ("", UrlKind::Other), "{typed}");
            assert_eq!(web_url(typed), None, "{typed}");
        }
        let opens = web_url("//portal.example/team");
        assert_eq!(opens.as_deref(), Some("https://portal.example/team"));
    }

    /// Whoever types backslashes means the slashes, and a browser reads them
    /// so. The panel shows the address like this as well.
    #[test]
    fn an_address_with_backslashes_opens_where_a_browser_would_go() {
        for (typed, shown, opens) in [
            (
                "HTTP:\\\\portal.example\\team?path=a\\b",
                "HTTP://portal.example/team?path=a\\b",
                "http://portal.example/team?path=a\\b",
            ),
            (
                "https:/portal.example/#a\\b",
                "https://portal.example/#a\\b",
                "https://portal.example/#a\\b",
            ),
        ] {
            assert_eq!(web_url(typed).as_deref(), Some(opens), "{typed}");
            assert_eq!(shown_address(typed), shown);
        }
        for typed in [
            "https:\\\\portal.example",
            "https:portal.example",
            "https:////portal.example",
            "\u{200b}https:\\\\portal.example",
        ] {
            let opens = web_url(typed);
            assert_eq!(opens.as_deref(), Some("https://portal.example/"), "{typed}");
            assert_eq!(shown_address(typed), "https://portal.example");
        }
        // Here the backslash belongs to a login, and a browser opens neither.
        for typed in ["smb://CORP\\nora@files.example", "\\\\files.example\\team"] {
            assert_eq!(shown_address(typed), typed);
        }
        assert_eq!(web_url("smb://CORP\\nora@files.example"), None);
        assert_eq!(shown_address("CORP\\nora"), "CORP\\nora");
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
