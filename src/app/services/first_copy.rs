//! The first copy of a vault in iCloud Drive or OneDrive, wired to both and to
//! the app. [`FirstCopy`] decides which page comes next. This does what it asks
//! for, drops late answers, and holds the token of the sign-in.
//!
//! - [`AppState`] knows how far the copy is and whether somebody still wants it,
//!   and starts the first sync. This looks at it and turns the page.
//! - Closing the window is "Cancel", see [`CopyService::cancel`]. A copy in
//!   iCloud Drive goes again then. One that is on its way to OneDrive gets there.
//! - A lock ends the pages and the sign-in, and is no "Cancel": a copy that is
//!   being made stays, and the vault finds it when it is unlocked.
//! - What goes wrong after that is said in a notice.

use std::path::{Path, PathBuf};

use gpui::{AppContext as _, Context, Entity, Subscription};

use super::device_code::{self, Step};
use super::lock::{self, LockWaits, Locked};
use crate::app::AppState;
use crate::app::connect::copy::{Ask, Cloud, FirstCopy, Page};
use crate::app::start::places::Places;
use crate::app::start::{Folders, Place};
use crate::app::state::{Copied, CopyNumber, FileAt, FirstSync, Made, about_the_copy, where_it_is};
use crate::sync::auth::{AccessToken, AuthError};
use crate::sync::graph::new_file::NotMade;
use crate::sync::service::{NotCopied, ServiceError};
use crate::sync::shared_vault::Account;
use crate::sync::{icloud, service, shared_vault};

pub struct CopyService {
    copy: FirstCopy,
    state: Entity<AppState>,
    /// Who is signed in. The vault is open as long as this is here, so the clock of
    /// the lock runs.
    signed_in: Option<(AccessToken, Account)>,
    /// The copy this has asked for last.
    number: Option<CopyNumber>,
    _subscriptions: [Subscription; 3],
}

impl CopyService {
    pub fn new(state: Entity<AppState>, vault: PathBuf, cx: &mut Context<Self>) -> Self {
        let locks = lock::install(&state, cx);
        Self {
            copy: FirstCopy::new(vault),
            signed_in: None,
            number: None,
            _subscriptions: [
                cx.subscribe(&locks, |service, _, _: &Locked, cx| service.forget(cx)),
                cx.subscribe(&locks, |service, _, _: &LockWaits, cx| service.forget(cx)),
                cx.observe(&state, |service, _, cx| service.look(cx)),
            ],
            state,
        }
    }

    /// Any page, for the tests of how it looks.
    #[cfg(test)]
    pub(crate) fn show_for_test(&mut self, copy: FirstCopy, cx: &mut Context<Self>) {
        self.signed_in = copy.account().map(|address| {
            let account = Account {
                address: address.to_owned(),
                is_guest: false,
                one_drive: None,
            };
            (AccessToken::provider_placeholder(), account)
        });
        self.copy = copy;
        cx.notify();
    }

    pub fn copy(&self) -> &FirstCopy {
        &self.copy
    }

    /// Everything somebody does on the pages. What it asks for is done.
    pub fn act(
        &mut self,
        cx: &mut Context<Self>,
        what: impl FnOnce(&mut FirstCopy) -> Option<Ask>,
    ) {
        let ask = what(&mut self.copy);
        if self.copy.account().is_none() {
            self.signed_in = None;
        }
        match ask {
            Some(Ask::Known) => self.look_for_an_account(cx),
            Some(Ask::Code) => self.sign_in(cx),
            Some(Ask::Make) => self.make(cx),
            Some(Ask::Sync) => {
                let vault = self.copy.vault().to_path_buf();
                self.state
                    .update(cx, |state, cx| state.sync_now_for_path(&vault, cx));
            }
            None => {}
        }
        cx.notify();
    }

    /// iCloud Drive. Also when FerrisPass comes to the front on
    /// [`Page::ICloudOff`]: somebody can have switched it on.
    pub fn icloud(&mut self, cx: &mut Context<Self>) {
        let folder = Folders::here().folder(&Place::ICloudDrive);
        self.act(cx, |copy| {
            copy.icloud(folder);
            None
        });
    }

    /// Somebody chose another folder in a dialog. `file` is what it returned.
    pub fn elsewhere(&mut self, file: &Path, cx: &mut Context<Self>) {
        let is_in_icloud = file.parent().is_some_and(icloud::is_icloud_item);
        self.act(cx, |copy| {
            copy.elsewhere(file, is_in_icloud);
            None
        });
    }

    // The file that has the name, on [`Page::Taken`].

