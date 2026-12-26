//! A file that is in the cloud already, wired to the open vault. [`There`] decides
//! which page comes next. This does what it asks for, drops late answers, and holds
//! what a look has found for as long as a page needs it.
//!
//! - [`AppState`] looks at the file, ties the vault to it, and knows how far the
//!   first sync is.
//! - Closing the window is "Cancel", see [`FileThereService::cancel`]. That counts
//!   until something is written, and the file there stays either way.
//! - A lock ends the pages. A vault that is tied by then stays tied, and goes on
//!   with the file when it is unlocked.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{Context, Entity, Subscription, Task};
use keepass::DatabaseKey;

use super::lock::{self, LockWaits, Locked};
use crate::app::AppState;
use crate::app::connect::copy::Cloud;
use crate::app::connect::there::{Ask, Found, NotThis, Page, Sides, There};
use crate::app::state::{Copied, CopyNumber, FileAt, FileThere, FirstSync, Look, SameVault};
use crate::sync::config::CloudPlace;
use crate::sync::service::NotCopied;
use crate::sync::shared_vault::Stop;

pub struct FileThereService {
    there: There,
    state: Entity<AppState>,
    vault: PathBuf,
    /// Where the file is, with the sign-in for it.
    at: Option<FileAt>,
    found: Kept,
    /// What somebody has typed and what has opened the file, while the vault is
    /// being tied to it. If the file has changed, this opens the newer one once that
    /// is here.
    typed: Option<DatabaseKey>,
    /// False as soon as nobody waits for the answer to the last question.
    is_wanted: Arc<AtomicBool>,
    number: Option<CopyNumber>,
    /// The vault was tied to it, whatever has become of that.
    was_tied: bool,
    _subscriptions: [Subscription; 3],
}

/// What a look has left for the page.
enum Kept {
    Nothing,
    /// For a password. It is still encrypted.
    File(Box<FileThere>),
    /// For the press that ties the vault to it.
    Same(Box<SameVault>),
}

impl FileThereService {
    /// Looks at once. `is_chosen` as in [`There::new`].
    pub(crate) fn new(
        state: Entity<AppState>,
        vault: PathBuf,
        name: String,
        at: FileAt,
        is_chosen: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let cloud = match at {
            FileAt::ICloudDrive(_) => Cloud::ICloudDrive,
            _ => Cloud::OneDrive,
        };
        let there = There::new(cloud, name, is_chosen);
        let mut service = Self::at(there, state, vault, Some(at), cx);
        service.act(cx, There::look);
        service
    }

    /// Any page, for the tests of how it looks. It leads to no file.
    #[cfg(test)]
    pub(crate) fn showing(
        there: There,
        state: Entity<AppState>,
        vault: PathBuf,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::at(there, state, vault, None, cx)
    }

    fn at(
        there: There,
        state: Entity<AppState>,
        vault: PathBuf,
        at: Option<FileAt>,
        cx: &mut Context<Self>,
    ) -> Self {
        let locks = lock::install(&state, cx);
        Self {
            there,
            vault,
            at,
            found: Kept::Nothing,
            typed: None,
            is_wanted: Arc::default(),
            number: None,
            was_tied: false,
            _subscriptions: [
                cx.subscribe(&locks, |service, _, _: &Locked, cx| service.forget(cx)),
                cx.subscribe(&locks, |service, _, _: &LockWaits, cx| service.forget(cx)),
                cx.observe(&state, |service, _, cx| service.look(cx)),
            ],
            state,
        }
    }

    pub fn there(&self) -> &There {
        &self.there
    }

    /// Everything somebody does on the pages, except for [`Self::check`]. What it
    /// asks for is done.
    pub fn act(&mut self, cx: &mut Context<Self>, what: impl FnOnce(&mut There) -> Option<Ask>) {
        let question = self.there.question();
        let ask = what(&mut self.there);
        if self.there.question() != question {
            self.is_wanted.store(false, Ordering::Release);
        }
        match (&self.found, self.there.page()) {
            (Kept::File(_), Page::DoesNotOpen) | (Kept::Same(_), Page::Same | Page::Joining) => {}
            _ => self.found = Kept::Nothing,
        }
        // "Try again" can still need it.
        if !matches!(
            self.there.page(),
            Page::Joining | Page::Looking | Page::Stopped
        ) {
            self.typed = None;
        }
        match ask {
            Some(Ask::Look) => self.look_at_it(cx),
            Some(Ask::Tie) => self.tie(cx),
            Some(Ask::Sync) => {
                let doing = self.state.update(cx, |state, cx| {
                    state.sync_now_for_path(&self.vault, cx);
                    self.number.map(|number| state.puts_together(number))
                });
                // What the sync before has written, nobody cancels any more.
                if let Some(doing) = doing {
                    self.there.goes_on(doing);
                }
            }
            None => {}
        }
        cx.notify();
    }

