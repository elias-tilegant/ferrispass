//! Joining a shared vault, wired to Microsoft and to the app. [`Join`]
//! decides which page comes next. This asks its questions in the background,
//! drops late answers, and holds the token of the sign-in.
//!
//! - The browser opens only when somebody presses the button for it, never by
//!   itself.
//! - The token opens files, so it goes with a lock and with the pages.
//! - The end is the lock screen of the copy on this Mac, and [`Joined`].

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gpui::{AppContext as _, Context, Entity, EventEmitter, Subscription};

use super::lock::{self, Locked};
use crate::app::AppState;
use crate::app::start::Folders;
use crate::app::start::join::{Ask, Code, Join};
use crate::app::start::make::free_name;
use crate::app::state::Held;
use crate::sync::auth::{self, AccessToken, DeviceCodeChallenge, PollOutcome};
use crate::sync::config::copy_of_remote_file;
use crate::sync::graph::DriveItemHit;
use crate::sync::shared_vault::{self, Stop};

/// The vault is on this Mac, at this path, and asks for its master password.
pub struct Joined(pub PathBuf);

pub struct JoinService {
    join: Join,
    state: Entity<AppState>,
    /// Of the account that is signed in, and the organization it is for.
    token: Option<(AccessToken, Option<String>)>,
    /// The question behind the file that is on its way.
    fetching: Option<u64>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<Joined> for JoinService {}

impl JoinService {
    pub fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let locks = lock::install(&state, cx);
        Self {
            join: Join::new(),
            token: None,
            fetching: None,
            _subscriptions: [
                cx.subscribe(&locks, |service, _, _: &Locked, cx| {
                    service.act(cx, |join| {
                        *join = Join::new();
                        None
                    });
                }),
                // The pages are closed.
                cx.on_release(|service, cx| {
                    let is_fetching = service.fetching.is_some();
                    service.state.update(cx, |state, cx| {
                        if is_fetching {
                            state.stop_fetching(cx);
                        }
                        state.set_held(Held::SignIn, false, cx);
                    });
                }),
            ],
            state,
        }
    }

    pub fn join(&self) -> &Join {
        &self.join
    }

    /// Everything somebody does on the pages. What it asks for is asked.
    /// True if it asked for something.
    pub fn act(
        &mut self,
        cx: &mut Context<Self>,
        what: impl FnOnce(&mut Join) -> Option<Ask>,
    ) -> bool {
        let ask = what(&mut self.join);
        if self.join.account().is_none() {
            self.token = None;
        }
        // Nobody waits for the file any more.
        if (self.fetching).is_some_and(|question| question != self.join.question()) {
            self.fetching = None;
            self.state.update(cx, |state, cx| state.stop_fetching(cx));
        }
        let asks = ask.is_some();
        if let Some(ask) = ask {
            self.ask(ask, cx);
        }
        let has_token = self.token.is_some();
        self.state.update(cx, |state, cx| {
            state.set_held(Held::SignIn, has_token, cx);
        });
        cx.notify();
        asks
    }

    /// One page back. False where that leads out of here.
    pub fn back(&mut self, cx: &mut Context<Self>) -> bool {
        let mut went = false;
        self.act(cx, |join| {
            went = join.back();
            None
        });
        went
    }

    fn ask(&mut self, ask: Ask, cx: &mut Context<Self>) {
        match ask {
            Ask::Code { tenant } => self.request_code(tenant, cx),
            Ask::Look(link) => self.with_token(cx, move |token| {
                shared_vault::look(&link, &token).map(|file| {
                    move |join: &mut Join| {
                        join.found(file);
                        None
                    }
                })
            }),
            Ask::List => self.with_token(cx, |token| {
                shared_vault::list(&token).map(|list| {
                    move |join: &mut Join| {
                        join.listed(list);
                        None
                    }
                })
            }),
            Ask::Fetch(file) => self.fetch(*file, cx),
        }
    }

    /// Asks Microsoft with the token, and hands the answer on unless it comes
    /// late.
    fn with_token<A>(
        &mut self,
        cx: &mut Context<Self>,
        ask: impl FnOnce(AccessToken) -> Result<A, Stop> + Send + 'static,
    ) where
        A: FnOnce(&mut Join) -> Option<Ask> + Send + 'static,
    {
        let Some((token, _)) = self.token.clone() else {
            self.join.failed(Stop::Other);
            return;
        };
        self.answer_with(cx, move || ask(token));
    }

