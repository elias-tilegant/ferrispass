//! The pages of the first copy, see [`FirstCopy`].

use std::path::Path;
use std::time::SystemTime;

use chrono::{DateTime, Local};
use gpui::SharedString;

use super::elsewhere::{self, Place};
use super::{
    Act, Block, Fact, Facts, ICLOUD, Leg, Needs, ONEDRIVE, Page, Route, Stage, Step, Way,
    blocked_page, code_page, expired_page, file_name, try_again, wait_page,
};
use crate::app::connect::copy::{Cloud, FirstCopy, Page as At};
use crate::i18n::{current_language, fmt};
use crate::platform::finder;
use crate::tr;
use crate::ui::vm::panel::display_untrusted;

/// What the window knows beside the steps.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shown {
    /// iCloud Drive is switched on on this Mac.
    pub icloud_is_on: bool,
    /// The way somebody points at, on the first page.
    pub points_at: Option<Act>,
    /// Somebody wants the text for the IT.
    pub asks_the_it: bool,
    /// Microsoft was asked a moment ago whether somebody is still signed in.
    /// The page that says so would only flash up, so the one before stays.
    pub has_just_asked: bool,
    /// When the first sync has worked.
    pub synced_at: Option<DateTime<Local>>,
}

pub fn page(copy: &FirstCopy, facts: &Facts, shown: Shown, now: SystemTime) -> Page {
    let page = page_at(copy, facts, shown, now);
    match copy.page() {
        // On these everything is done, or cannot be taken back.
        At::Done | At::Late | At::NotSignedIn => page,
        At::Making | At::Syncing if !copy.can_cancel() => page,
        At::Where | At::Making | At::Syncing => page.cancel(),
        At::Known if shown.has_just_asked => page.cancel(),
        _ => page.back(),
    }
}

fn page_at(copy: &FirstCopy, facts: &Facts, shown: Shown, now: SystemTime) -> Page {
    let in_icloud = copy.cloud() == Cloud::ICloudDrive;
    match copy.page() {
        At::Where => first(shown),
        At::ICloudOff => icloud_off(),
        At::Known if shown.has_just_asked => first(shown),
        At::Known => known(),
        At::SignIn => sign_in(),
        At::Wait => wait_page(),
        At::Code | At::Browser => match copy.code() {
            Some(code) => code_page(code, copy.page() == At::Browser, None, now),
            None => wait_page(),
        },
        At::Expired => expired_page(),
        At::Blocked => blocked_page(copy.refusal(), None, shown.asks_the_it),
        At::Plan => plan(copy, facts),
        At::Making => doing(copy, 0),
        At::Syncing => doing(copy, 1),
        At::Done if in_icloud => in_icloud_drive(copy, facts),
        At::Done => in_onedrive(copy, facts, shown),
        At::Late => late(copy, facts),
        At::NotSignedIn => not_signed_in(copy),
        At::Taken => taken(copy),
        At::NoRoom => no_room(copy, facts),
        At::FolderTaken => folder_taken(),
        At::NoAccess if !in_icloud => no_access(copy),
        At::Offline if !in_icloud => offline(copy),
        At::NoAccess | At::Offline | At::Failed => failed(copy),
        At::MayBeThere => may_be_there(copy),
    }
}

fn place(copy: &FirstCopy) -> &'static str {
    match copy.cloud() {
        Cloud::ICloudDrive => ICLOUD,
        Cloud::OneDrive => ONEDRIVE,
    }
}

/// The way to a copy that is not there.
fn not_there(copy: &FirstCopy, first: Leg) -> Stage {
    Route::to(place(copy), false, first, Leg::Open)
}

/// The same after something went wrong, and that nothing is there.
fn cut(copy: &FirstCopy, title: SharedString) -> Page {
    Page::new(not_there(copy, Leg::Interrupted), title).wrong()
}

fn first(shown: Shown) -> Page {
    let icloud = Way {
        act: Act::ICloudDrive,
        name: ICLOUD.into(),
        about: match shown.icloud_is_on {
            true => tr!("connect.where.icloud"),
            false => tr!("connect.where.icloud_off"),
        },
        place: Some(ICLOUD.into()),
    };
    let one_drive = Way {
        act: Act::OneDrive,
        name: ONEDRIVE.into(),
        about: tr!("connect.where.onedrive"),
        place: Some(ONEDRIVE.into()),
    };
    let ways = vec![icloud, one_drive];
    let points_at = ways.iter().find(|way| Some(way.act) == shown.points_at);
    let stage = Stage::Route(Route {
        place: points_at.and_then(|way| way.place.clone()),
        is_there: false,
        first: Leg::Open,
        second: Some(Leg::Open),
    });
    Page::new(stage, tr!("connect.where.title"))
        .lead(tr!("connect.where.text"))
        .block(Block::Heading(tr!("connect.where.asks")))
        .block(Block::Ways(ways))
        .block(Block::Small(tr!("connect.where.nothing_yet")))
}

