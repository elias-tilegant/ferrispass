//! The pages about a file that is in the cloud already, see [`There`].
//!
//! - A page says that nothing has changed as long as that is so, and "Cancel"
//!   stands there only until something is written.
//! - The one that offers to put both together says before what becomes of them.

use std::path::Path;

use chrono::{DateTime, Local};
use gpui::SharedString;

use super::{
    Act, Block, Fact, Facts, ICLOUD, Leg, Needs, ONEDRIVE, Page, Route, Stage, Way, try_again,
};
use crate::app::connect::copy::Cloud;
use crate::app::connect::there::{Check, NotThis, Page as At, Sides, There};
use crate::app::{PutTogether, SyncFailure, SyncQuestion, SyncStage, Version};
use crate::i18n::fmt;
use crate::sync::config::CloudPlace;
use crate::sync::shared_vault::Stop;
use crate::ui::vm::join;
use crate::ui::vm::panel::display_untrusted;
use crate::ui::vm::settings::vault::{after_a_pause, when};
use crate::{tp, tr};

/// What the window knows beside the steps.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    /// The name a second copy would have.
    pub second: String,
    /// The folder somebody has just chosen for it is not in iCloud Drive.
    pub is_outside: bool,
    /// Something stands in the field for the password.
    pub is_typed: bool,
    /// Where the file is, if somebody has pointed to it.
    pub place: Option<SharedString>,
    /// That is a site of SharePoint, which is reached the way a OneDrive is.
    pub is_on_a_site: bool,
    /// What the vault is called that the file belongs to.
    pub belongs_to: Option<SharedString>,
    /// FerrisPass syncs now and then without being asked.
    pub by_itself: bool,
}

/// `synced_at` is when the first sync has worked.
pub fn page(
    there: &There,
    facts: &Facts,
    shown: &Shown,
    synced_at: Option<DateTime<Local>>,
) -> Page {
    let page = page_at(there, facts, shown, synced_at);
    match there.page() {
        At::Joining if there.can_cancel() => page.cancel(),
        // It ends the wait and nothing else.
        At::DoesNotOpen if there.check() == Check::Runs => page.cancel(),
        at if at.is_tied() => page,
        _ => page.back(),
    }
}

fn page_at(
    there: &There,
    facts: &Facts,
    shown: &Shown,
    synced_at: Option<DateTime<Local>>,
) -> Page {
    match there.page() {
        At::Looking | At::SignedOut => looking(there, shown),
        At::Same => same(there, facts, shown),
        At::DoesNotOpen => closed(there, facts, shown),
        At::NotThis => not_this(there, facts, shown),
        At::Stopped => stopped(there, shown),
        At::Joining => joining(there, shown),
        At::Decide => decide(there, shown),
        At::Done => done(there, facts, shown, synced_at),
        At::Late => late(there, facts, shown),
        At::NotSignedIn => not_signed_in(there, shown),
    }
}

fn place(there: &There, shown: &Shown) -> &'static str {
    match there.cloud() {
        Cloud::ICloudDrive => ICLOUD,
        Cloud::OneDrive if shown.is_on_a_site => CloudPlace::SharePoint.name(),
        Cloud::OneDrive => ONEDRIVE,
    }
}

fn file(there: &There) -> SharedString {
    display_untrusted(there.name())
}

fn stage(there: &There, shown: &Shown, first: Leg) -> Stage {
    Route::to(place(there, shown), true, first, Leg::Open)
}

fn cut(there: &There, shown: &Shown, title: SharedString) -> Page {
    Page::new(stage(there, shown, Leg::Interrupted), title).wrong()
}

/// The file somebody has pointed to, and where it is.
fn the_file(there: &There, shown: &Shown) -> Fact {
    let fact = Fact::file(tr!("connect.there"), there.name());
    match &shown.place {
        Some(place) => fact.second(place.clone()),
        None => fact.second(place(there, shown).into()),
    }
}

// The look.

