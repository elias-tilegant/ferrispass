//! The pages of signing in again, see [`Again`].
//!
//! The sign-in belongs to an account, and the sync after it to the vault. So
//! the last page looks at the vault and says "up to date" only once it is.

use std::time::SystemTime;

use gpui::SharedString;

use super::{
    Act, Block, Fact, Facts, Leg, Page, Route, Stage, and_it_works, blocked_page, code_page,
    expired_page, try_again,
};
use crate::app::connect::again::{Again, Page as At};
use crate::app::{SyncFailure, SyncQuestion, SyncStage};
use crate::i18n::fmt;
use crate::sync::config::SyncConfig;
use crate::tr;
use crate::ui::vm::panel::display_untrusted;
use crate::ui::vm::settings::vault::{after_a_pause, when};

/// What the window knows beside the steps.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shown {
    /// Something in the vault had not reached the copy when this began.
    pub was_ahead: bool,
    /// Somebody wants the text for the IT.
    pub asks_the_it: bool,
    /// FerrisPass syncs now and then without being asked.
    pub by_itself: bool,
}

pub fn page(again: &Again, facts: &Facts, shown: Shown, now: SystemTime) -> Page {
    let page = page_at(again, facts, shown, now);
    match again.page() {
        At::Done | At::NotSynced => page,
        // The text for the IT is part of the page before it.
        At::Blocked if shown.asks_the_it => page.back(),
        _ => page.cancel(),
    }
}

/// Where the copy is. None if nobody can read how the vault syncs.
fn place(settings: Option<&SyncConfig>) -> Option<SharedString> {
    settings.map(|settings| settings.place().name().into())
}

fn page_at(again: &Again, facts: &Facts, shown: Shown, now: SystemTime) -> Page {
    let settings = again.settings().or(facts.settings.as_ref());
    let account = settings.map(|it| it.account_email.as_str());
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
            let page = cut(settings, tr!("connect.offline.title"))
                .lead(tr!("connect.offline.text"))
                .block(Block::Facts(until_then(account, facts)));
            try_again(page)
        }
        At::Other => other(again, settings, facts),
        At::Blocked => blocked_page(again.refusal(), settings, shown.asks_the_it),
        At::NoAccess => {
            let file = Fact::new(tr!("connect.no_access.file"), facts.name.clone())
                .second(tr!("connect.no_access.ask"));
            cut(settings, tr!("join.no_access.title"))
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
            let page = cut(settings, tr!("connect.failed.title"));
            try_again(page.lead(and_it_works(tr!("connect.failed.sign_in"), facts)))
        }
        At::Done => done(settings, facts, shown),
    }
}

fn cut(settings: Option<&SyncConfig>, title: SharedString) -> Page {
    Page::new(Route::back_to(place(settings), Leg::Interrupted), title).wrong()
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
    if facts.others.is_empty() {
        return page;
    }
    let others = facts.others.iter();
    let others = others.map(|vault| tr!("connect.again.name", vault = vault));
    let names = fmt::names(&others.collect::<Vec<_>>());
    page.block(Block::Small(tr!("connect.again.others", names = names)))
}

/// Which account it takes, and what is where meanwhile. Nothing about that if the
/// changes are not even in the file on this Mac.
fn until_then(account: Option<&str>, facts: &Facts) -> Vec<Fact> {
    let sync = facts.sync.as_ref();
    let says = match sync.map(|sync| (sync.ahead, sync.last)) {
        Some((true, Some(last))) => {
            let when = when(&last, &facts.now);
            tr!("connect.again.safe.ahead_since", when = when)
        }
        Some((true, None)) => tr!("connect.again.safe.ahead"),
        // A locked vault does not say what it has that the copy lacks.
        Some((false, _)) | None => tr!("connect.again.safe.changes"),
    };
    let until_then = Fact::new(tr!("connect.again.until_then"), says);
    let until_then = facts.has_the_last_save.then_some(until_then);
    account_line(account)
        .into_iter()
        .chain(until_then)
        .collect()
}

fn other(again: &Again, settings: Option<&SyncConfig>, facts: &Facts) -> Page {
    let just_now = display_untrusted(again.other().unwrap_or_default());
    let before = settings.map(|it| display_untrusted(&it.account_email));
    let before = before.unwrap_or_default();
    let is_the_same = before.eq_ignore_ascii_case(&just_now);
    let accounts = vec![
        Fact::new(tr!("connect.again.other.before"), before),
        Fact::new(tr!("connect.again.other.just_now"), just_now),
    ];
    cut(settings, tr!("connect.again.other.title"))
        .lead(tr!("connect.again.other.text", vault = facts.name))
        .block(Block::Facts(accounts))
        .block(Block::Small(match is_the_same {
            true => tr!("connect.again.other.same_address"),
            false => tr!("connect.again.other.browser"),
        }))
        .main(Act::NewCode, tr!("join.blocked.sign_in_again"))
}