fn icloud_off() -> Page {
    let steps = [
        tr!("connect.off.settings"),
        tr!("connect.off.switch"),
        tr!("connect.off.back"),
    ];
    let stage = Route::to(ICLOUD, false, Leg::Open, Leg::Open);
    Page::new(stage, tr!("connect.off.title"))
        .lead(tr!("connect.off.text"))
        .block(Block::Steps(steps.map(Step::new).into()))
        .main(Act::SystemSettings, tr!("connect.off.open"))
        .other(Act::OtherPlace, tr!("connect.off.other_place"))
}

fn known() -> Page {
    let stage = Route::to(ONEDRIVE, false, Leg::Open, Leg::Open);
    Page::new(stage, tr!("connect.known.title"))
        .lead(tr!("connect.known.text"))
        .block(Block::Doing(vec![tr!("connect.known.asks")], 0))
}

fn sign_in() -> Page {
    let facts = vec![
        Fact::new(
            tr!("join.sign_in.password.title"),
            tr!("join.sign_in.password.text"),
        ),
        Fact::new(
            tr!("join.sign_in.permission.title"),
            tr!("join.sign_in.permission.text"),
        ),
        Fact::new(
            tr!("join.sign_in.afterwards.title"),
            tr!("join.sign_in.afterwards.text"),
        ),
    ];
    Page::new(Stage::Low, tr!("join.sign_in.title"))
        .lead(tr!("connect.sign_in.text"))
        .block(Block::Facts(facts))
        .main(Act::SignIn, tr!("join.sign_in.button"))
}

/// Where the copy goes, in words.
fn folder(copy: &FirstCopy) -> SharedString {
    match copy.cloud() {
        Cloud::OneDrive => match copy.account() {
            Some(account) => tr!(
                "connect.plan.in_onedrive",
                account = display_untrusted(account)
            ),
            None => tr!("connect.maybe_there.in_onedrive"),
        },
        Cloud::ICloudDrive => match copy.folder().and_then(folder_in_icloud) {
            Some(folder) => tr!("connect.plan.in_icloud", folder = folder),
            None => tr!("connect.plan.at_the_top"),
        },
    }
}

/// The name of a folder in iCloud Drive, or None for iCloud Drive itself.
pub(super) fn folder_in_icloud(folder: &Path) -> Option<SharedString> {
    if folder.ends_with("com~apple~CloudDocs") {
        return None;
    }
    // Finder calls Desktop and Documents by another name than the disk does.
    Some(match finder::shown_name(folder) {
        Some(name) => display_untrusted(&name),
        None => file_name(folder),
    })
}

fn plan(copy: &FirstCopy, facts: &Facts) -> Page {
    let in_icloud = copy.cloud() == Cloud::ICloudDrive;
    let (title, text) = match (copy.is_second(), in_icloud) {
        (true, _) => (tr!("connect.second.title"), tr!("connect.second.text")),
        (_, true) => (
            tr!("connect.plan.icloud.title"),
            tr!("connect.plan.encrypted", company = "Apple"),
        ),
        (_, false) => (
            tr!("connect.plan.onedrive.title"),
            tr!("connect.plan.encrypted", company = "Microsoft"),
        ),
    };
    let needs = match (copy.is_second(), in_icloud, facts.needs()) {
        (true, ..) => tr!("connect.second.others"),
        (_, true, Needs::Password) => tr!("connect.plan.needs.icloud.password"),
        (_, true, Needs::Both) => tr!("connect.plan.needs.icloud.both"),
        (_, true, Needs::KeyFile) => tr!("connect.plan.needs.icloud.key_file"),
        (_, false, Needs::Password) => tr!("connect.plan.needs.onedrive.password"),
        (_, false, Needs::Both) => tr!("connect.plan.needs.onedrive.both"),
        (_, false, Needs::KeyFile) => tr!("connect.plan.needs.onedrive.key_file"),
    };
    let facts = vec![
        Fact::new(tr!("connect.here"), tr!("connect.plan.here")),
        Fact::file(tr!("connect.there"), copy.name()).second(folder(copy)),
        Fact::new(tr!("connect.route.other_macs"), needs),
    ];
    let mut page = Page::new(not_there(copy, Leg::Open), title)
        .lead(text)
        .block(Block::Facts(facts));
    if copy.is_outside() {
        page = page.block(Block::Attention(tr!("connect.plan.outside")));
    }
    let page = page.main(Act::Create, tr!("connect.plan.create"));
    match in_icloud {
        true => page.other(Act::OtherFolder, tr!("connect.plan.other_folder")),
        false => page.other(Act::OtherAccount, tr!("join.no_access.use_another")),
    }
}

