//! Joining a shared vault, wired to Microsoft and to the app. [`Join`]
//! decides which page comes next. This asks its questions in the background,
//! drops late answers, and holds the token of the sign-in.
//!
//! - The browser opens only when somebody presses the button for it, never by
//!   itself.
//! - The token opens files, so it goes with a lock and with the pages. So does
//!   a sign-in that somebody is still in the browser for.
//! - The end is [`Joined`]. In a first start the lock screen of the copy on
//!   this Mac is there by then. For one more vault the main window does not
//!   hear of any of this, and what is under way there goes on.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use gpui::{App, AppContext as _, ClipboardItem, Context, Entity, EventEmitter, Subscription};

use super::first_start::holds_an_entry;
use super::lock::{self, LockWaits, Locked};
use crate::app::AppState;
use crate::app::start::Folders;
use crate::app::start::join::{Ask, Code, Join};
use crate::app::start::purpose::Purpose;
use crate::app::state::{Fetched, Fetching, Held};
use crate::sync::auth::{self, AccessToken, DeviceCodeChallenge, PollOutcome};
use crate::sync::config::copies_of_remote_file;
use crate::sync::graph::DriveItemHit;
use crate::sync::shared_vault::{self, Stop};

/// The vault is on this Mac and asks for its master password.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Joined {
    pub copy: PathBuf,
    /// It was joined before, and only had to be found.
    pub was_here: bool,
}

pub struct JoinService {
    join: Join,
    purpose: Purpose,
    state: Entity<AppState>,
    /// Of the account that is signed in, and the organization it is for.
    token: Option<(AccessToken, Option<String>)>,
    /// The question behind the file that is on its way, and that way if it is
    /// beside the main window.
    fetching: Option<(u64, Option<Fetching>)>,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<Joined> for JoinService {}

impl JoinService {
    pub fn new(state: Entity<AppState>, purpose: Purpose, cx: &mut Context<Self>) -> Self {
        let locks = lock::install(&state, cx);
        Self {
            join: Join::new(),
            purpose,
            token: None,
            fetching: None,
            _subscriptions: [
                cx.subscribe(&locks, |service, _, _: &Locked, cx| service.locked(cx)),
                // The main window asks about an entry first. The sign-in does
                // not wait for the answer.
                cx.subscribe(&locks, |service, _, _: &LockWaits, cx| service.locked(cx)),
                // The pages are closed.
                cx.on_release(|service, cx| {
                    service.stop_fetching(cx);
                    service.state.update(cx, |state, cx| {
                        state.set_held(Held::SignIn, false, cx);
                    });
                }),
            ],
            state,
        }
    }

    fn locked(&mut self, cx: &mut Context<Self>) {
        self.act(cx, |join| {
            join.forget();
            None
        });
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
        let question = self.join.question();
        if (self.fetching.as_ref()).is_some_and(|(fetching, _)| *fetching != question) {
            self.stop_fetching(cx);
        }
        let asks = ask.is_some();
        if let Some(ask) = ask {
            self.ask(ask, cx);
        }
        let is_held = self.token.is_some() || self.join.is_waiting();
        self.state.update(cx, |state, cx| {
            state.set_held(Held::SignIn, is_held, cx);
        });
        cx.notify();
        asks
    }