fn looking(there: &There, shown: &Shown) -> Page {
    let name = file(there);
    let (title, text) = match there.is_chosen() {
        true => (
            tr!("connect.already.look.chosen.title"),
            tr!("connect.already.look.chosen.text", file = name),
        ),
        false => (
            tr!("connect.already.look.title"),
            tr!(
                "connect.already.look.text",
                file = name,
                place = place(there, shown)
            ),
        ),
    };
    Page::new(stage(there, shown, Leg::Open), title)
        .lead(text)
        .strong(name)
        .block(Block::Doing(vec![tr!("connect.already.look.step")], 0))
        .block(Block::Small(tr!("connect.already.look.nothing_changes")))
}

/// If the file has changed since somebody has seen the page before.
fn is_another_now(page: Page, there: &There) -> Page {
    match there.is_again() {
        true => page.block(Block::Attention(tr!("connect.already.look.again"))),
        false => page,
    }
}

fn version(version: Version, facts: &Facts) -> SharedString {
    let entries = tp!("connect.already.same.entries", version.entries);
    match version.saved {
        Some(saved) => tr!(
            "connect.already.same.saved",
            entries = entries,
            when = when(&saved, &facts.now)
        ),
        None => entries,
    }
}

fn same(there: &There, facts: &Facts, shown: &Shown) -> Page {
    let is_chosen = there.is_chosen();
    let text = match (there.is_typed(), is_chosen, facts.needs()) {
        (true, ..) => tr!("connect.already.same.typed"),
        (_, false, _) => tr!("connect.already.same.text"),
        (_, true, Needs::KeyFile) => tr!("connect.already.same.chosen.key_file"),
        (_, true, _) => tr!("connect.already.same.chosen.password"),
    };
    let becomes = match (there.is_typed(), facts.needs()) {
        (false, _) => tr!("connect.already.same.both"),
        (true, Needs::KeyFile) => tr!("connect.already.same.new_key_file"),
        (true, _) => tr!("connect.already.same.new_password"),
    };
    let sides = there.sides().map(|sides| {
        let Sides {
            here, there: other, ..
        } = sides;
        let other = Fact::new(tr!("connect.there"), version(other, facts));
        vec![
            Fact::new(tr!("connect.here"), version(here, facts)),
            match &shown.place {
                Some(place) => other.second(place.clone()),
                None => other,
            },
        ]
    });
    let title = match is_chosen {
        true => tr!("connect.already.same.chosen.title"),
        false => tr!("connect.already.same.title"),
    };
    let page = Page::new(stage(there, shown, Leg::Open), title)
        .lead(text)
        .block(Block::Facts(sides.unwrap_or_default()));
    let page = is_another_now(page, there);
    let what_counts = format!(
        "{} {}",
        tr!("msg.concurrent_change"),
        tr!("connect.already.same.deleted")
    );
    if is_chosen {
        // That both sides are the same afterwards is said above.
        let page = match there.is_typed() {
            true => page.block(Block::Small(becomes)),
            false => page,
        };
        return page
            .block(Block::Small(what_counts.into()))
            .main(Act::SyncWithIt, tr!("connect.already.same.sync_chosen"));
    }
    let sync = Way {
        act: Act::SyncWithIt,
        name: tr!("connect.already.same.sync"),
        about: becomes,
        place: None,
    };
    page.block(Block::Ways(vec![sync, second_copy(shown)]))
        .block(Block::Small(what_counts.into()))
}

fn second_copy(shown: &Shown) -> Way {
    Way {
        act: Act::SecondCopy,
        name: tr!("connect.taken.second"),
        about: tr!(
            "connect.taken.called",
            name = display_untrusted(&shown.second)
        ),
        place: None,
    }
}