    /// Where it is, for a look whether it is this vault.
    pub(crate) fn file_there(&self) -> Option<FileAt> {
        if self.copy.page() != Page::Taken {
            return None;
        }
        let name = self.copy.name();
        Some(match self.copy.cloud() {
            Cloud::ICloudDrive => FileAt::ICloudDrive(self.copy.folder()?.join(name)),
            Cloud::OneDrive => FileAt::OwnOneDrive {
                name: name.to_owned(),
                token: self.signed_in.as_ref()?.0.clone(),
            },
        })
    }

    /// Nobody could look at it, because the sign-in has run out.
    pub fn sign_in_has_run_out(&mut self, cx: &mut Context<Self>) {
        let ran_out = ServiceError::from(AuthError::InvalidGrant(None));
        self.not_made(&NotCopied::Before(ran_out), cx);
    }

    /// The account and its sign-in, for whoever looks for a file with it.
    pub fn signed_in_as(&self) -> Option<(AccessToken, Account)> {
        self.signed_in.clone()
    }

    /// "Cancel", and closing the window.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        let is_under_way = matches!(self.copy.page(), Page::Making | Page::Syncing);
        if is_under_way
            && self.copy.can_cancel()
            && let Some(number) = self.number
        {
            self.state
                .update(cx, |state, cx| state.cancel_the_copy(number, cx));
        }
        self.forget(cx);
    }

    fn forget(&mut self, cx: &mut Context<Self>) {
        self.act(cx, |copy| {
            copy.forget();
            None
        });
    }

    // The sign-in.

    fn look_for_an_account(&mut self, cx: &mut Context<Self>) {
        let question = self.copy.question();
        let known = cx.background_spawn(async move { shared_vault::known_account() });
        cx.spawn(async move |service, cx| {
            let known = known.await;
            let _ = service.update(cx, |service, cx| {
                if service.copy.question() != question {
                    return;
                }
                match known {
                    Some((token, account)) => service.signed_in(token, account, cx),
                    None => service.act(cx, |copy| {
                        copy.nobody_is_known();
                        None
                    }),
                }
            });
        })
        .detach();
    }

    fn sign_in(&mut self, cx: &mut Context<Self>) {
        let question = self.copy.question();
        let is_awaited = move |service: &Self| service.copy.question() == question;
        let came = |service: &mut Self, step, cx: &mut Context<Self>| match step {
            Step::Code(code) => service.act(cx, |copy| {
                copy.code_came(code);
                None
            }),
            Step::SignedIn { token, account, .. } => {
                service.signed_in(token, account, cx);
            }
            Step::Failed(stop) => service.act(cx, |copy| copy.not_signed_in(stop)),
        };
        // The copy goes into somebody's own OneDrive, so they sign in at home.
        device_code::sign_in(None, is_awaited, came, cx);
    }

    fn signed_in(&mut self, token: AccessToken, account: Account, cx: &mut Context<Self>) {
        let address = account.address.clone();
        self.signed_in = Some((token, account));
        self.act(cx, |copy| {
            copy.signed_in(address);
            None
        });
    }

    // The copy.

    fn make(&mut self, cx: &mut Context<Self>) {
        let vault = self.copy.vault().to_path_buf();
        let name = self.copy.name().to_owned();
        let begun = match (self.copy.cloud(), self.copy.folder(), &self.signed_in) {
            (Cloud::ICloudDrive, Some(folder), _) => {
                let there = folder.join(name);
                self.state.update(cx, |state, cx| {
                    let open = state.open_files();
                    let make = move |vault: &Path, bytes: &_| {
                        // Also the place of a copy that is only gone for now.
                        // Asked here, once the one before this has gone again.
                        if Places::beside(&open).is_free(&there).is_err() {
                            return Err(NotMade::NameIsTaken.into());
                        }
                        let (settings, new_folder) =
                            service::publish_icloud_binding(vault, &there, bytes)?;
                        Ok(Made {
                            settings,
                            token: AccessToken::provider_placeholder(),
                            new_folder,
                        })
                    };
                    state.copy_to_a_cloud(&vault, make, cx)
                })
            }
            (Cloud::OneDrive, _, Some((token, _))) => {
                let token = token.clone();
                self.state.update(cx, |state, cx| {
                    let make = move |vault: &Path, bytes: &_| {
                        let token = service::good_for_a_copy(token, None)?;
                        let settings = service::copy_to_onedrive(vault, &name, bytes, &token)?;
                        Ok(Made {
                            settings,
                            token,
                            new_folder: None,
                        })
                    };
                    state.copy_to_a_cloud(&vault, make, cx)
                })
            }
            _ => None,
        };
        let Some((number, begun)) = begun else {
            self.copy.not_begun();
            return;
        };
        self.number = Some(number);
        let question = self.copy.question();
        let cloud = self.copy.cloud();
        let state = self.state.downgrade();
        cx.spawn(async move |service, cx| {
            let mut copied = Some(begun.await);
            let _ = service.update(cx, |service, cx| {
                if service.copy.question() == question
                    && let Some(copied) = copied.take()
                {
                    service.copied(copied, cx);
                }
            });
            // The window is closed.
            if let Some(copied) = copied {
                let _ = state.update(cx, |state, cx| say_late(state, &vault, cloud, copied, cx));
            }
        })
        .detach();
    }

    fn copied(&mut self, copied: Copied, cx: &mut Context<Self>) {
        match copied {
            // See `look`, which has heard of it before.
            Copied::Tied => {}
            Copied::Not(why) => self.not_made(&why, cx),
            Copied::LockedBefore | Copied::Nothing => self.act(cx, |copy| {
                copy.given_up();
                None
            }),
        }
    }

    fn not_made(&mut self, why: &NotCopied, cx: &mut Context<Self>) {
        let free = self.free_name(cx);
        self.act(cx, |copy| {
            copy.not_made(why, free);
            None
        });
    }

    /// In iCloud Drive, where FerrisPass can look.
    fn free_name(&self, cx: &Context<Self>) -> Option<String> {
        if self.copy.cloud() != Cloud::ICloudDrive {
            return None;
        }
        let places = self.state.read(cx).places();
        let free = places.free_name(self.copy.folder()?, Path::new(self.copy.first_name()));
        Some(free.file_name()?.to_string_lossy().into_owned())
    }

    /// How far the copy is, as [`AppState`] says. The check comes after the first
    /// sync, and not before it.
    fn look(&mut self, cx: &mut Context<Self>) {
        let is_tied = |number| (self.state.read(cx)).is_tied_to_the_new(number);
        let is_tied = self.number.is_some_and(is_tied);
        if self.copy.page() == Page::Making && is_tied {
            self.act(cx, |copy| {
                copy.made();
                None
            });
        }
        let page = self.copy.page();
        if !matches!(page, Page::Syncing | Page::Late) {
            return;
        }
        let is_in_use = |number| self.state.read(cx).is_in_use(number);
        let could_cancel = page == Page::Syncing && self.copy.can_cancel();
        if could_cancel && self.number.is_some_and(is_in_use) {
            self.act(cx, |copy| {
                copy.in_use();
                None
            });
        }
        let sync = match self.state.read(cx).first_sync_of(self.copy.vault()) {
            FirstSync::Runs if is_tied => return,
            FirstSync::HasNotWorked if page == Page::Late => return,
            // It has worked, and by now the next one runs.
            FirstSync::Runs => FirstSync::Worked,
            sync => sync,
        };
        self.act(cx, |copy| {
            match sync {
                FirstSync::Ended => copy.given_up(),
                sync => copy.synced(sync == FirstSync::Worked),
            }
            None
        });
    }
}

