//! The pages to choose a file in OneDrive for a vault that is on this Mac, see
//! [`Join`]. Most of what they say is that of the pages for joining a vault.

use std::time::SystemTime;

use gpui::SharedString;

use super::copy::sign_in;
use super::{
    Act, Block, Fact, Facts, Page, Stage, code_page, expired_page, refused, try_again, wait_page,
};
use crate::app::start::join::{Code, Join, Page as At};
use crate::sync::shared_vault::Stop;
use crate::tr;
use crate::ui::ds::components::Snag;
use crate::ui::vm::join::{self, CodeIs};

/// What the window knows beside the steps.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shown {
    /// Somebody wants the text for the IT.
    pub asks_the_it: bool,
    /// The browser was opened for the code.
    pub is_in_browser: bool,
}

pub fn page(join: &Join, facts: &Facts, shown: Shown, now: SystemTime) -> Page {
    page_at(join, facts, shown, now).back()
}

fn page_at(join: &Join, facts: &Facts, shown: Shown, now: SystemTime) -> Page {
    match join.page() {
        At::Link => link(join),
        At::SignIn if join.is_waiting() => wait_page(),
        At::SignIn => {
            let page = sign_in(join::sign_in_text(join));
            says(page, join)
        }
        At::Code => match (join.code(), join::code_page(join, now).map(|it| it.code)) {
            (Some(code), Some(CodeIs::Good { .. })) => {
                code_page(code, shown.is_in_browser, None, now)
            }
            (code, _) if code.is_some_and(|code| !Code::is_there(code)) => wait_page(),
            _ => expired_page(),
        },
        // One that a link leads to is looked into at once.
        At::Looking | At::Found => looking(join),
        At::Which => which(join, facts),
        At::Nothing => nothing(join),
        At::Blocked => refused(join::blocked_page_for(join, shown.asks_the_it)),
        At::NoAccess => no_access(join),
    }
}

/// What Microsoft did not do.
fn says(page: Page, join: &Join) -> Page {
    match join.trouble() {
        Some(stop) => page.block(Block::Attention(join::trouble(stop))).wrong(),
        None => page,
    }
}

fn low(title: SharedString) -> Page {
    Page::new(Stage::Low, title)
}

fn link(join: &Join) -> Page {
    let known = join::link_page(join);
    let page = low(tr!("connect.which.link.title"))
        .lead(tr!("connect.which.link.text"))
        .block(Block::Link(known.says));
    if join.is_waiting() {
        return page.waits();
    }
    page.main(Act::WithTheLink, tr!("start.go_on"))
        .needs(known.why_not)
        .other(Act::WithoutLink, tr!("connect.which.link.without"))
}

fn looking(join: &Join) -> Page {
    let looking = join::looking_page(join);
    let stage = looking.snag.map_or(Stage::Low, Stage::Beside);
    let page = Page::new(stage, tr!("join.looking.title")).lead(looking.text);
    match looking.trouble {
        Some(_) => {
            try_again(says(page, join)).other(Act::OtherAccount, tr!("join.no_access.use_another"))
        }
        None => page.waits(),
    }
}

fn which(join: &Join, facts: &Facts) -> Page {
    let rows = join::rows(join, facts.now);
    let is_empty = rows.is_empty();
    let page = low(tr!("join.which.title"))
        .lead(join::list_text(join).unwrap_or_default())
        .block(Block::List(rows));
    let page = match (is_empty, join.trouble()) {
        (_, Some(_)) => says(page, join),
        (true, None) => page.block(Block::Small(tr!("join.which.nothing_fits"))),
        (false, None) => page.block(Block::Small(tr!("connect.which.next"))),
    };
    let page = page
        .main(Act::TakeIt, tr!("join.found.take"))
        .needs(is_empty.then(|| tr!("join.which.nothing_fits")));
    // One of the list is gone, so the others may be as well.
    let page = match join.trouble() == Some(Stop::NoVault) {
        true => page.other(Act::TryAgain, tr!("join.which.none.again")),
        false => page,
    };
    page.other(Act::PasteLink, tr!("join.which.paste_link"))
}

fn nothing(join: &Join) -> Page {
    Page::new(Stage::Beside(Snag::Nothing), tr!("join.which.none.title"))
        .lead(join::list_text(join).unwrap_or_default())
        .block(Block::Small(tr!("connect.which.none")))
        .main(Act::PasteLink, tr!("join.which.paste_link"))
        .other(Act::TryAgain, tr!("join.which.none.again"))
        .other(Act::OtherAccount, tr!("join.no_access.use_another"))
}

fn no_access(join: &Join) -> Page {
    let Some(refused) = join::no_access_page(join) else {
        return looking(join);
    };
    let account = Fact::new(tr!("join.found.account"), refused.account)
        .second(tr!("join.no_access.other_account"));
    let at = refused.organization;
    let at = at.map(|host| Fact::new(tr!("join.found.organization"), host));
    let page = Page::new(Stage::Beside(Snag::NoAccess), refused.title)
        .lead(refused.text)
        .block(Block::Facts([account].into_iter().chain(at).collect()))
        .wrong();
    let page = match refused.needs_a_link {
        true => page.main(Act::PasteLink, tr!("join.which.paste_link")),
        false => try_again(page),
    };
    page.other(Act::OtherAccount, tr!("join.no_access.use_another"))
}
