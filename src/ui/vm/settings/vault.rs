//! The page of one vault in the settings: password, key file, sync, file,
//! icons, and the end.
//!
//! [`Facts`] is what is known about the vault, [`Facts::page`] the rows of its
//! page, and [`Facts::disconnect`], [`Facts::remove`] and [`Facts::cost`] what
//! a row asks when it unfolds. The rules:
//!
//! - A locked vault has a way to unlock it, its file and the end, and nothing
//!   that only the unlocked one can know.
//! - A sentence stands only where it is true: that Touch ID goes on only with
//!   Touch ID, that a setting applies to all vaults only with a second one,
//!   Microsoft only where some vault is in SharePoint, and what a question
//!   says will be deleted only where it exists.
//! - The buttons follow the state of the sync, and each has a function
//!   ([`Act`]). None of them does nothing.
//! - Neither answer of a question is on Return, and Escape is the harmless
//!   one.
//!
//! Every vault counts as somebody's own. Who else has access, a team password
//! and the color of a vault come once FerrisPass knows that a vault is shared.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};
use gpui::{App, Entity, SharedString};

use super::{say, set};
use crate::app::services::settings::SettingsStore;
use crate::app::{
    AppState, FaviconDownloadStatus, OpenVault, SignInAfterwards, StoredForVault, SyncFailure,
    SyncQuestion, SyncStage, VaultSync,
};
use crate::i18n::fmt;
use crate::keepass::limits::KdfCost;
use crate::sync::config::SyncProvider;
use crate::ui::vm::lock::cost_settings;
use crate::ui::vm::panel::display_untrusted;
use crate::{tp, tr};

/// How often the changes of other devices can come, in seconds.
const OFTEN: [Option<u64>; 4] = [Some(300), Some(900), Some(1800), None];

/// Everything the page depends on.
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    pub path: PathBuf,
    pub name: SharedString,
    /// What Finder calls the folder of its file.
    pub folder: SharedString,
    pub file_is_there: bool,
    /// The file itself is in iCloud Drive.
    pub in_icloud: bool,
    /// `None` while the vault is locked.
    pub open: Option<OpenVault>,
    /// The key file is where it was when the vault was unlocked.
    pub key_file_is_there: bool,
    pub stored: StoredForVault,
    /// What disconnecting would do with the Microsoft sign-in, with the names
    /// of the vaults that need it.
    pub sign_in: SignIn,
    pub often: Option<u64>,
    /// How many vaults in the list are synced.
    pub synced_vaults: usize,
    /// One of them is in SharePoint.
    pub any_in_sharepoint: bool,
    pub now: DateTime<Local>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignIn {
    /// There is none, or nobody knows what happens with it.
    Unsaid,
    Deleted,
    NeededBy(Vec<SharedString>),
}

/// The page. A row that is `None` is not there, and the page closes up.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub name: SharedString,
    /// Below the name, while it is locked.
    pub state: Option<SharedString>,
    pub unlock: Option<Row>,
    pub password: Option<Row>,
    pub key_file: Option<Row>,
    pub sync: Option<Row>,
    pub often: Option<Often>,
    pub file: Row,
    pub icons: Option<Row>,
    pub end: Row,
}

/// The groups of the page, each with its name in the column on the left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// Password and key file.
    Password,
    /// The sync and how often.
    Sync,
    File,
    Icons,
    /// The end.
    Vault,
}