    fn answer_with<A>(
        &mut self,
        cx: &mut Context<Self>,
        ask: impl FnOnce() -> Result<A, Stop> + Send + 'static,
    ) where
        A: FnOnce(&mut Join) -> Option<Ask> + Send + 'static,
    {
        let question = self.join.question();
        let answer = cx.background_spawn(async move { ask() });
        cx.spawn(async move |service, cx| {
            let answer = answer.await;
            let _ = service.update(cx, |service, cx| {
                if service.join.question() != question {
                    return;
                }
                service.act(cx, |join| match answer {
                    Ok(answer) => answer(join),
                    Err(stop) => {
                        join.failed(stop);
                        None
                    }
                });
            });
        })
        .detach();
    }

    // The sign-in.

    fn request_code(&mut self, tenant: Option<String>, cx: &mut Context<Self>) {
        let question = self.join.question();
        let code = cx.background_spawn(async move { auth::request_device_code(tenant.as_deref()) });
        cx.spawn(async move |service, cx| {
            let code = code.await;
            let _ = service.update(cx, |service, cx| {
                if service.join.question() != question {
                    return;
                }
                service.act(cx, |join| {
                    match &code {
                        Ok(challenge) => join.code_came(Code {
                            code: challenge.user_code.clone(),
                            address: challenge.verification_uri.clone(),
                            valid_until: challenge.expires_at,
                        }),
                        Err(error) => join.failed(error.into()),
                    }
                    None
                });
                if let Ok(challenge) = code {
                    service.wait_for_sign_in(challenge, question, cx);
                }
            });
        })
        .detach();
    }

    fn wait_for_sign_in(
        &mut self,
        challenge: DeviceCodeChallenge,
        question: u64,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |service, cx| {
            let mut pause = challenge.interval;
            loop {
                cx.background_executor().timer(pause).await;
                let is_open =
                    service.read_with(cx, |service, _| service.join.question() == question);
                if !is_open.unwrap_or(false) {
                    return;
                }
                let asked = challenge.clone();
                let came = cx.background_spawn(async move {
                    if SystemTime::now() > asked.expires_at {
                        return Some(Err(Stop::CodeExpired));
                    }
                    match auth::poll_token(&asked) {
                        PollOutcome::Pending => Some(Ok(None)),
                        PollOutcome::SlowDown => None,
                        PollOutcome::Failed(error) => Some(Err(Stop::from(&error))),
                        // Who it is comes with it: the page after this names
                        // the account.
                        PollOutcome::Token(token) => Some(
                            shared_vault::account(&token).map(|account| Some((token, account))),
                        ),
                    }
                });
                let signed_in = match came.await {
                    None => {
                        pause = pause.saturating_mul(2);
                        continue;
                    }
                    Some(Ok(None)) => continue,
                    Some(Ok(Some(signed_in))) => Ok(signed_in),
                    Some(Err(stop)) => Err(stop),
                };
                let tenant = challenge.tenant.clone();
                let _ = service.update(cx, |service, cx| {
                    if service.join.question() != question {
                        return;
                    }
                    match signed_in {
                        Ok((token, account)) => {
                            service.token = Some((token, tenant));
                            service.act(cx, |join| join.signed_in(account));
                        }
                        Err(stop) => {
                            service.act(cx, |join| {
                                join.failed(stop);
                                None
                            });
                        }
                    }
                });
                return;
            }
        })
        .detach();
    }

    // The file.

    fn fetch(&mut self, file: DriveItemHit, cx: &mut Context<Self>) {
        // Joined before. A second copy would only be one more to look after.
        if let Some(copy) = copy_of_remote_file(&file.drive_id, &file.item_id) {
            self.state
                .update(cx, |state, cx| state.request_password(copy.clone(), cx));
            self.joined(copy, cx);
            return;
        }
        let Some((token, tenant)) = self.token.clone() else {
            self.join.failed(Stop::Other);
            return;
        };
        let copies = Folders::here().on_this_mac();
        // The download fails without it, and says so.
        let _ = std::fs::create_dir_all(&copies);
        let copy = free_name(&copies, Path::new(&file.name));
        let question = self.join.question();
        self.fetching = Some(question);
        let fetched = self.state.update(cx, |state, cx| {
            state.fetch_shared_vault(file, token, tenant, copy.clone(), cx)
        });
        cx.spawn(async move |service, cx| {
            let stopped = fetched.await;
            let _ = service.update(cx, |service, cx| {
                if service.fetching != Some(question) {
                    return;
                }
                service.fetching = None;
                match stopped {
                    None => service.joined(copy, cx),
                    Some(stop) => {
                        service
                            .state
                            .update(cx, |state, cx| state.stop_fetching(cx));
                        service.act(cx, |join| {
                            join.failed(stop);
                            None
                        });
                    }
                }
            });
        })
        .detach();
    }

    fn joined(&mut self, copy: PathBuf, cx: &mut Context<Self>) {
        self.join.fetched();
        cx.emit(Joined(copy));
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
