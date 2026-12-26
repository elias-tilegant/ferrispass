//! A file that is in the cloud already, for a vault that is open here and syncs
//! with nothing: the look at it, and what becomes of both once they are tied.
//!
//! - A look changes nothing, neither here nor there. The file comes into memory as
//!   it is, encrypted. That can take long, and no key waits for it. Then it is opened
//!   with the keys of the vault. What was in it is dropped again, and how many entries
//!   that are is all that is kept.
//! - A key that somebody types for it is tried one at a time: each try takes as
//!   long as an unlock. One that nobody waits for any more does not begin.
//! - The tie is a [`CopyOnItsWay`] like that of a new copy, with [`WasThere`]. Its
//!   first sync compares both, and until something is written "Cancel" ends it. The
//!   file there never goes, whoever cancels.

use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Local};
use keepass::db::DatabaseOpenError;

use super::copy::Step;
use super::*;
use crate::app::start::places::Places;
use crate::keepass::limits::LimitExceeded;
use crate::keepass::merge::{can_be_merged, entries_brought};
use crate::keepass::{is_wrong_key, open_with_one_of};
use crate::sync::config::CloudPlace;
use crate::sync::graph::{self, GraphError};
use crate::sync::icloud::ICloudError;
use crate::sync::service::{self, ServiceError};

/// Where the file is.
#[derive(Clone)]
pub(crate) enum FileAt {
    ICloudDrive(PathBuf),
    Microsoft {
        file: Box<DriveItemHit>,
        token: AccessToken,
        /// Where the account has signed in.
        tenant: Option<String>,
    },
    /// In the folder of FerrisPass, in the OneDrive of whoever has signed in.
    OwnOneDrive {
        name: String,
        token: AccessToken,
    },
}

impl FileAt {
    /// What the place is called that it is in.
    pub fn place(&self) -> CloudPlace {
        match self {
            Self::ICloudDrive(_) => CloudPlace::ICloudDrive,
            Self::Microsoft { file, .. } => CloudPlace::of_address(&file.web_url),
            Self::OwnOneDrive { .. } => CloudPlace::OneDrive,
        }
    }
}

/// One of the two files, for whoever has to choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version {
    /// Without what lies in the trash.
    pub entries: usize,
    /// None as well if some of it is not in its file yet.
    pub saved: Option<DateTime<Local>>,
}

/// The file as it is there, still encrypted.
#[derive(Clone)]
pub(crate) struct FileThere {
    /// Those of the vault, if the two are tied.
    settings: SyncConfig,
    token: AccessToken,
    bytes: Arc<Vec<u8>>,
    saved: Option<DateTime<Local>>,
}

/// It is the vault that is open here.
pub(crate) struct SameVault {
    settings: SyncConfig,
    token: AccessToken,
    key: DatabaseKey,
    /// It opens only with what somebody has typed, and not with what opens the vault
    /// here.
    pub is_typed: bool,
    pub here: Version,
    pub there: Version,
}

impl SameVault {
    /// What has opened it. For a look at a newer version of the file.
    pub fn key(&self) -> DatabaseKey {
        self.key.clone()
    }
}

/// What a look has found. Nothing was changed for it.
pub(crate) enum Look {
    IsTheSame(Box<SameVault>),
    /// No key fits. The file is good for another try.
    DoesNotOpen(Box<FileThere>),
    /// It opens with the password alone, and not with the key file.
    KeyFileDoesNotFit(Box<FileThere>),
    /// It opens, and it is another vault.
    IsAnother(Box<FileThere>),
    /// It is the one of another vault on this Mac.
    BelongsTo(PathBuf),
    No(NoLook),
    /// Nobody waits for it, or the vault is locked by now.
    Nothing,
}