impl Section {
    pub fn label(self) -> SharedString {
        match self {
            Self::Password => tr!("vault_settings.section.password"),
            Self::Sync => tr!("vault_settings.section.sync"),
            Self::File => tr!("vault_settings.section.file"),
            Self::Icons => tr!("vault_settings.section.icons"),
            Self::Vault => tr!("vault_settings.section.vault"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: SharedString,
    pub sign: Sign,
    pub about: Option<SharedString>,
    /// In the order they stand in.
    pub acts: Vec<Act>,
}

/// The sign before the name of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    None,
    Good,
    Decision,
    Attention,
}

/// What a button of the page does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// The lock screen of the main window for this vault:
    /// `AppState::request_password`.
    Unlock,
    /// Unfolds the step that ends in `AppState::change_master_password`.
    ChangePassword,
    ShowKeyFile,
    ShowFile,
    /// The choice of a place, in the main window with this vault in front.
    SetUpSync,
    /// `AppState::sync_now_for_path`.
    SyncNow,
    /// `AppState::start_sharepoint_reconnect`, with this vault in front.
    SignIn,
    /// The conflict in the main window: `AppState::sync_now_for_path`, with
    /// this vault in front.
    LookAtVersions,
    /// Unfolds [`Facts::cost`].
    LookAtCost,
    /// Unfolds [`Facts::disconnect`], which ends in
    /// `AppState::disconnect_sync_for`.
    Disconnect,
    /// `AppState::start_favicon_download`, with this vault in front.
    GetIcons,
    /// Unfolds [`Facts::remove`], which ends in `AppState::remove_vault`.
    Remove,
}

impl Act {
    pub fn label(self) -> SharedString {
        match self {
            Self::Unlock => tr!("vault_settings.locked.unlock"),
            Self::ChangePassword => tr!("vault_settings.password.change"),
            Self::ShowKeyFile | Self::ShowFile => tr!("vault_settings.file.show"),
            Self::SetUpSync => tr!("vault_settings.sync.set_up"),
            Self::SyncNow => tr!("vault_settings.sync.now"),
            Self::SignIn => tr!("vault_settings.sync.sign_in"),
            Self::LookAtVersions | Self::LookAtCost => tr!("vault_settings.sync.look"),
            Self::Disconnect => tr!("vault_settings.sync.disconnect"),
            Self::GetIcons => tr!("vault_settings.icons.get"),
            Self::Remove => tr!("vault_settings.remove.ask"),
        }
    }
}

/// How often changes come in, with the button that chooses.
#[derive(Clone, Debug, PartialEq)]
pub struct Often {
    pub name: SharedString,
    /// What the button is called for VoiceOver.
    pub label: SharedString,
    pub about: SharedString,
    pub choices: Vec<OftenChoice>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OftenChoice {
    /// For [`set_often`].
    pub seconds: Option<u64>,
    pub name: SharedString,
    pub current: bool,
}

/// Asked in the row it is about: what happens, then the verb and "Cancel".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub says: SharedString,
    pub verb: SharedString,
}

/// Whether to accept that the copy takes longer to unlock. The safe answer is
/// the prominent one: `AppState::put_off_cost`, and the other one
/// `AppState::accept_cost`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CostQuestion {
    pub says: SharedString,
    /// "Here" and "There", each with its settings.
    pub compare: [(SharedString, SharedString); 2],
    pub advice: SharedString,
    pub leave: SharedString,
    pub accept: SharedString,
}

impl Row {
    fn new(name: SharedString, acts: &[Act]) -> Self {
        Self {
            name,
            sign: Sign::None,
            about: None,
            acts: acts.to_vec(),
        }
    }

    fn about(self, sentences: impl IntoIterator<Item = SharedString>) -> Self {
        let about = say(sentences);
        Self {
            about: (!about.is_empty()).then_some(about),
            ..self
        }
    }

    fn sign(self, sign: Sign) -> Self {
        Self { sign, ..self }
    }
}