    fn stop_fetching(&mut self, cx: &mut App) {
        if let Some((_, beside)) = self.fetching.take()
            && beside.is_none()
        {
            self.state.update(cx, |state, cx| state.stop_fetching(cx));
        }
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
            let valid = challenge.expires_at.duration_since(SystemTime::now());
            let end = cx.background_executor().now() + valid.unwrap_or_default();
            loop {
                // At the end of the code is the last time to ask.
                let left = end.saturating_duration_since(cx.background_executor().now());
                cx.background_executor().timer(pause.min(left)).await;
                let is_over = cx.background_executor().now() >= end;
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
                    Some(Ok(Some(signed_in))) => Ok(signed_in),
                    Some(Err(stop)) => Err(stop),
                    _ if is_over => Err(Stop::CodeExpired),
                    Some(Ok(None)) => continue,
                    None => {
                        // By five seconds each time, says RFC 8628.
                        pause += Duration::from_secs(5);
                        continue;
                    }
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

    /// Whether the main window asks about an entry first. The page is as it
    /// was before then, and `file` is taken again once there is an answer,
    /// unless somebody has gone on here.
    fn waits_for_an_entry(&mut self, file: &DriveItemHit, cx: &mut Context<Self>) -> bool {
        // The number the next question gets, see `fetch_is_over`.
        let question = self.join.question() + 1;
        let (service, file) = (cx.weak_entity(), file.clone());
        let again = move |cx: &mut App| {
            let _ = service.update(cx, |service, cx| {
                if service.join.question() == question {
                    service.act(cx, |join| join.take_again(&file));
                }
            });
        };
        let waits = holds_an_entry(again, cx);
        if waits {
            self.act(cx, |join| {
                join.fetch_is_over();
                None
            });
        }
        waits
    }

    fn fetch(&mut self, file: DriveItemHit, cx: &mut Context<Self>) {
        // One more vault changes nothing in the main window.
        if !self.purpose.is_another() && self.waits_for_an_entry(&file, cx) {
            return;
        }
        // Joined before. A second copy would only be one more to look after.
        let places = self.state.read(cx).places();
        let before = copies_of_remote_file(&file.drive_id, &file.item_id);
        if let Some(copy) = places.copy_among(&before) {
            if !self.purpose.is_another() {
                self.state
                    .update(cx, |state, cx| state.request_password(copy.clone(), cx));
            }
            self.joined(copy, true, cx);
            return;
        }
        let Some((token, tenant)) = self.token.clone() else {
            self.join.failed(Stop::Other);
            return;
        };
        let copies = Folders::here().on_this_mac();
        // The download fails without it, and says so.
        let _ = std::fs::create_dir_all(&copies);
        let copy = places.place_to_fetch(&before, &copies, Path::new(&file.name));
        let question = self.join.question();
        let is_another = self.purpose.is_another();
        let (beside, fetched) = self.state.update(cx, |state, cx| {
            let (file, copy) = (file.clone(), copy.clone());
            if is_another {
                let (fetching, fetched) = state.fetch_beside(file, token, tenant, copy, cx);
                (Some(fetching), fetched)
            } else {
                let fetched = state.fetch_shared_vault(file, token, tenant, copy, cx);
                (None, fetched)
            }
        });
        self.fetching = Some((question, beside));
        cx.spawn(async move |service, cx| {
            let fetched = fetched.await;
            let _ = service.update(cx, |service, cx| {
                if (service.fetching.as_ref()).is_none_or(|(asked, _)| *asked != question) {
                    return;
                }
                service.fetching = None;
                match fetched {
                    Fetched::Here => service.joined(copy, false, cx),
                    Fetched::Beside => {
                        // What the main window was told about the entry counts,
                        // unless somebody has written on since then.
                        if service.waits_for_an_entry(&file, cx) {
                            return;
                        }
                        service
                            .state
                            .update(cx, |state, cx| state.request_password(copy.clone(), cx));
                        service.joined(copy, false, cx);
                    }
                    Fetched::Dropped => {
                        service.act(cx, |join| {
                            join.fetch_is_over();
                            None
                        });
                    }
                    Fetched::Failed(stop) => {
                        if !is_another {
                            service
                                .state
                                .update(cx, |state, cx| state.stop_fetching(cx));
                        }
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

    fn joined(&mut self, copy: PathBuf, was_here: bool, cx: &mut Context<Self>) {
        self.join.fetch_is_over();
        cx.emit(Joined { copy, was_here });
        cx.notify();
    }
}

/// Copies the code for Microsoft's page, or the text for an IT. Neither is a
/// secret, so it stays on the clipboard like anything else.
pub(crate) fn copy(text: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

#[cfg(test)]
pub(crate) mod tests;
