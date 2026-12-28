//! The page of one vault in the settings: password, key file, sync, file,
//! icons, and the end.
//!
//! [`Facts`] is what is known about the vault, [`Facts::page`] the rows of its
//! page, and [`Facts::disconnect`], [`Facts::remove`] and [`Facts::cost`] what
//! a row asks when it unfolds. The rules:
//!
//! - A locked vault has a way to unlock it, its emergency sheet, its file and
//!   the end, and nothing that only the unlocked one can know.
//! - A sentence stands only where it is true, and only as long. What stays,
//!   what is deleted, what goes out right away and what is on this Mac only
//!   each follow from the facts of this moment, in one place for the whole
//!   page.
//! - The buttons follow from them too, and each has a function ([`Act`]).
//!   None of them does nothing.
//! - What somebody has to know before a step stands beside that step, and how
//!   it went below its row ([`Row::result`]).
//! - The keyboard begins on the answer of a question that changes nothing. So
//!   Return is harmless, and so is Escape.
//!
//! Every vault counts as somebody's own. Who else has access, a team password
//! and the color of a vault come once FerrisPass knows that a vault is shared.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};
use gpui::{App, Entity, SharedString};

use super::new_password::{self, Now};
use super::{Note, Tone, change, say, say_if_any, touch_id};
use crate::app::services::emergency_sheet;
use crate::app::services::settings::SettingsStore;
use crate::app::{
    AppState, FaviconDownloadStatus, PasswordChange, SignInAfterwards, StoredForVault, SyncFailure,
    SyncQuestion, SyncStage, UnlockedVault, VaultIcons, VaultSync,
};
use crate::i18n::fmt;
use crate::keepass::limits::KdfCost;
use crate::sync::config::{CloudPlace, SyncProvider};
use crate::sync::icloud;
use crate::sync::other::OtherSync;
use crate::ui::vm::connect::{ICLOUD, ONEDRIVE};
use crate::ui::vm::lock::cost_settings;
use crate::ui::vm::panel::{display_untrusted, vault_name};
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
    /// Its file or its copy waits in iCloud Drive on this Mac, because the storage
    /// of the account is full.
    pub icloud_is_full: bool,
    /// Another program syncs the file, because it is in its folder.
    pub other_sync: Option<OtherSync>,
    /// Its emergency sheet sends people to iCloud Drive.
    pub sheet_is_for_icloud: bool,
    /// `None` while the vault is locked.
    pub open: Option<UnlockedVault>,
    /// The key file is where it was when the vault was unlocked.
    pub key_file_is_there: bool,
    /// Also for a locked vault: a change can end behind the lock.
    pub password_change: Option<PasswordChange>,
    /// It is locked with changes that are not in its file.
    pub unsaved_behind_the_lock: bool,
    /// How many entries in it wait for the unlock with what somebody typed.
    pub drafts: usize,
    /// Something about it waits on the page "Differences".
    pub decides: bool,
    pub stored: StoredForVault,
    /// Touch ID still has the master password from before the last change.
    pub touch_id_is_outdated: bool,
    /// This Mac has a sensor for it.
    pub sensor: bool,
    /// Where the copy is, for a locked vault as well. `None` without a sync,
    /// and when nobody can read where.
    pub place: Option<SyncProvider>,
    /// It is in somebody's OneDrive and not in a library of SharePoint.
    pub in_onedrive: bool,
    /// The window that sets the sync up is there for it. Whoever reads the
    /// facts knows that.
    pub is_being_set_up: bool,
    /// What disconnecting would do with the Microsoft sign-in, with the names
    /// of the vaults that need it.
    pub sign_in: SignIn,
    pub often: Option<u64>,
    /// How many vaults in the list are synced. `None` if that could not be
    /// read.
    pub synced_vaults: Option<usize>,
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
    /// Below the name: how many entries it has, or that it is locked.
    pub state: SharedString,
    pub unlock: Option<Row>,
    pub password: Option<Row>,
    pub sheet: Option<Row>,
    pub key_file: Option<Row>,
    pub sync: Option<Row>,
    pub often: Option<Often>,
    /// How another Mac gets to it.
    pub elsewhere: Option<Row>,
    pub file: Row,
    pub icons: Option<Row>,
    pub end: Row,
}

impl Page {
    /// Every row with buttons that there is, from the top.
    pub fn rows(&self) -> impl Iterator<Item = &Row> {
        let rows = [
            self.unlock.as_ref(),
            self.password.as_ref(),
            self.sheet.as_ref(),
            self.key_file.as_ref(),
            self.sync.as_ref(),
            self.elsewhere.as_ref(),
            Some(&self.file),
            self.icons.as_ref(),
            Some(&self.end),
        ];
        rows.into_iter().flatten()
    }
}