impl Facts {
    /// Looks at files, so for the moment the page comes up and for every
    /// change of the state after that, and not for every frame.
    pub fn read(path: &Path, state: &Entity<AppState>, cx: &mut App) -> Self {
        let often = SettingsStore::handle(cx)
            .read(cx)
            .get()
            .auto_sync_secs_clamped();
        let state = state.read(cx);
        let listed = state.recents().iter().map(|recent| recent.path.as_path());
        let synced = crate::sync::config::synced_vaults().unwrap_or_default();
        let synced: Vec<SyncProvider> = listed
            .filter_map(|path| Some(synced.iter().find(|(vault, _)| vault == path)?.1))
            .collect();
        let open = state.open_vault(path);
        Self {
            path: path.into(),
            name: state.name_in_the_list(path),
            folder: folder_of(path),
            file_is_there: path.exists(),
            in_icloud: crate::sync::icloud::is_icloud_item(path),
            key_file_is_there: open
                .as_ref()
                .and_then(|open| open.key_file.as_ref())
                .is_some_and(|key_file| key_file.exists()),
            open,
            stored: state.stored_for(path),
            sign_in: match state.sign_in_after_disconnect(path) {
                SignInAfterwards::NotUsed | SignInAfterwards::Unknown => SignIn::Unsaid,
                SignInAfterwards::Deleted => SignIn::Deleted,
                SignInAfterwards::NeededBy(vaults) => SignIn::NeededBy(
                    vaults
                        .iter()
                        .map(|path| state.name_in_the_list(path))
                        .collect(),
                ),
            },
            often,
            synced_vaults: synced.len(),
            any_in_sharepoint: synced.contains(&SyncProvider::SharePoint),
            now: Local::now(),
        }
    }

    pub fn page(&self) -> Page {
        let open = self.open.as_ref();
        let sync = open.map(|open| open.sync.as_ref());
        Page {
            name: self.name.clone(),
            state: open.is_none().then(|| tr!("vault_settings.locked.state")),
            unlock: open
                .is_none()
                .then(|| Row::new(tr!("vault_settings.locked.more"), &[Act::Unlock])),
            password: open
                .filter(|open| open.has_password)
                .map(|_| self.password()),
            key_file: open
                .and_then(|open| open.key_file.as_deref())
                .map(|path| self.key_file(path)),
            sync: sync.map(|sync| match sync {
                Some(sync) => self.synced(sync),
                None => self.not_synced(),
            }),
            often: sync
                .flatten()
                .and_then(|sync| sync.place.as_ref())
                .map(|(place, _)| self.often(*place)),
            file: self.file(),
            icons: open.map(|open| icons(open.icons.as_ref())),
            end: Row::new(tr!("vault_settings.remove.name"), &[Act::Remove])
                .about([tr!("vault_settings.remove.stays")]),
        }
    }

    /// That Touch ID goes on is a promise that
    /// `AppState::change_master_password` keeps or takes back in its answer.
    fn password(&self) -> Row {
        let touch_id = self.stored.touch_id;
        Row::new(tr!("glossary.password.master"), &[Act::ChangePassword]).about(
            [tr!("vault_settings.password.about")]
                .into_iter()
                .chain(touch_id.then(|| tr!("vault_settings.password.touch_id"))),
        )
    }

    fn key_file(&self, path: &Path) -> Row {
        let name = tr!("vault_settings.key_file.name", file = file_name(path));
        let acts: &[Act] = if self.key_file_is_there {
            &[Act::ShowKeyFile]
        } else {
            &[]
        };
        Row::new(name, acts).about([tr!("vault_settings.key_file.about")])
    }

    fn not_synced(&self) -> Row {
        let name = tr!("vault_settings.sync.none");
        if self.in_icloud {
            return Row::new(name, &[]).about([tr!("vault_settings.sync.in_icloud")]);
        }
        Row::new(name, &[Act::SetUpSync]).about([tr!("vault_settings.sync.why_sync")])
    }