/// Why nobody can say what is in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoLook {
    /// It is damaged, or no vault at all.
    NotReadable,
    TooLarge,
    /// Opening it takes more time or memory than FerrisPass accepts without a
    /// question, and the lock screen is where it asks.
    TakesTooLong,
    /// The sign-in has run out.
    SignedOut,
    Stopped(Stop),
}

/// The file somebody has tied the vault to was there before.
#[derive(Debug)]
pub(in crate::app::state) struct WasThere {
    /// What has opened it. Not after a lock.
    key: Option<DatabaseKey>,
    /// How many entries of the vault are from there.
    came: usize,
}

/// What the first sync of both does right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PutTogether {
    /// Nothing is written yet, and somebody can still cancel.
    Compares,
    SavesHere,
    SavesThere,
}

/// Opens the file.
struct Keys {
    /// The one of the vault here. It comes first.
    own: Option<DatabaseKey>,
    typed: Option<DatabaseKey>,
    /// The same password without the key file, to tell what does not fit.
    without_file: Option<DatabaseKey>,
}

enum Opened {
    With(Box<Database>, DatabaseKey, bool, usize),
    OnlyWithoutTheKeyFile,
    Not(DatabaseOpenError),
    NobodyWaits,
}

impl Keys {
    fn open(self, bytes: &[u8], is_wanted: &AtomicBool) -> Opened {
        /// Whoever waits here is asked once more before its turn.
        static TURN: Mutex<()> = Mutex::new(());
        let try_it = |key: &DatabaseKey| {
            let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
            let is_wanted = is_wanted.load(Ordering::Acquire);
            #[cfg(test)]
            tests::TRIES.set(tests::TRIES.get() + usize::from(is_wanted));
            is_wanted.then(|| open_with_one_of(bytes, vec![key.clone()]))
        };
        let mut why = None;
        let own = self.own.map(|key| (key, false));
        let typed = self.typed.map(|key| (key, true));
        for (key, is_typed) in own.into_iter().chain(typed) {
            match try_it(&key) {
                None => return Opened::NobodyWaits,
                Some(Ok((database, _))) => {
                    let mut icons = Default::default();
                    let entries =
                        crate::keepass::repository::snapshot_with_icons(&database, &mut icons)
                            .live_entries()
                            .len();
                    return Opened::With(Box::new(database), key, is_typed, entries);
                }
                Some(Err(error)) if is_wrong_key(&error) => why = Some(error),
                Some(Err(error)) => return Opened::Not(error),
            }
        }
        match self.without_file.as_ref().map(try_it) {
            Some(None) => Opened::NobodyWaits,
            Some(Some(Ok(_))) => Opened::OnlyWithoutTheKeyFile,
            // The keys of an open vault begin with its own, and a try is about the
            // one that was typed.
            _ => Opened::Not(why.expect("there is always a key to try")),
        }
    }
}

