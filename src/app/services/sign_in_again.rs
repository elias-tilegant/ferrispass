//! Signing in again for a vault that syncs with Microsoft, wired to Microsoft
//! and to the app. [`Again`] decides which page comes next.
//!
//! - It belongs to a window and goes with it, except for one thing: once
//!   somebody has signed in, that is stored and used, window or not.
//! - A lock changes nothing here. Nothing of the vault is needed, the token is
//!   in memory only until the keychain has it, and whoever is in the browser
//!   while the Mac locks does not have to begin again. The vault finds the
//!   sign-in when it is unlocked.

use std::path::PathBuf;

use gpui::{AppContext as _, Context, Entity};

use super::device_code::{self, Step};
use crate::app::AppState;
use crate::app::connect::again::Again;
use crate::sync::auth::AccessToken;
use crate::sync::config::{self, SyncConfig};
use crate::sync::lock;
use crate::sync::{service, sign_in};

pub struct SignInAgain {
    again: Again,
    state: Entity<AppState>,
}

impl SignInAgain {
    /// Asks for a code at once.
    pub fn new(state: Entity<AppState>, vault: PathBuf, cx: &mut Context<Self>) -> Self {
        let mut service = Self {
            again: Again::new(vault),
            state,
        };
        service.look(cx);
        service
    }

    /// Any page, for the tests of how it looks.
    #[cfg(test)]
    pub(crate) fn show_for_test(&mut self, again: Again, cx: &mut Context<Self>) {
        self.again = again;
        cx.notify();
    }

    pub fn again(&self) -> &Again {
        &self.again
    }

    /// Everything somebody does on the pages. If it takes a new code, that is
    /// asked for.
    pub fn act(&mut self, cx: &mut Context<Self>, what: impl FnOnce(&mut Again) -> bool) {
        if what(&mut self.again) {
            self.look(cx);
        }
        cx.notify();
    }

    /// The settings of the vault as they are now, and then a code.
    fn look(&mut self, cx: &mut Context<Self>) {
        let question = self.again.question();
        let vault = self.again.vault().to_owned();
        let looked = cx.background_spawn(async move {
            let settings = lock::retrying(|| config::load(&vault), config::ConfigError::is_busy)?;
            let others = settings.as_ref().map(config::others_of_the_account);
            Ok::<_, config::ConfigError>((settings, others.unwrap_or_default()))
        });
        cx.spawn(async move |service, cx| {
            let looked = looked.await;
            let _ = service.update(cx, |service, cx| {
                if service.again.question() != question {
                    return;
                }
                match looked {
                    Ok((settings, others)) => {
                        if service.again.found(settings.clone(), others)
                            && let Some(settings) = settings
                        {
                            service.sign_in(settings, cx);
                        }
                        cx.notify();
                    }
                    Err(why) => service.act(cx, |again| again.not_stored(&why.into())),
                }
            });
        })
        .detach();
    }

    fn sign_in(&mut self, settings: SyncConfig, cx: &mut Context<Self>) {
        let question = self.again.question();
        let is_awaited = move |service: &Self| service.again.question() == question;
        // Somebody who was invited to an organization signs in there.
        let tenant = sign_in::where_to_sign_in(&settings);
        let came = move |service: &mut Self, step, cx: &mut Context<Self>| match step {
            Step::Code(code) => service.act(cx, |again| {
                again.code_came(code);
                false
            }),
            Step::SignedIn { token, tenant, .. } => {
                let settings = SyncConfig {
                    tenant,
                    ..settings.clone()
                };
                service.store(settings, token, cx);
            }
            Step::Failed(stop) => service.act(cx, |again| again.failed(stop)),
        };
        device_code::sign_in(tenant, is_awaited, came, cx);
    }

    fn store(&mut self, settings: SyncConfig, token: AccessToken, cx: &mut Context<Self>) {
        let question = self.again.question();
        let state = self.state.clone();
        let stored = cx.background_spawn(async move { service::sign_in_again(settings, token) });
        cx.spawn(async move |service, cx| {
            let failed = match stored.await {
                Ok((settings, token)) => {
                    state.update(cx, |state, cx| state.signed_in_again(settings, token, cx));
                    None
                }
                Err(why) => Some(why),
            };
            let _ = service.update(cx, |service, cx| {
                service.act(cx, |again| match failed {
                    // That is so, whatever somebody has pressed meanwhile.
                    None => {
                        again.stored();
                        false
                    }
                    Some(why) => again.question() == question && again.not_stored(&why),
                });
            });
        })
        .detach();
    }
}

#[cfg(test)]
pub(crate) mod tests;