fn closed(there: &There, facts: &Facts, shown: &Shown) -> Page {
    let (name, needs) = (file(there), facts.needs());
    let place = place(there, shown);
    let (title, text, what_for) = if there.is_chosen() {
        let text = match needs {
            Needs::Password => tr!("connect.already.closed.chosen.password", file = name),
            Needs::Both => tr!("connect.already.closed.chosen.both", file = name),
            Needs::KeyFile => tr!("connect.already.closed.chosen.key_file", file = name),
        };
        let what_for = match needs {
            Needs::KeyFile => tr!("connect.already.closed.chosen.what_for.key_file"),
            _ => tr!("connect.already.closed.chosen.what_for.password"),
        };
        (tr!("connect.already.closed.chosen.title"), text, what_for)
    } else {
        let text = match needs {
            Needs::Password => tr!(
                "connect.already.closed.text.password",
                file = name,
                place = place
            ),
            Needs::Both => tr!(
                "connect.already.closed.text.both",
                file = name,
                place = place
            ),
            Needs::KeyFile => tr!(
                "connect.already.closed.text.key_file",
                file = name,
                place = place
            ),
        };
        let what_for = tr!("connect.already.closed.what_for");
        (tr!("connect.taken.title"), text, what_for)
    };
    let wrong = match there.check() {
        Check::None | Check::Runs => None,
        Check::Wrong => Some(tr!("connect.already.closed.wrong")),
        Check::KeyFileDoesNotFit => Some(tr!("connect.already.closed.wrong_key_file")),
        // The words above the field have said already that nothing has changed.
        Check::AnotherVault if there.is_chosen() => {
            Some(tr!("connect.already.closed.wrong_vault.chosen"))
        }
        Check::AnotherVault => Some(tr!("connect.already.closed.wrong_vault.taken")),
    };
    let page = cut(there, shown, title)
        .lead(text)
        .strong(name)
        .block(Block::Password(wrong.clone()));
    let page = match wrong {
        Some(_) => page,
        None => page.block(Block::Small(what_for)),
    };
    let page = outside(is_another_now(page, there), shown);
    let nothing_typed = (!shown.is_typed).then(|| tr!("start.confirm.nothing_typed"));
    let page = match there.check() {
        Check::Runs => page.waits(),
        _ => page
            .main(Act::Check, tr!("connect.already.closed.check"))
            .needs(nothing_typed),
    };
    something_else(page, there)
}

fn outside(page: Page, shown: &Shown) -> Page {
    match shown.is_outside {
        true => page.block(Block::Attention(tr!("connect.plan.outside"))),
        false => page,
    }
}

/// What helps beside another try.
fn something_else(page: Page, there: &There) -> Page {
    if there.is_chosen() {
        return page.other(
            Act::AnotherFile,
            tr!("connect.already.not_this.another_file"),
        );
    }
    let page = page.other(Act::SecondCopy, tr!("connect.taken.second"));
    match there.cloud() {
        Cloud::ICloudDrive => page.other(Act::OtherFolder, tr!("connect.plan.other_folder")),
        Cloud::OneDrive => page,
    }
}

fn not_this(there: &There, facts: &Facts, shown: &Shown) -> Page {
    let name = file(there);
    let text = match there.why_not() {
        Some(NotThis::AnotherVault) | None => match facts.needs() {
            Needs::KeyFile => {
                tr!("connect.already.not_this.other_vault.key_file", file = name)
            }
            _ => tr!("connect.already.not_this.other_vault.password", file = name),
        },
        Some(NotThis::BelongsTo(vault)) => {
            let vault = shown.belongs_to.clone().unwrap_or_else(|| name_of(vault));
            tr!(
                "connect.already.not_this.belongs_to",
                file = name,
                vault = vault
            )
        }
        Some(NotThis::NotReadable) => tr!(
            "connect.already.not_this.not_readable",
            file = name,
            place = place(there, shown)
        ),
        Some(NotThis::TooLarge) => tr!(
            "connect.already.not_this.too_large",
            file = name,
            limit = "250 MB"
        ),
        Some(NotThis::TakesTooLong) => tr!("connect.already.not_this.too_long", file = name),
    };
    if there.is_chosen() {
        return cut(there, shown, tr!("connect.already.not_this.title"))
            .lead(text)
            .strong(name)
            .main(
                Act::AnotherFile,
                tr!("connect.already.not_this.another_file"),
            );
    }
    let page = cut(there, shown, tr!("connect.taken.title"))
        .lead(text)
        .strong(name)
        .block(Block::Ways(ways_on(there, shown)));
    outside(page, shown)
}