impl AppState {
    /// Gets the file at `at` for `vault`, or says why nobody can look into it. No key
    /// takes part in it, and [`Self::look_at_a_file`] comes next. `None` if the vault
    /// is not open, or syncs by now.
    pub(crate) fn bring_a_file(
        &self,
        vault: &Path,
        at: FileAt,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<FileThere, Look>>> {
        if !self.is_unlocked_path(vault) || self.has_sync_binding_for(vault) {
            return None;
        }
        let (open, vault) = (self.open_files(), vault.to_path_buf());
        Some(cx.background_spawn(async move {
            let no = |why: ServiceError| Look::No(no_look(&why));
            let at = the_file_at(at).map_err(no)?;
            if let Some(other) = whose_it_is(&at, &vault, &open) {
                return Err(Look::BelongsTo(other));
            }
            bring(at, &vault).map_err(no)
        }))
    }

    /// Opens the `file` that was brought here with the keys that `vault` has now, or
    /// with `typed`, which has opened it before. `None` as with
    /// [`Self::bring_a_file`].
    pub(crate) fn look_at_a_file(
        &self,
        vault: &Path,
        file: FileThere,
        typed: Option<DatabaseKey>,
        is_wanted: &Arc<AtomicBool>,
        cx: &mut Context<Self>,
    ) -> Option<Task<Look>> {
        let session = self.vault_session_id_for(vault)?;
        let own = self.keys_of_the_cloud_copy(vault, session)?;
        if self.has_sync_binding_for(vault) {
            return None;
        }
        // Without a copy, the vault has no other one. Whether only its key file is too
        // much is a question about a password that somebody has typed.
        let keys = Keys {
            own: own.into_iter().next(),
            typed,
            without_file: None,
        };
        Some(self.see(vault, session, file, keys, is_wanted, cx))
    }

    /// Tries `password` for a file that was brought here before.
    pub(crate) fn try_a_password(
        &self,
        vault: &Path,
        file: FileThere,
        password: &str,
        is_wanted: &Arc<AtomicBool>,
        cx: &mut Context<Self>,
    ) -> Option<Task<Look>> {
        let session = self.vault_session_id_for(vault)?;
        let document = self.document_for_session(vault, session)?;
        let has_a_key_file = document.keyfile_path().is_some();
        let keys = Keys {
            own: None,
            typed: Some(document.key_with(password)),
            without_file: has_a_key_file.then(|| DatabaseKey::new().with_password(password)),
        };
        Some(self.see(vault, session, file, keys, is_wanted, cx))
    }

    fn see(
        &self,
        vault: &Path,
        session: VaultSessionId,
        file: FileThere,
        keys: Keys,
        is_wanted: &Arc<AtomicBool>,
        cx: &mut Context<Self>,
    ) -> Task<Look> {
        let (vault, is_wanted) = (vault.to_path_buf(), is_wanted.clone());
        let opens = cx.background_spawn(async move {
            let opened = keys.open(&file.bytes, &is_wanted);
            (file, opened)
        });
        cx.spawn(async move |this, cx| {
            let (file, opened) = opens.await;
            let look = this.update(cx, |state, _| {
                state.what_it_is(&vault, session, file, opened)
            });
            look.unwrap_or(Look::Nothing)
        })
    }

    fn what_it_is(
        &self,
        vault: &Path,
        session: VaultSessionId,
        file: FileThere,
        opened: Opened,
    ) -> Look {
        // Copied from nothing: a lock can have come in between.
        let Some(document) = self.document_for_session(vault, session) else {
            return Look::Nothing;
        };
        let (database, key, is_typed, entries) = match opened {
            Opened::With(database, key, is_typed, entries) => (database, key, is_typed, entries),
            Opened::OnlyWithoutTheKeyFile => return Look::KeyFileDoesNotFit(Box::new(file)),
            Opened::Not(error) if is_wrong_key(&error) => {
                return Look::DoesNotOpen(Box::new(file));
            }
            Opened::Not(error) => {
                let costs = crate::keepass::limits::confirmation_required(&error);
                return Look::No(costs.map_or(NoLook::NotReadable, |_| NoLook::TakesTooLong));
            }
            Opened::NobodyWaits => return Look::Nothing,
        };
        if can_be_merged(document.database(), &database).is_err() {
            return Look::IsAnother(Box::new(file));
        }
        Look::IsTheSame(Box::new(SameVault {
            here: Version {
                entries: document.snapshot().live_entries().len(),
                saved: saved_at(vault).filter(|_| self.last_save_is_in_the_file(vault)),
            },
            there: Version {
                entries,
                saved: file.saved,
            },
            settings: file.settings,
            token: file.token,
            key,
            is_typed,
        }))
    }

    /// Ties the vault to the file, and the first sync puts both together. `None` as
    /// with [`Self::copy_to_a_cloud`].
    ///
    /// If the file is another one by now, nothing happens, see
    /// [`NotCopied::IsAnotherNow`].
    pub(crate) fn sync_with_a_file(
        &mut self,
        same: SameVault,
        cx: &mut Context<Self>,
    ) -> Option<(CopyNumber, Task<Copied>)> {
        let SameVault {
            settings,
            token,
            key,
            ..
        } = same;
        let vault = settings.local_path.clone();
        let make = move |_: &Path, _: &Arc<Vec<u8>>| {
            let token = service::good_for_a_copy(token, settings.tenant.as_deref())?;
            Ok(Made {
                settings: service::tie_to_a_file_there(&settings, &token)?,
                token,
                new_folder: None,
            })
        };
        let begun = self.copy_to_a_cloud(&vault, make, cx)?;
        let mut copies = self.copies.iter_mut();
        if let Some(copy) = copies.find(|copy| copy.number == begun.0) {
            copy.was_there = Some(WasThere {
                key: Some(key),
                came: 0,
            });
        }
        Some(begun)
    }

    /// The vault is about to be tied to a file that others can have written in.
    /// What is marked here by now is the owner's, and a mark that comes from there is
    /// not.
    pub(super) fn is_ready_for(&mut self, vault: &Path, key: Option<DatabaseKey>) {
        let Some(session) = self.vault_session_id_for(vault) else {
            return;
        };
        if let Some(marked) = self.marked_entries(vault, session) {
            self.keep_own_marks(vault, session, &marked);
        }
        if let Some(key) = key
            && let Some(document) = self.document_mut_for_session(vault, session)
        {
            document.the_file_there_has(key);
        }
    }

    /// The vault is about to be written with what is in the file there. From here on
    /// nobody can cancel that.
    pub(in crate::app::state) fn both_are_put_together(&mut self, vault: &Path) {
        for copy in &mut self.copies {
            if copy.vault == vault && copy.was_there.is_some() && copy.is_tied() {
                copy.step = Step::InUse;
            }
        }
    }

    /// How many entries of `merged` the vault does not have like that. They are from
    /// the file it is tied to. 0 for a copy that was new.
    pub(in crate::app::state) fn brought_from_there(
        &self,
        vault: &Path,
        session: VaultSessionId,
        merged: &Database,
    ) -> usize {
        let is_from_there =
            |copy: &CopyOnItsWay| copy.vault == vault && copy.is_tied() && copy.was_there.is_some();
        if !self.copies.iter().any(is_from_there) {
            return 0;
        }
        let document = self.document_for_session(vault, session);
        document.map_or(0, |document| entries_brought(document.database(), merged))
    }

    /// The vault has as many entries from there now, see [`Self::brought_from_there`].
    pub(in crate::app::state) fn came_from_there(&mut self, vault: &Path, entries: usize) {
        for copy in &mut self.copies {
            if copy.vault == vault
                && copy.is_tied()
                && let Some(there) = &mut copy.was_there
            {
                there.came += entries;
            }
        }
    }

    /// How many entries the first sync has brought from the file there. It has
    /// worked, and the copy with that `number` was the last one.
    pub(crate) fn brought_by(&self, number: CopyNumber) -> usize {
        let brought = self.brought.filter(|(copy, _)| *copy == number);
        brought.map_or(0, |(_, entries)| entries)
    }

    /// How far the first sync with a file that was there is.
    pub(crate) fn puts_together(&self, number: CopyNumber) -> PutTogether {
        let mut copies = self.copies.iter();
        let copy = copies.find(|copy| copy.number == number);
        match copy {
            Some(copy) if !matches!(copy.step, Step::InUse) => PutTogether::Compares,
            Some(copy) if self.saves_in_flight.contains_key(&copy.vault) => PutTogether::SavesHere,
            _ => PutTogether::SavesThere,
        }
    }

    /// How many questions about the vault nobody has answered yet.
    pub(crate) fn open_questions(&self, vault: &Path) -> usize {
        let session = self.vault_session_id_for(vault);
        let asked = session.and_then(|session| self.differences(OpenVaultId(session)));
        asked.map_or(0, |asked| asked.open())
    }
}

impl WasThere {
    pub(super) fn take_key(&mut self) -> Option<DatabaseKey> {
        self.key.take()
    }