/// `done` of the two steps are done.
fn doing(copy: &FirstCopy, done: usize) -> Page {
    let stage = Route::to(place(copy), done > 0, Leg::Runs, Leg::Open);
    let steps = vec![
        tr!("connect.doing.copy", place = place(copy)),
        tr!("connect.doing.sync"),
    ];
    let lead = match copy.cloud() {
        Cloud::ICloudDrive => tr!("connect.doing.a_moment"),
        Cloud::OneDrive => tr!("connect.doing.depends"),
    };
    let without_the_window = match copy.can_cancel() {
        true => tr!("connect.doing.cancel"),
        false => tr!("connect.doing.goes_on"),
    };
    Page::new(stage, tr!("connect.doing.title"))
        .lead(lead)
        .block(Block::Doing(steps, done))
        .block(Block::Small(without_the_window))
}

/// With a key file there is one more step, and the stage makes room for it.
fn done_stage(copy: &FirstCopy, facts: &Facts) -> Stage {
    match facts.needs() {
        Needs::Password => Route::to(place(copy), true, Leg::Connected, Leg::Plain),
        Needs::Both | Needs::KeyFile => Stage::Low,
    }
}

fn in_icloud_drive(copy: &FirstCopy, facts: &Facts) -> Page {
    let there = copy.folder().map(|folder| folder.join(copy.name()));
    let steps = elsewhere::steps(&Place::ICloudDrive(there.unwrap_or_default()), facts);
    Page::new(done_stage(copy, facts), tr!("connect.done.icloud.title"))
        .lead(tr!("connect.done.icloud.text"))
        .block(Block::Heading(tr!("connect.elsewhere.heading")))
        .block(Block::Steps(steps))
        .main(Act::Done, tr!("connect.done.close"))
        .other(Act::ShowTheCopy, tr!("vault_settings.file.show"))
}

fn in_onedrive(copy: &FirstCopy, facts: &Facts, shown: Shown) -> Page {
    let time = fmt::time(&shown.synced_at.unwrap_or(facts.now));
    let steps = elsewhere::steps(&Place::Microsoft { is_own: true }, facts);
    Page::new(
        done_stage(copy, facts),
        tr!("vault_settings.sync.up_to_date"),
    )
    .lead(tr!("connect.done.onedrive", time = time))
    .block(Block::Heading(tr!("connect.elsewhere.heading")))
    .block(Block::Steps(steps))
    .main(Act::Done, tr!("connect.done.close"))
}

fn late(copy: &FirstCopy, facts: &Facts) -> Page {
    let stage = Route::to(place(copy), true, Leg::Interrupted, Leg::Open);
    let there = Fact::file(tr!("connect.there"), copy.name()).second(folder(copy));
    let here = Fact::new(tr!("connect.here"), tr!("connect.late.here"));
    let then = tr!("connect.late.by_itself");
    let page = Page::new(stage, tr!("connect.late.title"))
        .lead(tr!("connect.late.text", then = then))
        .block(Block::Facts(vec![here, there]))
        .wrong();
    // A locked vault does not sync.
    let page = match facts.is_open {
        true => try_again(page),
        false => return page.main(Act::Done, tr!("connect.done.close")),
    };
    page.other(Act::Done, tr!("connect.late.later"))
}

fn not_signed_in(copy: &FirstCopy) -> Page {
    let stage = Route::to(place(copy), true, Leg::Interrupted, Leg::Open);
    let there = Fact::file(tr!("connect.there"), copy.name()).second(folder(copy));
    let then = tr!("connect.not_signed_in.then");
    Page::new(stage, tr!("connect.not_signed_in.title"))
        .lead(tr!("connect.late.text", then = then))
        .block(Block::Facts(vec![there]))
        .main(Act::SignInForIt, tr!("join.blocked.sign_in_again"))
        .other(Act::Done, tr!("connect.late.later"))
        .wrong()
}

