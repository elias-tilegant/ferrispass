//! The pages of signing in again, see [`Again`].
//!
//! The sign-in belongs to an account, and the sync after it to the vault. So
//! the last page looks at the vault and says "up to date" only once it is.

use std::time::SystemTime;

use gpui::SharedString;

use super::{
    Act, Block, Fact, Facts, Leg, Page, Route, Stage, blocked_page, code_page, expired_page,
    try_again,
};
use crate::app::connect::again::{Again, Page as At};
use crate::app::{SyncFailure, SyncQuestion, SyncStage};
use crate::i18n::fmt;
use crate::sync::link::FileLink;
use crate::tr;
use crate::ui::vm::panel::display_untrusted;
use crate::ui::vm::settings::vault::when;

/// What the window knows beside the steps.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shown {
    /// Something in the vault had not reached the copy when this began.
    pub was_ahead: bool,
    /// Somebody wants the text for the IT.
    pub asks_the_it: bool,
}

pub fn page(again: &Again, facts: &Facts, shown: Shown, now: SystemTime) -> Page {
    let page = page_at(again, facts, shown, now);
    match again.page() {
        At::Done | At::NotSynced => page,
        _ => page.cancel(),
    }
}

fn page_at(again: &Again, facts: &Facts, shown: Shown, now: SystemTime) -> Page {
    let account = again.settings().map(|it| it.account_email.as_str());
    match again.page() {
        At::Wait => begins("".into(), account, facts).waits(),
        At::Code => {
            let letters = again.code().map(|code| code.code.clone());
            begins(letters.unwrap_or_default().into(), account, facts)
                .main(Act::ToTheBrowser, tr!("connect.code.copy_and_open"))
        }
        At::Browser => match again.code() {
            Some(code) => code_page(code, true, account, now),
            None => begins("".into(), account, facts).waits(),
        },
        At::Expired => expired_page(),
        At::Offline => {
            let page = cut(facts, tr!("connect.offline.title"))
                .lead(tr!("connect.offline.text"))
                .block(Block::Facts(until_then(account, facts)));
            try_again(page)
        }
        At::Other => other(again, account, facts),
        At::Blocked => {
            let link = again.settings().map(|it| it.remote_url.as_str());
            let kept_by = link.and_then(FileLink::from_pasted);
            let kept_by = kept_by.and_then(|link| link.organization());
            blocked_page(again.refusal(), kept_by.as_deref(), shown.asks_the_it)
        }
        At::NoAccess => {
            let file = Fact::new(tr!("connect.no_access.file"), facts.name.clone())
                .second(tr!("connect.no_access.ask"));
            cut(facts, tr!("connect.no_access.title"))
                .lead(tr!("connect.no_access.vault"))
                .block(Block::Facts(
                    account_line(account).into_iter().chain([file]).collect(),
                ))
                .main(Act::NewCode, tr!("join.blocked.sign_in_again"))
        }
        At::NotSynced => Page::new(Stage::Low, tr!("connect.again.nothing_to_do.title"))
            .lead(tr!("connect.again.nothing_to_do.text", vault = facts.name))
            .main(Act::Done, tr!("connect.done.close")),
        At::Failed => {
            try_again(cut(facts, tr!("connect.failed.title")).lead(tr!("connect.failed.sign_in")))
        }
        At::Done => done(facts, shown),
    }
}

fn cut(facts: &Facts, title: SharedString) -> Page {
    Page::new(Route::back_to(facts.place(), Leg::Interrupted), title).wrong()
}

fn account_line(account: Option<&str>) -> Option<Fact> {
    let account = display_untrusted(account?);
    Some(Fact::new(tr!("connect.again.account"), account))
}

/// The code, or empty keys as long as it is on its way.
fn begins(letters: SharedString, account: Option<&str>, facts: &Facts) -> Page {
    let page = Page::new(Stage::Code(letters), tr!("connect.again.title"))
        .lead(tr!("connect.again.text"))
        .block(Block::Facts(until_then(account, facts)));
    match facts.others.as_slice() {
        [] => page,
        others => page.block(Block::Small(tr!(
            "connect.again.others",
            names = others.join(", ")
        ))),
    }
}