fn name_of(vault: &Path) -> SharedString {
    crate::ui::vm::panel::vault_name(vault)
}

/// Around a file that only has the name of the new copy.
fn ways_on(there: &There, shown: &Shown) -> Vec<Way> {
    let other = Way {
        act: Act::OtherFolder,
        name: tr!("connect.plan.other_folder"),
        about: tr!("connect.taken.elsewhere"),
        place: None,
    };
    let in_icloud = there.cloud() == Cloud::ICloudDrive;
    let second = second_copy(shown);
    [second]
        .into_iter()
        .chain(in_icloud.then_some(other))
        .collect()
}

fn stopped(there: &There, shown: &Shown) -> Page {
    let is_microsoft = there.cloud() == Cloud::OneDrive;
    let (title, text) = match there.stop() {
        Some(Stop::NoVault) => (
            tr!("connect.already.stopped.gone.title"),
            tr!("connect.already.stopped.gone.text"),
        ),
        Some(Stop::Offline) if is_microsoft => {
            (tr!("connect.offline.title"), tr!("connect.offline.text"))
        }
        Some(Stop::Busy) if is_microsoft => {
            (tr!("connect.failed.title"), join::trouble(Stop::Busy))
        }
        Some(Stop::NoAccess) if is_microsoft => {
            (tr!("join.no_access.title"), tr!("join.no_access.file"))
        }
        _ if there.was_the_tie() => (
            tr!("connect.failed.title"),
            tr!("connect.already.stopped.not_tied"),
        ),
        _ => (
            tr!("connect.failed.title"),
            tr!("connect.already.stopped.text"),
        ),
    };
    let here = Fact::new(tr!("connect.here"), tr!("connect.offline.here"));
    let page = cut(there, shown, title)
        .lead(text)
        .block(Block::Facts(vec![here, the_file(there, shown)]));
    something_else(try_again(outside(page, shown)), there)
}

// Both together.

fn joining(there: &There, shown: &Shown) -> Page {
    let (last, takes) = match there.cloud() {
        Cloud::ICloudDrive => (
            tr!("connect.already.joining.icloud"),
            tr!("connect.doing.a_moment"),
        ),
        Cloud::OneDrive => (
            tr!(
                "connect.already.joining.microsoft",
                place = place(there, shown)
            ),
            tr!("connect.doing.depends"),
        ),
    };
    let steps = vec![
        tr!("connect.already.joining.compare"),
        tr!("connect.already.joining.here"),
        last,
    ];
    let doing = there.doing();
    let done = match doing {
        PutTogether::Compares => 0,
        PutTogether::SavesHere => 1,
        PutTogether::SavesThere => 2,
    };
    let without_the_window = match (doing, there.cloud()) {
        (PutTogether::Compares, _) => tr!("connect.already.joining.cancel"),
        (PutTogether::SavesThere, Cloud::OneDrive) => tr!("connect.already.joining.uploads"),
        _ => tr!("connect.doing.goes_on"),
    };
    Page::new(stage(there, shown, Leg::Runs), tr!("connect.doing.sync"))
        .lead(takes)
        .block(Block::Doing(steps, done))
        .block(Block::Small(without_the_window))
}

fn decide(there: &There, shown: &Shown) -> Page {
    let page = tr!("differences.name");
    Page::new(
        stage(there, shown, Leg::Plain),
        tr!("connect.already.decide.title"),
    )
    .lead(tp!("connect.already.decide.text", there.open()))
    .block(Block::Small(tr!(
        "connect.already.decide.where",
        page = page
    )))
    .main(Act::MainWindow, tr!("connect.again.main_window"))
    .other(Act::Done, tr!("connect.late.later"))
}