    fn synced(&self, sync: &VaultSync) -> Row {
        let place = || place_name(sync.place.as_ref().map(|(place, _)| *place));
        let with = || match sync.place.as_ref()? {
            (SyncProvider::ICloudDrive, _) => Some(tr!("vault_settings.sync.icloud")),
            (SyncProvider::SharePoint, account) => Some(tr!(
                "vault_settings.sync.with_account",
                place = place()?,
                account = display_untrusted(account),
            )),
        };
        let last = || {
            sync.last
                .map(|at| tr!("vault_settings.sync.last", when = self.when(&at)))
        };
        let ahead = || sync.ahead.then(|| tr!("vault_settings.sync.ahead"));
        // Nothing but the settings of the sync is broken without a place, and
        // then there is no sentence about it either.
        let (name, sign, about, act) = match sync.stage {
            SyncStage::UpToDate => {
                let name = match sync.last {
                    Some(at) => tr!("vault_settings.sync.up_to_date", time = self.time(&at)),
                    None => tr!("vault_settings.sync.ready"),
                };
                (name, Sign::Good, vec![with()], Some(Act::SyncNow))
            }
            SyncStage::Ready => (
                tr!("vault_settings.sync.ready"),
                Sign::None,
                vec![with()],
                Some(Act::SyncNow),
            ),
            SyncStage::Connecting => (
                tr!("vault_settings.sync.connecting"),
                Sign::None,
                vec![last()],
                None,
            ),
            SyncStage::Running => (
                tr!("vault_settings.sync.running"),
                Sign::None,
                vec![last()],
                None,
            ),
            SyncStage::SignInNeeded => (
                tr!("vault_settings.sync.sign_in_needed"),
                Sign::Attention,
                vec![Some(tr!("msg.signin_expired"))],
                Some(Act::SignIn),
            ),
            SyncStage::Conflict => (
                tr!("vault_settings.sync.decision"),
                Sign::Decision,
                vec![Some(tr!("msg.decision_needed", vault = self.name))],
                Some(Act::LookAtVersions),
            ),
            SyncStage::Question(SyncQuestion::Cost { .. }) => (
                tr!("vault_settings.sync.decision"),
                Sign::Decision,
                vec![place().map(|place| {
                    let long = tr!("vault_settings.cost.longer");
                    tr!("vault_settings.cost.copy", place = place, long = long)
                })],
                Some(Act::LookAtCost),
            ),
            SyncStage::Question(SyncQuestion::OtherPassword) => (
                tr!("vault_settings.sync.failed"),
                Sign::Attention,
                vec![place().map(|place| tr!("vault_settings.sync.other_password", place = place))],
                Some(Act::SyncNow),
            ),
            SyncStage::Failed(SyncFailure::Offline) => (
                tr!("vault_settings.sync.offline"),
                Sign::None,
                vec![last(), ahead()],
                Some(Act::SyncNow),
            ),
            // Another try would not find it either.
            SyncStage::Failed(SyncFailure::FileGone) => (
                tr!("vault_settings.sync.failed"),
                Sign::Attention,
                vec![place().map(|place| tr!("vault_settings.sync.file_gone", place = place))],
                None,
            ),
            SyncStage::Failed(SyncFailure::Other) => (
                tr!("vault_settings.sync.failed"),
                Sign::Attention,
                vec![
                    Some(tr!("vault_settings.sync.did_not_work")),
                    last(),
                    ahead(),
                ],
                Some(Act::SyncNow),
            ),
        };
        let acts: Vec<Act> = [Act::Disconnect].into_iter().chain(act).collect();
        Row::new(name, &acts)
            .sign(sign)
            .about(about.into_iter().flatten())
    }

    fn often(&self, place: SyncProvider) -> Often {
        let mut offered = OFTEN.to_vec();
        if !offered.contains(&self.often) {
            // Set by hand. It stays on the list for as long as it is set.
            offered.push(self.often);
            offered.sort_by_key(|seconds| seconds.unwrap_or(u64::MAX));
        }
        let mut about = match self.often {
            Some(_) => vec![
                place_name(Some(place))
                    .map(|place| tr!("vault_settings.often.at_once", place = place)),
            ],
            None => vec![
                Some(tr!("vault_settings.often.only_by_hand")),
                self.any_in_sharepoint
                    .then(|| tr!("vault_settings.often.sign_in_ends")),
            ],
        };
        about.push((self.synced_vaults > 1).then(|| tr!("vault_settings.often.every_vault")));
        Often {
            name: tr!("vault_settings.often.name"),
            label: tr!("vault_settings.often.label"),
            about: say(about.into_iter().flatten()),
            choices: offered
                .into_iter()
                .map(|seconds| OftenChoice {
                    seconds,
                    name: match seconds {
                        Some(seconds) => {
                            let minutes = (seconds / 60).max(1) as usize;
                            tp!("vault_settings.often.minutes", minutes)
                        }
                        None => tr!("vault_settings.often.never"),
                    },
                    current: seconds == self.often,
                })
                .collect(),
        }
    }