/// The groups of the page, each with its name in the column on the left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// Password, emergency sheet and key file.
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
    /// The name of a file after it.
    pub file: Option<SharedString>,
    pub sign: Sign,
    pub about: Option<SharedString>,
    /// How it went, the last time one of its buttons was pressed.
    pub result: Option<Note>,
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
    /// `emergency_sheet::print`. No password is on it, so the vault may be
    /// locked.
    PrintSheet,
    ShowKeyFile,
    ShowFile,
    /// The window that makes the first copy.
    SetUpSync,
    /// The same window, which is there already.
    ShowTheWindow,
    /// The page that says how another Mac gets to the vault.
    HowElsewhere,
    /// `AppState::sync_now_for_path`.
    SyncNow,
    /// The window that signs in again.
    SignIn,
    /// The questions in the main window, with this vault in front:
    /// `AppState::show_differences`, or where the window has no page for them
    /// the conflict that comes up with `AppState::sync_now_for_path`.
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
            Self::PrintSheet => tr!("vault_settings.sheet.print"),
            Self::ShowKeyFile | Self::ShowFile => tr!("vault_settings.file.show"),
            Self::SetUpSync => tr!("vault_settings.sync.set_up"),
            Self::ShowTheWindow => tr!("vault_settings.sync.show_the_window"),
            Self::HowElsewhere => tr!("vault_settings.elsewhere.how"),
            Self::SyncNow => tr!("vault_settings.sync.now"),
            Self::SignIn => tr!("action.sign_in_vault.label"),
            // As in the main window, where this leads.
            Self::LookAtVersions => tr!("save.choose"),
            Self::LookAtCost => tr!("vault_settings.sync.look"),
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
    pub about: Option<SharedString>,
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