    pub(super) fn came(&self) -> usize {
        self.came
    }
}

/// The one file, and in OneDrive not only its name: that can be another file later.
enum OneFile {
    ICloudDrive(PathBuf),
    Microsoft(Box<DriveItemHit>, AccessToken, Option<String>),
}

fn the_file_at(at: FileAt) -> Result<OneFile, ServiceError> {
    let (file, token, tenant) = match at {
        FileAt::ICloudDrive(file) => return Ok(OneFile::ICloudDrive(file)),
        FileAt::Microsoft {
            file,
            token,
            tenant,
        } => {
            let token = service::good_for_a_copy(token, tenant.as_deref())?;
            (file, token, tenant)
        }
        FileAt::OwnOneDrive { name, token } => {
            let token = service::good_for_a_copy(token, None)?;
            let file = graph::new_file::find(&name, &token)?;
            // It was there when FerrisPass wanted to make one.
            let file = file.ok_or(GraphError::Status {
                status: 404,
                code: None,
            })?;
            (Box::new(file), token, None)
        }
    };
    Ok(OneFile::Microsoft(file, token, tenant))
}

/// The other vault on this Mac that syncs with the file, if there is one. A place
/// without a file is only where one was.
fn whose_it_is(at: &OneFile, vault: &Path, open: &[PathBuf]) -> Option<PathBuf> {
    let mut known = match at {
        OneFile::ICloudDrive(file) => crate::sync::config::copies_of_icloud_file(file),
        OneFile::Microsoft(file, ..) => {
            crate::sync::config::copies_of_remote_file(&file.drive_id, &file.item_id)
        }
    };
    known.retain(|copy| copy != vault);
    Places::beside(open).copy_among(&known)
}

fn bring(at: OneFile, vault: &Path) -> Result<FileThere, ServiceError> {
    let (found, saved) = match at {
        OneFile::ICloudDrive(file) => {
            let found = service::prepare_icloud_connect(&file, vault)?;
            (found, saved_at(&file))
        }
        OneFile::Microsoft(file, token, tenant) => {
            // It can have been saved since somebody found it.
            let now = graph::get_item_metadata(&file.drive_id, &file.item_id, &token);
            let saved = now.map_or(file.last_modified.clone(), |now| now.last_modified);
            let saved = DateTime::parse_from_rfc3339(&saved).ok();
            let found = service::prepare_connect_picked(&file, token, tenant, vault)?;
            (found, saved.map(|at| at.with_timezone(&Local)))
        }
    };
    Ok(FileThere {
        settings: found.config,
        token: found.access_token,
        bytes: Arc::new(found.remote_bytes),
        saved,
    })
}

fn saved_at(file: &Path) -> Option<DateTime<Local>> {
    let at = std::fs::metadata(file).and_then(|file| file.modified());
    Some(DateTime::from(at.ok()?))
}

fn no_look(why: &ServiceError) -> NoLook {
    match why {
        ServiceError::Auth(AuthError::InvalidGrant(_)) => NoLook::SignedOut,
        ServiceError::Graph(GraphError::VaultTooLarge) => NoLook::TooLarge,
        ServiceError::ICloud(ICloudError::Io { source, .. }) if is_too_large(source) => {
            NoLook::TooLarge
        }
        ServiceError::ICloud(ICloudError::Missing) => NoLook::Stopped(Stop::NoVault),
        ServiceError::ICloud(ICloudError::NotKdbx) => NoLook::NotReadable,
        why => NoLook::Stopped(why.into()),
    }
}

fn is_too_large(error: &std::io::Error) -> bool {
    let limit = error.get_ref().and_then(|error| error.downcast_ref());
    limit == Some(&LimitExceeded::FileSize)
}

#[cfg(test)]
pub(crate) mod tests;
