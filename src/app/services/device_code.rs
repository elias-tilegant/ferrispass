//! Signing in to Microsoft with a code: FerrisPass gets one, somebody types it
//! in the browser, and FerrisPass asks until that is done or the code runs out.
//!
//! The browser opens only when somebody presses the button for it, never by
//! itself.

use std::time::{Duration, SystemTime};

use gpui::{AppContext as _, Context};

use crate::app::start::join::Code;
use crate::sync::auth::{self, AccessToken, DeviceCodeChallenge, PollOutcome};
use crate::sync::shared_vault::{self, Account, Stop};

/// What comes of a sign-in, in this order. The last two end it.
pub(super) enum Step {
    Code(Code),
    SignedIn {
        token: AccessToken,
        /// The page after this names the account.
        account: Account,
        /// The organization it is for. Not the one that was asked for if Microsoft
        /// does not know that.
        tenant: Option<String>,
    },
    Failed(Stop),
}

/// Asks for a code for the organization `tenant`, or for any account, and waits
/// for the sign-in. `came` hears each step, as long as the service is there and
/// `is_awaited` says yes.
pub(super) fn sign_in<S: 'static>(
    tenant: Option<String>,
    is_awaited: impl Fn(&S) -> bool + 'static,
    came: impl Fn(&mut S, Step, &mut Context<S>) + 'static,
    cx: &mut Context<S>,
) {
    let code = cx.background_spawn(async move { auth::request_device_code(tenant.as_deref()) });
    cx.spawn(async move |service, cx| {
        let hear = |step, cx: &mut gpui::AsyncApp| {
            let heard = service.update(cx, |service, cx| {
                let is_awaited = is_awaited(service);
                if is_awaited {
                    came(service, step, cx);
                }
                is_awaited
            });
            heard.unwrap_or(false)
        };
        let challenge = match code.await {
            Ok(challenge) => challenge,
            Err(error) => {
                hear(Step::Failed((&error).into()), cx);
                return;
            }
        };
        let code = Code {
            code: challenge.user_code.clone(),
            address: challenge.verification_uri.clone(),
            valid_until: challenge.expires_at,
        };
        if !hear(Step::Code(code), cx) {
            return;
        }
        let mut pause = challenge.interval;
        let valid = challenge.expires_at.duration_since(SystemTime::now());
        let end = cx.background_executor().now() + valid.unwrap_or_default();
        loop {
            // At the end of the code is the last time to ask.
            let left = end.saturating_duration_since(cx.background_executor().now());
            cx.background_executor().timer(pause.min(left)).await;
            let is_over = cx.background_executor().now() >= end;
            if !service
                .read_with(cx, |service, _| is_awaited(service))
                .unwrap_or(false)
            {
                return;
            }
            let asked = challenge.clone();
            let step = match cx.background_spawn(async move { ask(&asked) }).await {
                Answer::Ends(step) => step,
                _ if is_over => Step::Failed(Stop::CodeExpired),
                Answer::NotYet => continue,
                Answer::TooOften => {
                    // By five seconds each time, says RFC 8628.
                    pause += Duration::from_secs(5);
                    continue;
                }
            };
            hear(step, cx);
            return;
        }
    })
    .detach();
}

enum Answer {
    NotYet,
    TooOften,
    Ends(Step),
}

fn ask(challenge: &DeviceCodeChallenge) -> Answer {
    if SystemTime::now() > challenge.expires_at {
        return Answer::Ends(Step::Failed(Stop::CodeExpired));
    }
    match auth::poll_token(challenge) {
        PollOutcome::Pending => Answer::NotYet,
        PollOutcome::SlowDown => Answer::TooOften,
        PollOutcome::Failed(error) => Answer::Ends(Step::Failed((&error).into())),
        PollOutcome::Token(token) => Answer::Ends(match shared_vault::account(&token) {
            Ok(account) => Step::SignedIn {
                token,
                account,
                tenant: challenge.tenant.clone(),
            },
            Err(stop) => Step::Failed(stop),
        }),
    }
}