    /// "Check", with the password that somebody has typed for the file.
    pub fn check(&mut self, password: &str, cx: &mut Context<Self>) {
        let Kept::File(file) = &self.found else {
            return;
        };
        let file = FileThere::clone(file);
        if !self.there.try_it() {
            return;
        }
        let is_wanted = self.asks();
        let looks = self.state.update(cx, |state, cx| {
            state.try_a_password(&self.vault, file, password, &is_wanted, cx)
        });
        self.wait_for(looks, cx);
        cx.notify();
    }

    /// "Cancel", and closing the window.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.there.page() == Page::Joining
            && self.there.can_cancel()
            && let Some(number) = self.number
        {
            self.state
                .update(cx, |state, cx| state.cancel_the_copy(number, cx));
        }
        self.forget(cx);
    }

    fn forget(&mut self, cx: &mut Context<Self>) {
        self.at = None;
        self.typed = None;
        self.number = None;
        self.act(cx, |there| {
            there.forget();
            None
        });
    }

    // The look.

    /// For a question that is asked now.
    fn asks(&mut self) -> Arc<AtomicBool> {
        self.is_wanted = Arc::new(AtomicBool::new(true));
        self.is_wanted.clone()
    }

    /// Brings the file, which can take as long as a server does. The keys come after
    /// that: a lock would not reach them while they wait for it.
    fn look_at_it(&mut self, cx: &mut Context<Self>) {
        let question = self.there.question();
        let at = self.at.clone();
        let brings = at.and_then(|at| {
            self.state
                .update(cx, |state, cx| state.bring_a_file(&self.vault, at, cx))
        });
        cx.spawn(async move |service, cx| {
            // Without one, the vault is locked or syncs by now.
            let brought = match brings {
                Some(brings) => brings.await,
                None => Err(Look::Nothing),
            };
            let _ = service.update(cx, |service, cx| {
                if service.there.question() != question {
                    return;
                }
                match brought {
                    Ok(file) => service.open_it(file, cx),
                    Err(look) => service.looked(look, cx),
                }
            });
        })
        .detach();
    }

    fn open_it(&mut self, file: FileThere, cx: &mut Context<Self>) {
        let is_wanted = self.asks();
        let typed = self.typed.take();
        let looks = self.state.update(cx, |state, cx| {
            state.look_at_a_file(&self.vault, file, typed, &is_wanted, cx)
        });
        self.wait_for(looks, cx);
    }

    fn wait_for(&mut self, looks: Option<Task<Look>>, cx: &mut Context<Self>) {
        let question = self.there.question();
        cx.spawn(async move |service, cx| {
            let look = match looks {
                Some(looks) => looks.await,
                None => Look::Nothing,
            };
            let _ = service.update(cx, |service, cx| {
                if service.there.question() == question {
                    service.looked(look, cx);
                }
            });
        })
        .detach();
    }

    fn looked(&mut self, look: Look, cx: &mut Context<Self>) {
        let mut keeps = |file| self.found = Kept::File(file);
        let found = match look {
            Look::IsTheSame(same) => {
                let sides = Sides {
                    here: same.here,
                    there: same.there,
                    is_typed: same.is_typed,
                };
                self.found = Kept::Same(same);
                Found::Same(sides)
            }
            Look::DoesNotOpen(file) => {
                keeps(file);
                Found::DoesNotOpen
            }
            Look::KeyFileDoesNotFit(file) => {
                keeps(file);
                Found::KeyFileDoesNotFit
            }
            Look::IsAnother(file) => {
                keeps(file);
                Found::Not(NotThis::AnotherVault)
            }
            Look::BelongsTo(vault) => Found::Not(NotThis::BelongsTo(vault)),
            Look::No(why) => why.into(),
            Look::Nothing => Found::Stopped(Stop::Other),
        };
        self.act(cx, |there| {
            there.found(found);
            None
        });
    }

    // Both together.

    fn tie(&mut self, cx: &mut Context<Self>) {
        let found = std::mem::replace(&mut self.found, Kept::Nothing);
        let (Kept::Same(same), Some(at)) = (found, &self.at) else {
            return;
        };
        let place = at.place();
        self.typed = same.is_typed.then(|| same.key());
        self.was_tied = false;
        let begun = (self.state).update(cx, |state, cx| state.sync_with_a_file(*same, cx));
        let Some((number, begun)) = begun else {
            self.act(cx, There::given_up);
            return;
        };
        self.number = Some(number);
        let question = self.there.question();
        let (state, vault) = (self.state.downgrade(), self.vault.clone());
        cx.spawn(async move |service, cx| {
            let mut copied = Some(begun.await);
            let _ = service.update(cx, |service, cx| {
                if service.there.question() == question
                    && let Some(copied) = copied.take()
                {
                    service.copied(copied, cx);
                }
            });
            // The window is closed, or FerrisPass is locked.
            if let Some(copied) = copied {
                let _ = state.update(cx, |state, cx| say_late(state, &vault, place, &copied, cx));
            }
        })
        .detach();
    }

    fn copied(&mut self, copied: Copied, cx: &mut Context<Self>) {
        match copied {
            // See `look`, which has heard of it before.
            Copied::Tied => {}
            Copied::Not(why) => self.act(cx, |there| there.not_tied(&why)),
            Copied::LockedBefore | Copied::Nothing => self.act(cx, There::given_up),
        }
    }

    /// How far the first sync is, as [`AppState`] says.
    fn look(&mut self, cx: &mut Context<Self>) {
        let page = self.there.page();
        let Some(number) = self.number else {
            return;
        };
        if !matches!(page, Page::Joining | Page::Decide | Page::Late) {
            return;
        }
        let state = self.state.read(cx);
        let is_tied = state.is_tied_to_the_new(number);
        self.was_tied |= is_tied;
        if !self.was_tied {
            return;
        }
        self.typed = None;
        let open = state.open_questions(&self.vault);
        let doing = state.puts_together(number);
        let came = state.brought_by(number);
        let sync = state.first_sync_of(&self.vault);
        let is_as_before = match (sync, page) {
            (FirstSync::Ended | FirstSync::Worked, _) => false,
            _ if open > 0 => page == Page::Decide && self.there.open() == open,
            (FirstSync::Runs, Page::Joining) if is_tied => self.there.doing() == doing,
            (FirstSync::Runs, Page::Late) if is_tied => true,
            (FirstSync::HasNotWorked, page) => page == Page::Late,
            _ => false,
        };
        if is_as_before {
            return;
        }
        self.act(cx, |there| {
            match sync {
                FirstSync::Ended => return there.given_up(),
                FirstSync::Worked => there.synced(came),
                _ if open > 0 => there.asks(open),
                FirstSync::Runs if is_tied => there.goes_on(doing),
                // It has worked, and by now the next one runs.
                FirstSync::Runs => there.synced(came),
                FirstSync::HasNotWorked => there.late(),
            }
            None
        });
    }
}

/// What became of it after the window was closed, if somebody has to know: they have
/// pressed "Sync", and the vault does not.
fn say_late(
    state: &mut AppState,
    vault: &Path,
    place: CloudPlace,
    copied: &Copied,
    cx: &mut Context<AppState>,
) {
    let is_tied_or_cancelled = matches!(
        copied,
        // The vault says so itself.
        Copied::Not(NotCopied::WithoutSignIn { .. }) | Copied::Tied | Copied::Nothing
    );
    if is_tied_or_cancelled || state.has_another_copy(vault) {
        return;
    }
    let says = crate::tr!(
        "vault_settings.connect.not_tied",
        vault = state.name_in_the_list(vault),
        cloud = place.name()
    );
    state.leave_pending_notice(says);
    cx.notify();
}

#[cfg(test)]
mod tests;