    fn file(&self) -> Row {
        let name = file_name(&self.path);
        if self.file_is_there {
            Row::new(name, &[Act::ShowFile])
                .about([tr!("vault_settings.file.folder", folder = self.folder)])
        } else {
            Row::new(name, &[]).about([tr!("save.why.missing")])
        }
    }

    /// What "Disconnect ..." asks, or `None` when nothing is synced.
    pub fn disconnect(&self) -> Option<Question> {
        let sync = self.open.as_ref()?.sync.as_ref()?;
        let place = sync.place.as_ref().map(|(place, _)| *place);
        let stays = match place_name(place) {
            Some(place) => tr!("vault_settings.disconnect.stays", place = place),
            None => tr!("vault_settings.disconnect.stays_here"),
        };
        let sign_in = match &self.sign_in {
            SignIn::Unsaid if place == Some(SyncProvider::SharePoint) => None,
            SignIn::Unsaid => Some(tr!("vault_settings.disconnect.no_more")),
            SignIn::Deleted => Some(tr!("vault_settings.disconnect.sign_in_deleted")),
            SignIn::NeededBy(vaults) => Some(tp!(
                "vault_settings.disconnect.sign_in_needed",
                vaults.len(),
                vaults = one_after_the_other(vaults),
            )),
        };
        Some(Question {
            says: say([stays].into_iter().chain(sign_in)),
            verb: tr!("vault_settings.disconnect.do_it"),
        })
    }

    /// What "Remove ..." asks. It names what is deleted, and only what there
    /// is.
    pub fn remove(&self) -> Question {
        let goes = match (self.stored.touch_id, self.stored.sync) {
            (true, true) => Some(tr!("vault_settings.remove.both")),
            (true, false) => Some(tr!("vault_settings.remove.touch_id")),
            (false, true) => Some(tr!("vault_settings.remove.sync")),
            (false, false) => None,
        };
        Question {
            says: say([tr!("vault_settings.remove.stays")].into_iter().chain(goes)),
            verb: tr!("vault_settings.remove.do_it"),
        }
    }

    /// The question about the cost of unlocking, or `None` when the sync asks
    /// nothing like it.
    pub fn cost(&self) -> Option<CostQuestion> {
        let sync = self.open.as_ref()?.sync.as_ref()?;
        let SyncStage::Question(SyncQuestion::Cost { here, there, .. }) = sync.stage else {
            return None;
        };
        let place = place_name(sync.place.as_ref().map(|(place, _)| *place))?;
        let long = match there.estimated_seconds() {
            seconds @ ..60 => tp!("vault_settings.cost.seconds", seconds as usize),
            _ => tr!("vault_settings.cost.minutes"),
        };
        let settings = |cost: Option<&KdfCost>| match cost {
            Some(cost) => cost_settings(cost),
            None => tr!("vault_settings.tech.aes"),
        };
        Some(CostQuestion {
            says: tr!("vault_settings.cost.copy", place = place, long = long),
            compare: [
                (tr!("vault_settings.cost.here"), settings(here.as_ref())),
                (tr!("vault_settings.cost.there"), settings(Some(&there))),
            ],
            advice: say([
                tr!("vault_settings.cost.yourself"),
                tr!("vault_settings.cost.rests"),
            ]),
            leave: tr!("vault_settings.cost.leave"),
            accept: tr!("vault_settings.cost.accept"),
        })
    }

