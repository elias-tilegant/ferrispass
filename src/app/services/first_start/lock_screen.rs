//! The lock screen of the start window, for a file that was chosen and for a
//! vault that was joined or fetched.
//!
//! In a first start it is the lock screen of the app: the state has one, and
//! this passes on what the page asks and says. For one more vault the main
//! window is there, and its lock screen, or the vault that is open in it, is
//! something else. So the page has a lock screen of its own then, a
//! [`Beside`], and the state hears of the vault once it is unlocked.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gpui::{App, AppContext as _, Context, Task};
use zeroize::Zeroizing;

use super::FirstStartService;
use crate::app::start::flow::Step;
use crate::app::state::{Fetching, UnlockPrompt, VaultStatus};
use crate::app::time::wall_clock;
use crate::app::unlock::failure::UnlockFailure;
use crate::app::unlock::password::{self, KeyFile, Opened};
use crate::keepass::KeePassRepository;
use crate::keepass::limits::KdfCost;

/// The lock screen of one more vault beside the main window.
pub(super) struct Beside {
    vault: PathBuf,
    /// The vault comes from iCloud Drive and is not here yet. Dropped with the
    /// page, and then it does not come any more.
    on_its_way: Option<Fetching>,
    /// The one next to the vault.
    key_file: Option<PathBuf>,
    failure: Option<UnlockFailure>,
    cost: Option<KdfCost>,
    /// Reads the header. Dropped with an answer to what it would ask.
    check: Option<Task<()>>,
    /// Since when the key is made.
    opening: Option<SystemTime>,
}

impl Beside {
    pub fn new(vault: &Path) -> Self {
        Self {
            key_file: KeePassRepository::suggested_keyfile(vault),
            vault: vault.to_path_buf(),
            on_its_way: None,
            failure: None,
            cost: None,
            check: None,
            opening: None,
        }
    }

    /// For a vault that will be at `vault` once it was fetched.
    pub fn on_its_way(vault: &Path, fetching: Fetching) -> Self {
        Self {
            on_its_way: Some(fetching),
            ..Self::new(vault)
        }
    }

    /// The vault is here now, and with it maybe a key file.
    pub fn arrived(&mut self) {
        *self = Self::new(&self.vault);
    }

    pub fn is_here(&self) -> bool {
        self.on_its_way.is_none()
    }

    pub fn vault(&self) -> &Path {
        &self.vault
    }

    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    fn prompt(&self) -> Option<UnlockPrompt> {
        let key_file = || self.key_file.clone();
        (self.is_here() && !self.is_opening())
            .then(|| UnlockPrompt::new(&self.vault, key_file(), self.failure, self.cost))
    }
}

impl FirstStartService {
    /// Whether the file is on this Mac, and the lock screen about it. The main
    /// window can have another vault open while a file is on its way. One that
    /// was refused there has its path in the state, and nobody asks for it.
    pub fn is_here(&self, cx: &App) -> bool {
        let state = self.state.read(cx);
        let is_shown = || match state.vault_status() {
            VaultStatus::Error { .. } => false,
            _ => state.current_vault_path() == self.opened,
        };
        match &self.beside {
            Some(beside) => beside.is_here(),
            None => self.opened.is_some() && is_shown(),
        }
    }

    /// The vault that waits for its password. `None` while there is none, and
    /// while the key is made.
    pub fn prompt(&self, cx: &App) -> Option<UnlockPrompt> {
        match &self.beside {
            Some(beside) => beside.prompt(),
            None => self.state.read(cx).unlock_prompt(),
        }
    }

    pub fn is_opening(&self, cx: &App) -> bool {
        match &self.beside {
            Some(beside) => beside.is_opening(),
            None => matches!(
                self.state.read(cx).vault_status(),
                VaultStatus::Opening { .. }
            ),
        }
    }