fn done(there: &There, facts: &Facts, shown: &Shown, synced_at: Option<DateTime<Local>>) -> Page {
    let text = match there.cloud() {
        Cloud::ICloudDrive => tr!("connect.done.icloud.text"),
        Cloud::OneDrive => {
            let time = fmt::time(&synced_at.unwrap_or(facts.now));
            tr!(
                "connect.done.microsoft",
                time = time,
                place = place(there, shown)
            )
        }
    };
    let came = (there.came() > 0).then(|| {
        Fact::new(
            tr!("connect.already.done.from_there"),
            tp!("connect.already.done.came", there.came()),
        )
    });
    let others = there.is_typed().then(|| {
        let need = match facts.needs() {
            Needs::KeyFile => tr!("connect.already.done.need_key_file"),
            _ => tr!("connect.already.done.need_password"),
        };
        Fact::new(tr!("connect.route.other_macs"), need)
    });
    let all = came.into_iter().chain(others);
    let all = all.chain([the_file(there, shown)]).collect();
    let stage = Route::to(place(there, shown), true, Leg::Connected, Leg::Plain);
    Page::new(stage, tr!("vault_settings.sync.up_to_date"))
        .lead(text)
        .block(Block::Facts(all))
        .main(Act::Done, tr!("connect.done.close"))
        .other(Act::OtherMac, tr!("vault_settings.elsewhere.name"))
}

fn late(there: &There, facts: &Facts, shown: &Shown) -> Page {
    let stage = facts.sync.as_ref().map(|sync| sync.stage);
    // Another try only helps where nobody has to do anything first.
    let (text, helps) = match stage {
        Some(SyncStage::Failed(SyncFailure::MayNotChange)) => {
            (tr!("connect.already.late.read_only"), Act::Settings)
        }
        Some(SyncStage::Failed(SyncFailure::NoRoom)) => {
            (tr!("connect.already.late.no_room"), Act::Settings)
        }
        Some(SyncStage::Failed(SyncFailure::FileGone)) => {
            (tr!("connect.again.worked.file_gone"), Act::Settings)
        }
        Some(SyncStage::Failed(SyncFailure::NoAccess)) => {
            (tr!("connect.again.worked.no_access"), Act::Settings)
        }
        Some(SyncStage::Failed(SyncFailure::CopyUnreadable)) => {
            (tr!("connect.again.worked.copy_unreadable"), Act::Settings)
        }
        Some(SyncStage::Failed(SyncFailure::CannotMerge)) => {
            (tr!("connect.again.worked.cannot_merge"), Act::Settings)
        }
        Some(SyncStage::Question(SyncQuestion::OtherPassword)) => {
            (tr!("connect.again.worked.other_password"), Act::Settings)
        }
        Some(SyncStage::Question(_) | SyncStage::Conflict) => {
            (tr!("connect.again.worked.main_window"), Act::MainWindow)
        }
        // Another try would come too early.
        Some(SyncStage::Failed(SyncFailure::Paused)) => {
            let place = place(there, shown);
            let paused = tr!("vault_settings.sync.paused", place = place);
            let then = format!("{paused} {}", after_a_pause(shown.by_itself));
            (tr!("connect.late.text", then = then), Act::Done)
        }
        _ => {
            let then = after_a_pause(shown.by_itself);
            (tr!("connect.late.text", then = then), Act::TryAgain)
        }
    };
    let here = Fact::new(tr!("connect.here"), tr!("connect.late.here"));
    let page = cut(there, shown, tr!("connect.late.title"))
        .lead(text)
        .block(Block::Facts(vec![here, the_file(there, shown)]));
    // A locked vault does not sync.
    let page = match helps {
        _ if !facts.is_open => return page.main(Act::Done, tr!("connect.done.close")),
        Act::Done => return page.main(helps, tr!("connect.done.close")),
        Act::Settings => page.main(helps, tr!("connect.again.settings")),
        Act::MainWindow => page.main(helps, tr!("connect.again.main_window")),
        _ => try_again(page),
    };
    page.other(Act::Done, tr!("connect.late.later"))
}

fn not_signed_in(there: &There, shown: &Shown) -> Page {
    let then = tr!("connect.not_signed_in.then");
    cut(there, shown, tr!("connect.not_signed_in.title"))
        .lead(tr!("connect.late.text", then = then))
        .block(Block::Facts(vec![the_file(there, shown)]))
        .main(Act::SignInForIt, tr!("join.blocked.sign_in_again"))
        .other(Act::Done, tr!("connect.late.later"))
}