    /// The time alone, as long as it was today.
    fn time(&self, at: &DateTime<Local>) -> SharedString {
        if at.date_naive() == self.now.date_naive() {
            fmt::time(at).into()
        } else {
            self.when(at)
        }
    }

    fn when(&self, at: &DateTime<Local>) -> SharedString {
        let time = fmt::time(at);
        let days = (self.now.date_naive() - at.date_naive()).num_days();
        match days {
            0 => tr!("vault_settings.when.today", time = time),
            1 => tr!("vault_settings.when.yesterday", time = time),
            _ => tr!(
                "vault_settings.when.on_day",
                date = fmt::date(at),
                time = time
            ),
        }
    }
}

/// Why a vault was not removed.
pub fn not_removed(why: crate::app::RemovalRefused) -> SharedString {
    use crate::app::RemovalRefused;
    match why {
        RemovalRefused::Unsaved => tr!("vault_settings.remove.unsaved"),
        RemovalRefused::StillSaving => tr!("vault_settings.remove.still_saving"),
        RemovalRefused::UnsavedBehindTheLock => {
            tr!("vault_settings.remove.unsaved_behind_the_lock")
        }
        RemovalRefused::AnotherConnects => another_connects(),
        RemovalRefused::TouchIdStays => tr!("vault_settings.remove.touch_id_stays"),
    }
}

/// `AppState::disconnect_sync_for` said no, and nothing has changed.
pub fn another_connects() -> SharedString {
    tr!("vault_settings.another_connects")
}

/// From now on, for every synced vault.
pub fn set_often(seconds: Option<u64>, cx: &mut App) {
    set(|settings| settings.auto_sync_secs = seconds, cx);
}

fn icons(status: Option<&FaviconDownloadStatus>) -> Row {
    let name = tr!("vault_settings.icons.name");
    let about = match status {
        None | Some(FaviconDownloadStatus::Idle) => tr!("vault_settings.icons.about"),
        Some(FaviconDownloadStatus::Running { done, total, .. }) => {
            let about = tr!("vault_settings.icons.running", done = done, total = total);
            return Row::new(name, &[]).about([about]);
        }
        Some(FaviconDownloadStatus::Finished { total: 0, .. }) => {
            tr!("vault_settings.icons.none_missing")
        }
        Some(FaviconDownloadStatus::Finished { succeeded: 0, .. }) => {
            tr!("vault_settings.icons.none_found")
        }
        Some(FaviconDownloadStatus::Finished { succeeded, .. }) => {
            tp!("vault_settings.icons.found", *succeeded)
        }
    };
    Row::new(name, &[Act::GetIcons]).about([about])
}

fn place_name(place: Option<SyncProvider>) -> Option<&'static str> {
    Some(match place? {
        SyncProvider::SharePoint => "SharePoint",
        SyncProvider::ICloudDrive => "iCloud Drive",
    })
}

fn file_name(path: &Path) -> SharedString {
    let name = path.file_name().unwrap_or(path.as_os_str());
    display_untrusted(&name.to_string_lossy())
}

fn folder_of(path: &Path) -> SharedString {
    let Some(folder) = path.parent() else {
        return SharedString::default();
    };
    match crate::platform::finder::shown_name(folder) {
        Some(name) => display_untrusted(&name),
        None => file_name(folder),
    }
}

/// "A", "A and B", "A, B and C".
fn one_after_the_other(names: &[SharedString]) -> SharedString {
    match names {
        [] => SharedString::default(),
        [name] => name.clone(),
        [others @ .., last] => {
            let others: Vec<&str> = others.iter().map(|name| &**name).collect();
            tr!(
                "vault_settings.disconnect.and",
                others = others.join(", "),
                last = last
            )
        }
    }
}

#[cfg(test)]
mod tests;