    /// Reads the header of the vault that waits for its password, for a cost
    /// that nobody has allowed yet.
    pub fn check_cost(&mut self, cx: &mut Context<Self>) {
        let Some(beside) = &mut self.beside else {
            if let Some(vault) = self.state.read(cx).pending_unlock_path() {
                password::check_cost(&self.state, vault, cx);
            }
            return;
        };
        let vault = beside.vault.clone();
        let cost =
            cx.background_spawn(async move { KeePassRepository::pending_kdf_confirmation(&vault) });
        beside.check = Some(cx.spawn(async move |service, cx| {
            let cost = cost.await;
            let _ = service.update(cx, |service, cx| {
                if let Some(beside) = &mut service.beside {
                    beside.cost = cost;
                    cx.notify();
                }
            });
        }));
    }

    /// The cost on the page is allowed, now and later.
    pub fn allow_cost(&mut self, cx: &mut Context<Self>) {
        match &mut self.beside {
            None => password::allow_pending_cost(&self.state, cx),
            Some(beside) => {
                beside.check = None;
                if let Some(cost) = beside.cost.take() {
                    password::remember_cost(cost, cx);
                }
                cx.notify();
            }
        }
    }

    /// Says on the page why the vault stays locked, or takes that back.
    pub fn say(&mut self, failure: Option<UnlockFailure>, cx: &mut Context<Self>) {
        match &mut self.beside {
            Some(beside) => {
                beside.failure = failure;
                cx.notify();
            }
            None => self.state.update(cx, |state, cx| match failure {
                Some(failure) => state.set_unlock_error(failure, cx),
                None => state.clear_unlock_error(cx),
            }),
        }
    }

    /// Opens the vault that waits for its password, with the key file the page
    /// names and no other. The answer says whether the password was wrong.
    pub fn unlock(
        &mut self,
        password: Zeroizing<String>,
        key_file: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        let Some(vault) = self.prompt(cx).map(|prompt| prompt.path) else {
            return Task::ready(false);
        };
        let round = self.round;
        let key_file = KeyFile::Chosen(key_file);
        if let Some(beside) = &mut self.beside {
            beside.failure = None;
            beside.opening = Some(wall_clock());
            self.note_held(cx);
            cx.notify();
            let opening = password::open(&self.state, vault, password, key_file, cx);
            return cx.spawn(async move |service, cx| {
                let opened = opening.await;
                let wrong =
                    service.update(cx, |service, cx| service.opened_beside(opened, round, cx));
                wrong.unwrap_or(false)
            });
        }
        let attempt = self.state.update(cx, |state, cx| {
            state.begin_open(vault.clone(), cx);
            state.open_attempt()
        });
        let opening = password::open(&self.state, vault, password, key_file, cx);
        let state = self.state.downgrade();
        cx.spawn(async move |_, cx| {
            let opened = opening.await;
            let answer = state.update(cx, |state, cx| opened.show_in(state, attempt, cx));
            answer.unwrap_or_default().wrong_password
        })
    }

    /// The key is made. Whoever has gone back, or locked everything, does not
    /// find the vault unlocked, and hears nothing of it any more.
    fn opened_beside(&mut self, opened: Opened, round: u64, cx: &mut Context<Self>) -> bool {
        let Some(beside) = &mut self.beside else {
            return false;
        };
        if self.round != round || self.flow.step() != Step::Unlock {
            return false;
        }
        let started = beside.opening.take().unwrap_or_else(wall_clock);
        match opened.document() {
            Ok(document) => {
                let vault = beside.vault.clone();
                let is_in = self.state.update(cx, |state, cx| {
                    state.unlock_behind(vault.clone(), document, started, cx)
                });
                if is_in {
                    self.goes_on_with(vault, cx);
                } else {
                    self.locked(cx);
                }
                false
            }
            Err(refusal) => {
                beside.failure = Some(refusal.failure);
                if refusal.cost.is_some() {
                    beside.cost = refusal.cost;
                }
                self.note_held(cx);
                cx.notify();
                refusal.failure.is_wrong_password()
            }
        }
    }
}