/// Which account it takes, and what is where meanwhile.
fn until_then(account: Option<&str>, facts: &Facts) -> Vec<Fact> {
    let sync = facts.sync.as_ref();
    let says = match sync.map(|sync| (sync.ahead, sync.last)) {
        Some((true, Some(last))) => {
            let when = when(&last, &facts.now);
            tr!("connect.again.ahead_since", when = when)
        }
        Some((true, None)) => tr!("connect.again.ahead"),
        // A locked vault does not say what it has that the copy lacks.
        Some((false, _)) | None => tr!("connect.again.changes"),
    };
    let until_then = Fact::new(tr!("connect.again.until_then"), says);
    account_line(account)
        .into_iter()
        .chain([until_then])
        .collect()
}

fn other(again: &Again, account: Option<&str>, facts: &Facts) -> Page {
    let just_now = display_untrusted(again.other().unwrap_or_default());
    let before = account.map(display_untrusted).unwrap_or_default();
    let is_the_same = before.eq_ignore_ascii_case(&just_now);
    let accounts = vec![
        Fact::new(tr!("connect.again.other.before"), before),
        Fact::new(tr!("connect.again.other.just_now"), just_now),
    ];
    cut(facts, tr!("connect.again.other.title"))
        .lead(tr!("connect.again.other.text", vault = facts.name))
        .block(Block::Facts(accounts))
        .block(Block::Small(match is_the_same {
            true => tr!("connect.again.other.same_address"),
            false => tr!("connect.again.other.browser"),
        }))
        .main(Act::NewCode, tr!("join.blocked.sign_in_again"))
}

/// The sign-in is stored. What comes now depends on the vault.
fn done(facts: &Facts, shown: Shown) -> Page {
    if !facts.is_open {
        return Page::new(Stage::Asleep, tr!("connect.again.locked.title"))
            .lead(tr!("connect.again.locked.text"))
            .main(Act::Unlock, tr!("vault_settings.locked.unlock"))
            .other(Act::Done, tr!("connect.late.later"));
    }
    let signed_in = tr!("connect.again.signed_in");
    let Some(sync) = &facts.sync else {
        // Disconnected since then.
        return Page::new(Stage::Low, signed_in).main(Act::Done, tr!("connect.done.close"));
    };
    let close = |page: Page| page.main(Act::Done, tr!("connect.done.close"));
    let connected = |title| Page::new(Route::back_to(facts.place(), Leg::Connected), title);
    let stopped = |says| {
        let page = Page::new(
            Route::back_to(facts.place(), Leg::Interrupted),
            signed_in.clone(),
        );
        page.lead(says).wrong()
    };
    match sync.stage {
        SyncStage::UpToDate => {
            let time = fmt::time(&sync.last.unwrap_or(facts.now));
            let says = match shown.was_ahead && !sync.ahead {
                true => tr!(
                    "connect.again.up_to_date.with_changes",
                    time = time,
                    place = facts.place()
                ),
                false => tr!("connect.again.up_to_date.text", time = time),
            };
            let account = facts.settings.as_ref().map(|it| it.account_email.as_str());
            let account = account_line(account).into_iter().collect();
            close(
                connected(tr!("connect.again.up_to_date.title"))
                    .lead(says)
                    .block(Block::Facts(account)),
            )
        }
        SyncStage::Connecting | SyncStage::Running => {
            let steps = vec![
                tr!("connect.again.signing_in"),
                tr!("connect.again.syncing"),
            ];
            Page::new(Route::back_to(facts.place(), Leg::Runs), signed_in)
                .lead(tr!("connect.again.goes_on"))
                .block(Block::Doing(steps, 1))
        }
        SyncStage::Ready => close(connected(signed_in)),
        SyncStage::Waiting => close(connected(signed_in).lead(tr!("save.sync_waits"))),
        SyncStage::Conflict | SyncStage::Question(_) if needs_the_main_window(sync.stage) => {
            close(connected(signed_in).lead(tr!("connect.again.main_window")))
        }
        SyncStage::SignInNeeded => stopped(tr!("connect.again.refused"))
            .main(Act::SignInForIt, tr!("join.blocked.sign_in_again"))
            .other(Act::Done, tr!("connect.late.later")),
        SyncStage::Failed(SyncFailure::Offline) => try_again(stopped(tr!("connect.again.offline")))
            .other(Act::Done, tr!("connect.late.later")),
        SyncStage::Failed(_) | SyncStage::Conflict | SyncStage::Question(_) => {
            try_again(stopped(tr!("connect.again.not_synced")))
                .other(Act::Done, tr!("connect.late.later"))
        }
    }
}

/// The settings have the words for a copy with another password.
fn needs_the_main_window(stage: SyncStage) -> bool {
    !matches!(stage, SyncStage::Question(SyncQuestion::OtherPassword))
}