fn taken(copy: &FirstCopy) -> Page {
    let name = display_untrusted(copy.name());
    let second = copy.second().unwrap_or_default();
    let second = Way {
        act: Act::SecondCopy,
        name: tr!("connect.taken.second"),
        about: tr!("connect.taken.called", name = display_untrusted(second)),
        place: None,
    };
    let other = Way {
        act: Act::OtherFolder,
        name: tr!("connect.plan.other_folder"),
        about: tr!("connect.taken.elsewhere"),
        place: None,
    };
    let in_icloud = copy.cloud() == Cloud::ICloudDrive;
    let ways = [second].into_iter().chain(in_icloud.then_some(other));
    let stage = Route::to(place(copy), true, Leg::Interrupted, Leg::Open);
    let page = Page::new(stage, tr!("connect.taken.title"))
        .lead(tr!("connect.taken.text", file = name, place = place(copy)))
        .strong(name)
        .block(Block::Ways(ways.collect()))
        .wrong();
    match copy.is_outside() {
        true => page.block(Block::Attention(tr!("connect.plan.outside"))),
        false => page,
    }
}

fn no_room(copy: &FirstCopy, facts: &Facts) -> Page {
    let size = facts.size.map(|bytes| {
        let size = fmt::file_size(bytes, current_language());
        Fact::new(
            tr!("connect.no_room.needed"),
            tr!("connect.no_room.size", size = size),
        )
    });
    let (title, helps) = match copy.cloud() {
        Cloud::ICloudDrive => (tr!("connect.no_room.mac"), tr!("connect.no_room.trash")),
        Cloud::OneDrive => (
            tr!("connect.no_room.onedrive"),
            tr!("connect.no_room.trash_there"),
        ),
    };
    let helps = Fact::new(tr!("connect.no_room.free"), helps);
    let page = cut(copy, title)
        .lead(tr!("connect.nothing.made"))
        .block(Block::Facts(size.into_iter().chain([helps]).collect()));
    try_again(page)
}

fn folder_taken() -> Page {
    let steps = [
        tr!("connect.folder_taken.open"),
        tr!("connect.folder_taken.rename"),
        tr!("connect.folder_taken.back"),
    ];
    let stage = Route::to(ONEDRIVE, false, Leg::Interrupted, Leg::Open);
    let page = Page::new(stage, tr!("connect.folder_taken.title"))
        .lead(tr!("connect.folder_taken.text"))
        .block(Block::Steps(steps.map(Step::new).into()))
        .wrong();
    try_again(page)
}

fn account(copy: &FirstCopy) -> Option<Fact> {
    let account = display_untrusted(copy.account()?);
    Some(Fact::new(tr!("join.found.account"), account))
}

fn no_access(copy: &FirstCopy) -> Page {
    let page = cut(copy, tr!("join.no_access.title"))
        .lead(tr!("connect.no_access.text"))
        .block(Block::Facts(account(copy).into_iter().collect()))
        .main(Act::OtherAccount, tr!("join.no_access.use_another"));
    page.other(Act::TryAgain, tr!("join.looking.again"))
}

fn offline(copy: &FirstCopy) -> Page {
    let sync = Fact::new(
        tr!("vault_settings.section.sync"),
        tr!("connect.offline.not_set_up"),
    );
    let facts = vec![
        Fact::new(tr!("connect.here"), tr!("connect.offline.here")),
        match copy.account() {
            Some(_) => sync.second(tr!("connect.offline.signed_in")),
            None => sync,
        },
    ];
    let page = cut(copy, tr!("connect.offline.title"))
        .lead(tr!("connect.offline.text"))
        .block(Block::Facts(facts));
    try_again(page)
}

fn failed(copy: &FirstCopy) -> Page {
    let page = cut(copy, tr!("connect.failed.title")).lead(tr!("connect.nothing.made"));
    try_again(page)
}

fn may_be_there(copy: &FirstCopy) -> Page {
    let stage = Route::to(place(copy), true, Leg::Interrupted, Leg::Open);
    // Where it was left is known only in iCloud Drive, and after an answer of
    // Microsoft.
    let (title, text) = match copy.left_at() {
        Some(_) => (
            tr!("connect.maybe_there.left"),
            tr!("connect.maybe_there.left_text"),
        ),
        None => (
            tr!("connect.maybe_there.title"),
            tr!("connect.maybe_there.text"),
        ),
    };
    let there = Fact::file(tr!("connect.there"), copy.name()).second(folder(copy));
    let then = Fact::new(
        tr!("connect.maybe_there.then"),
        tr!("connect.maybe_there.delete"),
    );
    let page = Page::new(stage, title)
        .lead(text)
        .block(Block::Facts(vec![there, then]))
        .wrong();
    try_again(page)
}