/// When a sync goes on that somebody else has asked to wait. FerrisPass looks
/// after every unlocked vault, unless that is off.
pub fn after_a_pause(by_itself: bool) -> SharedString {
    match by_itself {
        true => tr!("connect.late.by_itself"),
        false => tr!("vault_settings.sync.again_later"),
    }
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
            file: None,
            sign: Sign::None,
            about: None,
            result: None,
            acts: acts.to_vec(),
        }
    }

    fn about(self, sentences: impl IntoIterator<Item = SharedString>) -> Self {
        Self {
            about: say_if_any(sentences),
            ..self
        }
    }

    fn file(self, name: SharedString) -> Self {
        Self {
            file: Some(name),
            ..self
        }
    }

    fn result(self, result: Option<Note>) -> Self {
        Self { result, ..self }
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
        let synced = crate::sync::config::synced_vaults().ok();
        let on_record = synced.iter().flatten().find(|(vault, _)| vault == path);
        let open = state.unlocked_vault(path);
        let place = open
            .as_ref()
            .and_then(|open| open.sync.as_ref()?.place.as_ref())
            .map(|(place, _)| *place)
            .or(on_record.map(|(_, place)| *place));
        let is_listed = |vault: &Path| state.recents().iter().any(|recent| recent.path == vault);
        let synced: Option<Vec<SyncProvider>> = synced.map(|synced| {
            let listed = synced.into_iter().filter(|(vault, _)| is_listed(vault));
            listed.map(|(_, place)| place).collect()
        });
        let in_icloud = icloud::is_icloud_item(path);
        Self {
            path: path.into(),
            name: state.name_in_the_list(path),
            folder: folder_of(path),
            file_is_there: path.exists(),
            in_icloud,
            icloud_is_full: match place {
                Some(SyncProvider::ICloudDrive) => is_full_for_the_copy_of(path),
                Some(SyncProvider::SharePoint) => false,
                None => in_icloud && icloud::has_no_room(path),
            },
            other_sync: crate::sync::other::who_syncs(&crate::app::start::home(), path),
            sheet_is_for_icloud: emergency_sheet::is_for_icloud(path),
            key_file_is_there: open
                .as_ref()
                .and_then(|open| open.key_file.as_ref())
                .is_some_and(|key_file| key_file.exists()),
            open,
            password_change: state.password_change(path),
            unsaved_behind_the_lock: state.holds_unsaved_changes_of(path),
            drafts: state.drafts_of(path),
            decides: state.has_to_decide(path),
            touch_id_is_outdated: state.touch_id_is_outdated(path),
            sensor: touch_id::has_sensor(state),
            place,
            in_onedrive: place == Some(SyncProvider::SharePoint) && is_in_onedrive(path),
            is_being_set_up: false,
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
            synced_vaults: synced.as_ref().map(Vec::len),
            any_in_sharepoint: synced
                .is_some_and(|synced| synced.contains(&SyncProvider::SharePoint)),
            now: Local::now(),
        }
    }

    pub fn page(&self) -> Page {
        let open = self.open.as_ref();
        let sync = open.map(|open| open.sync.as_ref());
        Page {
            name: self.name.clone(),
            state: match open {
                Some(open) => tp!("vault_settings.entries", open.entries),
                None => tr!("vault_settings.locked.state"),
            },
            unlock: open.is_none().then(|| {
                Row::new(tr!("vault_settings.locked.more"), &[Act::Unlock])
                    .result(self.password_result())
            }),
            password: open
                .filter(|open| open.has_password)
                .map(|_| self.password()),
            sheet: self.sheet(),
            key_file: open.and_then(|open| {
                let path = open.key_file.as_deref()?;
                Some(self.key_file(path, open.has_password))
            }),
            sync: sync.map(|sync| match sync {
                Some(sync) => self.synced(sync),
                None => self.not_synced(),
            }),
            often: sync.flatten().and_then(|sync| {
                let (place, _) = sync.place.as_ref()?;
                Some(self.often(*place, sync.stage))
            }),
            elsewhere: self.elsewhere(),
            file: self.file(),
            icons: open.map(|open| icons(&open.icons)),
            end: Row::new(tr!("vault_settings.remove.name"), &[Act::Remove]).about(
                self.file_is_there
                    .then(|| tr!("vault_settings.remove.stays")),
            ),
        }
    }

    fn sync(&self) -> Option<&VaultSync> {
        self.open.as_ref()?.sync.as_ref()
    }

    /// Where the copy is, if there is one as far as anybody knows.
    fn copy(&self) -> Option<&'static str> {
        let gone = SyncStage::Failed(SyncFailure::FileGone);
        let is_gone = self.sync().is_some_and(|sync| sync.stage == gone);
        let place = self.place.filter(|_| !is_gone);
        place.map(|place| self.place_name(place))
    }

    /// The copy, unless the next sync leaves it as it is: it got a password of
    /// its own on another device, nobody can read it, or it is no copy of this
    /// vault.
    fn copy_that_follows(&self) -> Option<&'static str> {
        let stays = [
            SyncStage::Question(SyncQuestion::OtherPassword),
            SyncStage::Failed(SyncFailure::CopyUnreadable),
            SyncStage::Failed(SyncFailure::CannotMerge),
        ];
        let stays = self.sync().is_some_and(|sync| stays.contains(&sync.stage));
        self.copy().filter(|_| !stays)
    }

    /// What is left once FerrisPass lets go of the vault.
    fn stays(&self) -> Option<SharedString> {
        match (self.file_is_there, self.copy()) {
            (true, Some(place)) => Some(tr!("vault_settings.disconnect.stays", place = place)),
            (true, None) => Some(tr!("vault_settings.remove.stays")),
            (false, Some(place)) => {
                Some(tr!("vault_settings.disconnect.copy_stays", place = place))
            }
            (false, None) => None,
        }
    }

    /// What becomes of the Microsoft sign-in with that.
    fn sign_in_afterwards(&self) -> Option<SharedString> {
        match &self.sign_in {
            SignIn::Unsaid => None,
            SignIn::Deleted => Some(tr!("vault_settings.disconnect.sign_in_deleted")),
            SignIn::NeededBy(vaults) => Some(tp!(
                "vault_settings.disconnect.sign_in_needed",
                vaults.len(),
                vaults = fmt::names(vaults),
            )),
        }
    }

    /// That Touch ID goes on is a promise that
    /// `AppState::change_master_password` keeps or takes back in its answer.
    fn password(&self) -> Row {
        let result = self.password_result();
        let touch_id = if self.touch_id_is_outdated {
            // The result says it as well, right after the change.
            let is_said = new_password::says_that_touch_id_has_the_old(self.password_change);
            (!is_said).then(|| touch_id::outdated(self.sensor))
        } else {
            let is_on = self.stored.touch_id;
            is_on.then(|| tr!("vault_settings.password.touch_id"))
        };
        let acts: &[Act] = match self.password_change {
            Some(PasswordChange::Running) => &[],
            _ => &[Act::ChangePassword],
        };
        Row::new(tr!("glossary.password.master"), acts)
            .about(
                [tr!("vault_settings.password.about")]
                    .into_iter()
                    .chain(touch_id),
            )
            .result(result)
    }

    /// The sheet that the first start has promised to be here. It tells where
    /// the vault is and has room for the master password, so there is none for
    /// a vault that is not there or has no password.
    fn sheet(&self) -> Option<Row> {
        let is_there = match self.place {
            Some(SyncProvider::ICloudDrive) => self.copy().is_some(),
            _ => self.file_is_there,
        };
        let open = self.open.as_ref();
        let has_password = open.is_none_or(|open| open.has_password);
        let needs_a_key_file = open.is_some_and(|open| open.key_file.is_some());
        let why = if self.sheet_is_for_icloud {
            tr!("start.sheet.text_icloud")
        } else {
            tr!("start.sheet.text")
        };
        let key_file = needs_a_key_file.then(|| tr!("vault_settings.sheet.key_file"));
        let row = Row::new(tr!("start.paper.title"), &[Act::PrintSheet]);
        (is_there && has_password).then(|| row.about([why].into_iter().chain(key_file)))
    }

    /// How the last change of the master password went.
    fn password_result(&self) -> Option<Note> {
        let has_the_old = self.sync().is_some_and(|sync| sync.old_password);
        let now = Now {
            locked: self.open.is_none(),
            unsaved_behind_the_lock: self.unsaved_behind_the_lock,
            decides: self.decides,
            touch_id: self.stored.touch_id,
            touch_id_is_outdated: self.touch_id_is_outdated,
            sensor: self.sensor,
            old_copy: self.copy_that_follows().filter(|_| has_the_old),
        };
        Some(new_password::outcome(self.password_change?, &now))
    }

    /// Who else needs the new master password. It stands beside the fields for
    /// it, and there is nothing to say about a vault that is on this Mac
    /// alone.
    pub fn new_password_elsewhere(&self) -> Option<SharedString> {
        let copy = self.copy_that_follows();
        let by_others = self.is_in_icloud_drive() || self.other_sync.is_some();
        let is_elsewhere = copy.is_some() || by_others;
        say_if_any(
            copy.map(|place| tr!("vault_settings.new_password.copy", place = place))
                .into_iter()
                .chain(is_elsewhere.then(|| tr!("vault_settings.new_password.other_devices"))),
        )
    }

    /// The file itself, without a sync of FerrisPass.
    fn is_in_icloud_drive(&self) -> bool {
        self.in_icloud && self.file_is_there
    }

    fn key_file(&self, path: &Path, has_password: bool) -> Row {
        let row = |acts| Row::new(tr!("vault_settings.key_file.name"), acts).file(file_name(path));
        if !self.key_file_is_there {
            return row(&[])
                .sign(Sign::Attention)
                .about([tr!("vault_settings.key_file.gone")]);
        }
        let needed = if has_password {
            tr!("vault_settings.key_file.needed_too")
        } else {
            tr!("vault_settings.key_file.needed")
        };
        row(&[Act::ShowKeyFile]).about([needed, tr!("vault_settings.key_file.copy")])
    }

    fn not_synced(&self) -> Row {
        let name = tr!("vault_settings.sync.none");
        if self.is_in_icloud_drive() {
            if self.icloud_is_full {
                return Row::new(tr!("vault_settings.sync.failed"), &[])
                    .sign(Sign::Attention)
                    .about(no_room_in_icloud());
            }
            return Row::new(tr!("vault_settings.sync.by_icloud"), &[Act::HowElsewhere])
                .about([tr!("vault_settings.sync.in_icloud")]);
        }
        if self.in_icloud {
            return Row::new(name, &[]);
        }
        // A second sync beside it would only get in its way.
        if let Some(who) = self.other_sync {
            let name = match who {
                OtherSync::Of(name) => tr!("vault_settings.sync.by_another", name = name),
                OtherSync::Unknown => tr!("vault_settings.sync.by_a_program"),
            };
            return Row::new(name, &[]).about([tr!("vault_settings.sync.in_its_folder")]);
        }
        if self.is_being_set_up {
            let name = tr!("vault_settings.sync.being_set_up");
            return Row::new(name, &[Act::ShowTheWindow])
                .about([tr!("vault_settings.sync.nothing_yet")]);
        }
        let acts: &[Act] = if self.file_is_there {
            &[Act::SetUpSync]
        } else {
            &[]
        };
        Row::new(name, acts).about([tr!("vault_settings.sync.why_sync")])
    }

    /// Only while the copy opens with what opens the vault here, since the
    /// steps say so.
    fn elsewhere(&self) -> Option<Row> {
        let sync = self.sync()?;
        let is_there = sync.place.is_some() && sync.stage != SyncStage::Connecting;
        (is_there && self.copy_that_follows().is_some())
            .then(|| Row::new(tr!("vault_settings.elsewhere.name"), &[Act::HowElsewhere]))
    }

    /// "OneDrive" for a file in somebody's OneDrive, and "SharePoint" for one
    /// in a library.
    fn place_name(&self, place: SyncProvider) -> &'static str {
        match place {
            SyncProvider::SharePoint if self.in_onedrive => ONEDRIVE,
            SyncProvider::SharePoint => "SharePoint",
            SyncProvider::ICloudDrive => ICLOUD,
        }
    }

    fn synced(&self, sync: &VaultSync) -> Row {
        let connecting = tr!("vault_settings.sync.connecting");
        let Some((place, account)) = &sync.place else {
            if sync.stage == SyncStage::Connecting {
                return Row::new(connecting, &[Act::Disconnect]);
            }
            return Row::new(tr!("vault_settings.sync.failed"), &[Act::Disconnect])
                .sign(Sign::Attention)
                .about([tr!("vault_settings.sync.unreadable")]);
        };
        let with = match place {
            SyncProvider::ICloudDrive => tr!("vault_settings.sync.icloud"),
            SyncProvider::SharePoint => tr!(
                "vault_settings.sync.with_account",
                place = self.place_name(*place),
                account = display_untrusted(account),
            ),
        };
        let provider = *place;
        let place = self.place_name(provider);
        let last = sync
            .last
            .map(|at| tr!("vault_settings.sync.last", when = self.when(&at)));
        // While it runs, that is just about to change.
        let is_moving = matches!(sync.stage, SyncStage::Connecting | SyncStage::Running);
        // Who may only read hears that among what helps.
        let may_only_read = sync.stage == SyncStage::Failed(SyncFailure::MayNotChange);
        let ahead = (sync.ahead && self.file_is_there && !is_moving && !may_only_read)
            .then(|| tr!("vault_settings.sync.ahead"));
        let is_saved =
            self.file_is_there && self.open.as_ref().is_some_and(|open| !open.save_failed);
        let exactly = (sync.exactly.as_ref()).map(|error| tr!("save.exactly", error = error));
        let not_synced = || tr!("vault_settings.sync.failed");
        let decision = || tr!("vault_settings.sync.decision");
        let (name, sign, about, act) = match sync.stage {
            // What FerrisPass has sent waits in iCloud Drive on this Mac. The
            // latest changes can still be on their way there. The line about them
            // comes last, because macOS does not have them yet.
            SyncStage::UpToDate | SyncStage::Ready if self.icloud_is_full => (
                not_synced(),
                Sign::Attention,
                no_room_in_icloud().map(Some).to_vec(),
                Some(Act::SyncNow),
            ),
            SyncStage::UpToDate => {
                let (name, sign) = self.up_to_date(sync);
                (name, sign, vec![Some(with)], Some(Act::SyncNow))
            }
            SyncStage::Ready => (
                tr!("vault_settings.sync.ready"),
                Sign::None,
                vec![Some(with)],
                Some(Act::SyncNow),
            ),
            SyncStage::Connecting => (connecting, Sign::None, vec![last], None),
            SyncStage::Running => (
                tr!("vault_settings.sync.running"),
                Sign::None,
                vec![last],
                None,
            ),
            SyncStage::SignInNeeded => (
                tr!("vault_settings.sync.sign_in_needed"),
                Sign::Attention,
                vec![last.or_else(|| Some(tr!("msg.signin_expired")))],
                Some(Act::SignIn),
            ),
            SyncStage::Conflict => (
                decision(),
                Sign::Decision,
                vec![Some(tr!("msg.decision_needed", vault = self.name))],
                Some(Act::LookAtVersions),
            ),
            SyncStage::Question(SyncQuestion::Cost { .. }) => {
                let long = tr!("vault_settings.cost.longer");
                let copy = tr!("vault_settings.cost.copy", place = place, long = long);
                (
                    decision(),
                    Sign::Decision,
                    vec![Some(copy)],
                    Some(Act::LookAtCost),
                )
            }
            // Another try is the way on once the copy has been put right on
            // the other device. A new password here tries by itself.
            SyncStage::Question(SyncQuestion::OtherPassword) => (
                not_synced(),
                Sign::Attention,
                self.other_password(place),
                Some(Act::SyncNow),
            ),
            // Another program has written the file. Another try would only
            // find that again, or the question about it in the main window.
            SyncStage::Waiting => (
                tr!("main.sync.waiting"),
                Sign::None,
                vec![Some(tr!("save.sync_waits"))],
                None,
            ),
            SyncStage::Failed(SyncFailure::Offline) => (
                tr!("vault_settings.sync.offline"),
                Sign::None,
                vec![last],
                Some(Act::SyncNow),
            ),
            // Somebody can take it out of the trash again, and then another try finds
            // it. Without the file on this Mac there is nothing to sync or to set up.
            SyncStage::Failed(SyncFailure::FileGone) => (
                not_synced(),
                Sign::Attention,
                vec![
                    Some(tr!("vault_settings.sync.file_gone", place = place)),
                    (self.file_is_there).then(|| tr!("vault_settings.sync.back_or_start_over")),
                ],
                (self.file_is_there).then_some(Act::SyncNow),
            ),
            SyncStage::Failed(SyncFailure::NoAccess) => {
                let account = display_untrusted(account);
                let what = tr!(
                    "vault_settings.sync.no_access",
                    account = account,
                    place = place
                );
                // Somebody else can change that, and then another try works at once.
                let ask = tr!("connect.no_access.ask");
                let then = tr!("vault_settings.sync.then_again");
                (
                    not_synced(),
                    Sign::Attention,
                    vec![Some(what), Some(ask), Some(then)],
                    Some(Act::SyncNow),
                )
            }
            SyncStage::Failed(SyncFailure::MayNotChange) => {
                let account = display_untrusted(account);
                let what = tr!(
                    "vault_settings.sync.may_not_change",
                    account = account,
                    place = place
                );
                (
                    not_synced(),
                    Sign::Attention,
                    vec![Some(what), Some(tr!("vault_settings.sync.only_here"))],
                    Some(Act::SyncNow),
                )
            }
            SyncStage::Failed(SyncFailure::NoRoom) => (
                not_synced(),
                Sign::Attention,
                vec![
                    Some(tr!("vault_settings.sync.no_room", place = place)),
                    Some(tr!("vault_settings.sync.make_room")),
                ],
                Some(Act::SyncNow),
            ),
            SyncStage::Failed(SyncFailure::Paused) => {
                let by_itself = self.often.is_some();
                (
                    not_synced(),
                    Sign::None,
                    vec![
                        Some(tr!("vault_settings.sync.paused", place = place)),
                        is_saved.then(|| tr!("vault_settings.sync.saved_here")),
                        Some(after_a_pause(by_itself)),
                    ],
                    (!by_itself).then_some(Act::SyncNow),
                )
            }
            SyncStage::Failed(SyncFailure::CopyUnreadable) => (
                not_synced(),
                Sign::Attention,
                vec![
                    Some(tr!("vault_settings.sync.copy_unreadable", place = place)),
                    is_saved.then(|| tr!("vault_settings.sync.not_affected")),
                    self.instead_of_the_copy(provider),
                ],
                Some(Act::SyncNow),
            ),
            // An earlier version of the file is not the way on: whoever shares it
            // can have put another vault there on purpose. Once they have put it
            // right, somebody has to try again.
            SyncStage::Failed(SyncFailure::CannotMerge) => (
                not_synced(),
                Sign::Attention,
                vec![
                    Some(tr!("vault_settings.sync.cannot_merge", place = place)),
                    Some(tr!("vault_settings.sync.right_file")),
                    Some(tr!("vault_settings.sync.or_disconnect")),
                ],
                Some(Act::SyncNow),
            ),
            SyncStage::Failed(SyncFailure::Other) => (
                not_synced(),
                Sign::Attention,
                vec![Some(tr!("vault_settings.sync.did_not_work")), last],
                Some(Act::SyncNow),
            ),
        };
        let acts: Vec<Act> = [Act::Disconnect].into_iter().chain(act).collect();
        Row::new(name, &acts)
            .sign(sign)
            .about(about.into_iter().chain([ahead, exactly]).flatten())
    }

    /// Both had the same, the last time FerrisPass looked. How good that is
    /// depends on when it was, and on what has been saved since.
    fn up_to_date(&self, sync: &VaultSync) -> (SharedString, Sign) {
        if sync.ahead {
            return (tr!("vault_settings.sync.partly"), Sign::None);
        }
        match &sync.last {
            None => (tr!("vault_settings.sync.up_to_date"), Sign::Good),
            Some(at) if at.date_naive() == self.now.date_naive() => {
                let time = fmt::time(at);
                let name = tr!("main.sync.up_to_date", time = time);
                (name, Sign::Good)
            }
            Some(at) => {
                let when = self.when(at);
                (tr!("vault_settings.sync.last_on", when = when), Sign::None)
            }
        }
    }

    /// What the copy did not open with, and what helps.
    fn other_password(&self, place: &'static str) -> Vec<Option<SharedString>> {
        let open = self.open.as_ref();
        let has_password = open.is_some_and(|open| open.has_password);
        let has_key_file = open.is_some_and(|open| open.key_file.is_some());
        let copy = match (has_password, has_key_file) {
            (true, false) => tr!("vault_settings.sync.other_password", place = place),
            (true, true) => tr!("vault_settings.sync.other_key", place = place),
            (false, _) => tr!("vault_settings.sync.other_key_file", place = place),
        };
        // A key file cannot be changed here.
        let way_on = if has_password {
            [
                tr!("vault_settings.sync.the_same_here"),
                tr!("vault_settings.sync.or_disconnect"),
            ]
        } else {
            [
                tr!("vault_settings.sync.change_it_back"),
                tr!("vault_settings.sync.else_disconnect"),
            ]
        };
        [copy].into_iter().chain(way_on).map(Some).collect()
    }

    /// What helps when nobody can read the copy, and never something that puts
    /// another file in its place unseen. OneDrive and SharePoint keep what the
    /// file was before. iCloud Drive does not, but a second copy leaves this one
    /// alone.
    fn instead_of_the_copy(&self, place: SyncProvider) -> Option<SharedString> {
        match place {
            SyncProvider::SharePoint => {
                let place = self.place_name(place);
                Some(tr!("vault_settings.sync.earlier_version", place = place))
            }
            // Without the file on this Mac there is nothing to copy.
            SyncProvider::ICloudDrive => {
                (self.file_is_there).then(|| tr!("vault_settings.sync.second_copy"))
            }
        }
    }

    fn often(&self, place: SyncProvider, stage: SyncStage) -> Often {
        let mut offered = OFTEN.to_vec();
        if !offered.contains(&self.often) {
            // Set by hand. It stays on the list for as long as it is set.
            offered.push(self.often);
            offered.sort_by_key(|seconds| seconds.unwrap_or(u64::MAX));
        }
        let works = matches!(
            stage,
            SyncStage::UpToDate | SyncStage::Ready | SyncStage::Running
        );
        let works = works && !self.icloud_is_full;
        let waits_for_somebody = matches!(
            stage,
            SyncStage::SignInNeeded
                | SyncStage::Conflict
                | SyncStage::Question(_)
                | SyncStage::Waiting
                | SyncStage::Failed(
                    SyncFailure::FileGone
                        | SyncFailure::NoAccess
                        | SyncFailure::NoRoom
                        | SyncFailure::CopyUnreadable
                        | SyncFailure::CannotMerge
                )
        );
        let what_follows = match self.often {
            Some(_) => (works && self.file_is_there).then(|| {
                tr!(
                    "vault_settings.often.at_once",
                    place = self.place_name(place)
                )
            }),
            None => (!waits_for_somebody).then(|| tr!("vault_settings.often.only_by_hand")),
        };
        let is_for_all = self.synced_vaults.is_none_or(|vaults| vaults > 1);
        let microsoft = place == SyncProvider::SharePoint || self.any_in_sharepoint;
        let about = [
            what_follows,
            is_for_all.then(|| tr!("vault_settings.often.every_vault")),
            (self.often.is_none() && microsoft).then(|| tr!("vault_settings.often.sign_in_ends")),
        ];
        Often {
            name: tr!("vault_settings.often.name"),
            label: tr!("vault_settings.often.label"),
            about: say_if_any(about.into_iter().flatten()),
            choices: offered
                .into_iter()
                .map(|seconds| OftenChoice {
                    seconds,
                    name: interval(seconds),
                    current: seconds == self.often,
                })
                .collect(),
        }
    }

    fn file(&self) -> Row {
        let mut name = file_name(&self.path);
        // Nothing in it may be a sign that shows, and then the row needs a
        // word.
        if name.trim().is_empty() {
            name = vault_name(&self.path);
        }
        if self.file_is_there {
            Row::new(name, &[Act::ShowFile])
                .about([tr!("vault_settings.file.folder", folder = self.folder)])
        } else {
            Row::new(name, &[]).about([tr!("save.why.missing")])
        }
    }

    /// What "Disconnect…" asks, or `None` when nothing is synced.
    pub fn disconnect(&self) -> Option<Question> {
        self.sync()?;
        let ends = Some(tr!("vault_settings.disconnect.no_more"));
        let says = [self.stays(), ends, self.sign_in_afterwards()];
        Some(Question {
            says: say(says.into_iter().flatten()),
            verb: tr!("vault_settings.disconnect.do_it"),
        })
    }

    /// What "Remove…" asks. It names what is deleted, and only what there
    /// is. First comes what nobody can get back.
    pub fn remove(&self) -> Question {
        let waits = self.drafts;
        let lost = (waits > 0).then(|| tp!("vault_settings.remove.loses_a_draft", waits));
        let goes = match (self.stored.touch_id, self.stored.sync) {
            (true, true) => Some(tr!("vault_settings.remove.both")),
            (true, false) => Some(tr!("vault_settings.remove.touch_id")),
            (false, true) => Some(tr!("vault_settings.remove.sync")),
            (false, false) => None,
        };
        let hidden = self.stored.hidden_notices;
        let hidden = hidden.then(|| tr!("vault_settings.remove.hidden_notices"));
        let says = [lost, self.stays(), goes, hidden, self.sign_in_afterwards()];
        Question {
            says: say_if_any(says.into_iter().flatten())
                .unwrap_or_else(|| tr!("vault_settings.remove.only_the_list")),
            verb: tr!("vault_settings.remove.do_it"),
        }
    }

    /// The question about the cost of unlocking, or `None` when the sync asks
    /// nothing like it.
    pub fn cost(&self) -> Option<CostQuestion> {
        let sync = self.sync()?;
        let SyncStage::Question(SyncQuestion::Cost { here, there, .. }) = sync.stage else {
            return None;
        };
        let (place, _) = sync.place.as_ref()?;
        let place = self.place_name(*place);
        let long = match there.estimated_seconds() {
            seconds @ ..60 => tp!("vault_settings.cost.seconds", seconds as usize),
            60 => tr!("vault_settings.cost.a_minute"),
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
                tr!("vault_settings.cost.leave_it"),
            ]),
            leave: tr!("vault_settings.cost.leave"),
            accept: tr!("vault_settings.cost.accept"),
        })
    }

    fn when(&self, at: &DateTime<Local>) -> SharedString {
        when(at, &self.now)
    }
}