/// What became of the copy of `vault` after its window was closed, if somebody
/// has to know.
fn say_late(
    state: &mut AppState,
    vault: &Path,
    cloud: Cloud,
    copied: Copied,
    cx: &mut Context<AppState>,
) {
    let name = state.name_in_the_list(vault);
    let cloud = match cloud {
        Cloud::ICloudDrive => "iCloud Drive",
        Cloud::OneDrive => "OneDrive",
    };
    let says = match copied {
        Copied::Not(NotCopied::CopyStays { place, .. }) => {
            let lies = where_it_is(&place);
            let says = crate::tr!("vault_settings.connect.left", vault = name, place = lies);
            state.leave_notice(says, about_the_copy(&place));
            cx.notify();
            return;
        }
        Copied::Not(NotCopied::NotMade(NotMade::NobodyKnows)) => crate::tr!(
            "vault_settings.connect.maybe_there",
            vault = name,
            cloud = cloud
        ),
        // The vault says so itself.
        Copied::Not(NotCopied::WithoutSignIn { .. }) | Copied::Tied | Copied::Nothing => return,
        _ if state.has_another_copy(vault) => return,
        Copied::Not(_) => crate::tr!(
            "vault_settings.connect.no_copy",
            vault = name,
            cloud = cloud
        ),
        Copied::LockedBefore => {
            state.say_that_a_lock_came_first(vault, cloud);
            cx.notify();
            return;
        }
    };
    state.leave_pending_notice(says);
    cx.notify();
}

#[cfg(test)]
pub(crate) mod tests;