/// The sign-in is stored. What comes now depends on the vault.
fn done(settings: Option<&SyncConfig>, facts: &Facts, shown: Shown) -> Page {
    if !facts.is_open {
        return Page::new(Stage::Asleep, tr!("connect.again.locked.title"))
            .lead(tr!("connect.again.worked.locked"))
            .main(Act::Unlock, tr!("vault_settings.locked.unlock"))
            .other(Act::Done, tr!("connect.late.later"));
    }
    let signed_in = tr!("join.looking.title");
    let Some(sync) = &facts.sync else {
        // Disconnected since then.
        return Page::new(Stage::Low, signed_in).main(Act::Done, tr!("connect.done.close"));
    };
    let close = |page: Page| page.main(Act::Done, tr!("connect.done.close"));
    // The check is for two files that are the same.
    let not_yet = || {
        Page::new(
            Route::back_to(place(settings), Leg::Plain),
            signed_in.clone(),
        )
    };
    let stopped = |says| {
        let page = Page::new(
            Route::back_to(place(settings), Leg::Interrupted),
            signed_in.clone(),
        );
        page.lead(says).wrong()
    };
    match sync.stage {
        SyncStage::UpToDate => {
            let time = fmt::time(&sync.last.unwrap_or(facts.now));
            let place = place(settings);
            let has_all = shown.was_ahead && !sync.ahead && facts.has_the_last_save;
            let says = match place.clone().filter(|_| has_all) {
                Some(place) => tr!(
                    "connect.again.up_to_date.with_changes",
                    time = time,
                    place = place
                ),
                None => tr!("connect.again.up_to_date.text", time = time),
            };
            let account = settings.map(|it| it.account_email.as_str());
            let account = account_line(account).into_iter().collect();
            let stage = Route::back_to(place, Leg::Connected);
            let page = Page::new(stage, tr!("connect.again.up_to_date.title"));
            close(page.lead(says).block(Block::Facts(account)))
        }
        SyncStage::Connecting | SyncStage::Running => {
            let steps = vec![
                tr!("connect.again.signing_in"),
                tr!("connect.again.syncing"),
            ];
            Page::new(Route::back_to(place(settings), Leg::Runs), signed_in)
                .lead(tr!("connect.again.goes_on"))
                .block(Block::Doing(steps, 1))
        }
        SyncStage::Ready => close(not_yet()),
        SyncStage::Waiting => close(not_yet().lead(tr!(
            "connect.again.worked.waiting",
            then = tr!("save.sync_waits")
        ))),
        // Another try would come too early.
        SyncStage::Failed(SyncFailure::Paused) => {
            let paused = place(settings).map(|it| tr!("vault_settings.sync.paused", place = it));
            let says = paused.into_iter().chain([after_a_pause(shown.by_itself)]);
            close(not_yet().lead(says.collect::<Vec<_>>().join(" ").into()))
        }
        // Another try would only find the same again. The settings of the vault
        // say more about each of them, and what helps.
        SyncStage::Question(SyncQuestion::OtherPassword) => {
            to_the_settings(stopped(tr!("connect.again.worked.other_password")))
        }
        SyncStage::Failed(SyncFailure::FileGone) => {
            to_the_settings(stopped(tr!("connect.again.worked.file_gone")))
        }
        SyncStage::Failed(SyncFailure::NoAccess) => {
            to_the_settings(stopped(tr!("connect.again.worked.no_access")))
        }
        SyncStage::Failed(SyncFailure::MayNotChange) => {
            to_the_settings(stopped(tr!("connect.again.worked.may_not_change")))
        }
        SyncStage::Failed(SyncFailure::NoRoom) => {
            to_the_settings(stopped(tr!("connect.again.worked.no_room")))
        }
        SyncStage::Failed(SyncFailure::CopyUnreadable) => {
            to_the_settings(stopped(tr!("connect.again.worked.copy_unreadable")))
        }
        SyncStage::Failed(SyncFailure::CannotMerge) => {
            to_the_settings(stopped(tr!("connect.again.worked.cannot_merge")))
        }
        SyncStage::Conflict | SyncStage::Question(_) => not_yet()
            .lead(tr!("connect.again.worked.main_window"))
            .main(Act::MainWindow, tr!("connect.again.main_window"))
            .other(Act::Done, tr!("connect.late.later")),
        SyncStage::SignInNeeded => stopped(tr!("connect.again.refused"))
            .main(Act::SignInForIt, tr!("join.blocked.sign_in_again"))
            .other(Act::Done, tr!("connect.late.later")),
        SyncStage::Failed(SyncFailure::Offline) => {
            try_again(stopped(tr!("connect.again.worked.offline")))
                .other(Act::Done, tr!("connect.late.later"))
        }
        SyncStage::Failed(SyncFailure::Other) => {
            try_again(stopped(tr!("connect.again.worked.not_synced")))
                .other(Act::Done, tr!("connect.late.later"))
        }
    }
}

fn to_the_settings(page: Page) -> Page {
    page.main(Act::Settings, tr!("connect.again.settings"))
        .other(Act::Done, tr!("connect.late.later"))
}