/// "today at 10:42", in a sentence that is read at `now`.
pub fn when(at: &DateTime<Local>, now: &DateTime<Local>) -> SharedString {
    let time = fmt::time(at);
    let days = (now.date_naive() - at.date_naive()).num_days();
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
    change(cx, |settings| settings.auto_sync_secs = seconds);
}

/// "every 15 minutes". One set by hand need not be whole minutes.
fn interval(seconds: Option<u64>) -> SharedString {
    let count = |count: u64| usize::try_from(count).unwrap_or(usize::MAX);
    match seconds {
        None => tr!("vault_settings.often.never"),
        Some(seconds) if seconds % 60 == 0 => {
            tp!("vault_settings.often.minutes", count(seconds / 60))
        }
        Some(seconds) => tp!("vault_settings.often.seconds", count(seconds)),
    }
}

/// Where the icons come from is said wherever somebody can get them, also
/// after the first time.
fn icons(icons: &VaultIcons) -> Row {
    let row = |acts: &[Act]| Row::new(tr!("vault_settings.icons.name"), acts);
    if let FaviconDownloadStatus::Running { done, total, .. } = icons.download {
        let about = tr!("vault_settings.icons.running", done = done, total = total);
        return row(&[]).about([about]);
    }
    let result = match icons.download {
        FaviconDownloadStatus::Finished { succeeded, .. } if succeeded > 0 => {
            let found = tp!("vault_settings.icons.found", succeeded);
            Some(Note::of(Tone::Good, found))
        }
        FaviconDownloadStatus::Finished {
            total, unanswered, ..
        } if total > 0 && icons.missing > 0 => Some(if unanswered == 0 {
            Note::plain(tr!("vault_settings.icons.none_found"))
        } else {
            Note::bad(tr!("vault_settings.icons.no_answer"))
        }),
        _ => None,
    };
    let row = if icons.missing == 0 {
        row(&[]).about([tr!("vault_settings.icons.none_missing")])
    } else if icons.others_run {
        row(&[]).about([tr!("vault_settings.icons.others_run")])
    } else {
        row(&[Act::GetIcons]).about([tr!("vault_settings.icons.about")])
    };
    row.result(result)
}

/// It is in iCloud Drive on this Mac, and macOS does not get it to iCloud.
fn no_room_in_icloud() -> [SharedString; 2] {
    [
        tr!("vault_settings.sync.icloud_full"),
        tr!("vault_settings.sync.icloud_room"),
    ]
}

fn is_full_for_the_copy_of(vault: &Path) -> bool {
    let settings = crate::sync::config::load_unlocked(vault).ok().flatten();
    settings.is_some_and(|settings| icloud::has_no_room(Path::new(&settings.remote_url)))
}

fn is_in_onedrive(vault: &Path) -> bool {
    // Replaced as a whole, so nobody has to wait for the one who writes them.
    let settings = crate::sync::config::load_unlocked(vault).ok().flatten();
    settings.is_some_and(|settings| settings.place() == CloudPlace::OneDrive)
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

#[cfg(test)]
mod tests;
