//! The pages for a vault that somebody shares: the link, the sign-in at
//! Microsoft with its code, which vault it is, and the two pages for when it
//! does not work.
//!
//! What they say is decided in `ui::vm::join`. The browser opens once, after
//! somebody pressed the button that says so.

use std::time::{Duration, SystemTime};

use chrono::Local;
use gpui::{App, Context, ParentElement as _, SharedString, Styled as _, Window, div};

use super::{StartView, two_lines};
use crate::app::start::join::{Ask, Join, Page as JoinPage};
use crate::sync::shared_vault::Stop;
use crate::tr;
use crate::ui::ds::components::Snag;
use crate::ui::ds::components::main_window::SearchCapsule;
use crate::ui::ds::components::start::{
    CodeKeys, Hint, LargeField, Letter, Stage, StartFacts, StartFrame, StartPage, VaultRow,
    VaultRows, WaitingLine, show_vault,
};
use crate::ui::ds::typography::u;
use crate::ui::vm::join::{self as vm, CodeIs, LinkSays, WayOn};
use crate::ui::vm::panel::web_url;

/// How often the page looks at how long the code is still good for.
const CLOCK: Duration = Duration::from_secs(5);

impl StartView {
    pub(super) fn join_one(&mut self, cx: &mut Context<Self>) {
        self.service.update(cx, |service, cx| {
            service.join(cx);
        });
    }

    pub(super) fn join_act(
        &mut self,
        cx: &mut Context<Self>,
        what: impl FnOnce(&mut Join) -> Option<Ask>,
    ) {
        if let Some((join, _)) = &self.joining {
            join.clone().update(cx, |join, cx| {
                join.act(cx, what);
            });
        }
    }

    /// The main action of a page.
    pub(super) fn join_goes_on(&mut self, page: JoinPage, cx: &mut Context<Self>) {
        match page {
            JoinPage::Link => self.join_act(cx, Join::link_done),
            JoinPage::SignIn => {
                self.opens_browser = true;
                self.join_act(cx, Join::sign_in);
            }
            JoinPage::Code => {
                let code = (self.joins(cx)).and_then(|join| vm::code_page(join, SystemTime::now()));
                match code.map(|page| page.code) {
                    Some(CodeIs::Good { letters, .. }) => self.copy(letters.to_string(), cx),
                    Some(CodeIs::OnItsWay) => {}
                    Some(CodeIs::Over) | None => self.join_act(cx, Join::sign_in),
                }
            }
            JoinPage::Found | JoinPage::Which => self.join_act(cx, Join::take),
            JoinPage::Nothing => self.join_act(cx, other_link),
            JoinPage::Blocked => match self.joins(cx).map(|join| vm::blocked_page(join).way) {
                Some(WayOn::Ask(letter)) => self.copy(letter.to_copy(), cx),
                _ => self.join_act(cx, sign_in_anew),
            },
            JoinPage::NoAccess if self.needs_a_link(cx) => self.join_act(cx, other_link),
            JoinPage::NoAccess | JoinPage::Looking => self.join_act(cx, Join::try_again),
        }
    }

    /// Nothing that is copied here is a secret: the code is for Microsoft's
    /// page and good for minutes, the letter is meant to be sent.
    fn copy(&mut self, text: String, cx: &mut Context<Self>) {
        crate::app::services::join::copy(text, cx);
        self.note_copied(cx);
    }

    /// The page Microsoft names, in the browser.
    pub(super) fn open_the_sign_in(&self, cx: &App) {
        let code = self.joins(cx).and_then(Join::code);
        let address = code.and_then(|code| web_url(&code.address));
        if let Some(address) = address.filter(|address| address.starts_with("https://")) {
            cx.open_url(&address);
        }
    }

    /// Opens the browser when the code is there that somebody asked for on the
    /// page before, and keeps the clock of that page going.
    pub(super) fn code_follows(&mut self, cx: &mut Context<Self>) {
        let Some(join) = self.joins(cx) else {
            self.opens_browser = false;
            self.clock = None;
            return;
        };
        let is_waiting = join.is_waiting();
        match join.page() {
            JoinPage::Code => {
                if std::mem::take(&mut self.opens_browser) {
                    self.open_the_sign_in(cx);
                }
                if self.clock.is_none() {
                    self.clock = Some(cx.spawn(async move |view, cx| {
                        loop {
                            cx.background_executor().timer(CLOCK).await;
                            if view.update(cx, |_, cx| cx.notify()).is_err() {
                                return;
                            }
                        }
                    }));
                }
                return;
            }
            JoinPage::SignIn if is_waiting => {}
            _ => self.opens_browser = false,
        }
        self.clock = None;
    }

    /// The arrows go through the list while the caret stays in the search.
    pub(super) fn move_vault(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        let Some(join) = self.joins(cx) else {
            return false;
        };
        if let Some(next) = join.chosen().checked_add_signed(by)
            && next < join.choices().len()
        {
            self.choose_vault(next, cx);
        }
        true
    }

    fn choose_vault(&mut self, n: usize, cx: &mut Context<Self>) {
        self.join_act(cx, |join| {
            join.choose(n);
            None
        });
        show_vault(&self.vaults, n);
    }

    pub(super) fn joining(
        &mut self,
        page: JoinPage,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> StartFrame {
        match page {
            JoinPage::Link => self.link(window, cx),
            JoinPage::SignIn => self.sign_in(window, cx),
            JoinPage::Code => self.code(window, cx),
            JoinPage::Looking => self.looking(window, cx),
            JoinPage::Found => self.found(window, cx),
            JoinPage::Which => self.which(window, cx),
            JoinPage::Nothing => self.nothing(window, cx),
            JoinPage::Blocked => self.blocked(window, cx),
            JoinPage::NoAccess => self.no_access(window, cx),
        }
    }

    /// What Microsoft did not do, on a page that has no better place for it.
    fn trouble(&self, cx: &App) -> Option<SharedString> {
        self.joins(cx)?.trouble().map(vm::trouble)
    }

    fn is_waiting(&self, cx: &App) -> bool {
        self.joins(cx).is_some_and(Join::is_waiting)
    }

    /// The button of a page, or that an answer is on its way.
    fn asks(
        &self,
        label: SharedString,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> crate::ui::ds::components::main_window::MainAction {
        if self.is_waiting(cx) {
            self.main_action(tr!("join.waits"), window, cx).calm(true)
        } else {
            self.main_action(label, window, cx)
        }
    }

    fn link(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let says = self.joins(cx).map(vm::link_page);
        let why_not = says.as_ref().and_then(|page| page.why_not.clone());
        let hint = says.and_then(|page| {
            Some(match page.says {
                LinkSays::Nothing => return None,
                LinkSays::PointsTo(what) => Hint::good("start-says", what),
                LinkSays::Odd { said, what_helps } => {
                    Hint::attention_to("start-says", said, None).then(what_helps)
                }
                LinkSays::Trouble(what) => Hint::danger("start-says", what),
            })
        });
        let none = self.verb(
            "start-no-link",
            tr!("join.link.none"),
            |view, _, cx| view.join_act(cx, Join::no_link),
            cx,
        );
        let lead = match self.neighbour(cx) {
            Some(vault) => two_lines(
                tr!("start.another.beside", vault = vault),
                tr!("join.link.text"),
            ),
            None => tr!("join.link.text"),
        };
        let page = StartPage::new(tr!("join.link.title"))
            .lead(lead)
            .child(
                LargeField::plain(tr!("join.link.label"), &self.link)
                    .focused(Self::is_focused(&self.link, window, cx)),
            )
            .maybe_below(14., hint)
            .action(self.asks(tr!("start.go_on"), window, cx).why_not(why_not))
            .other(none);
        StartFrame::new(Stage::Low, page)
    }

    fn sign_in(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let text = self.joins(cx).map(vm::sign_in_text).unwrap_or_default();
        let facts = StartFacts::new()
            .fact(
                tr!("join.sign_in.password.title"),
                tr!("join.sign_in.password.text"),
            )
            .fact(
                tr!("join.sign_in.permission.title"),
                tr!("join.sign_in.permission.text"),
            )
            .fact(
                tr!("join.sign_in.afterwards.title"),
                tr!("join.sign_in.afterwards.text"),
            );
        let trouble = self.trouble(cx);
        let page = StartPage::new(tr!("join.sign_in.title"))
            .lead(text)
            .facts(facts)
            .maybe_below(14., trouble.clone().map(error))
            .went_wrong(trouble)
            .action(self.asks(tr!("join.sign_in.button"), window, cx));
        StartFrame::new(Stage::Low, page)
    }

    fn code(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let code = (self.joins(cx)).and_then(|join| vm::code_page(join, SystemTime::now()));
        let Some(code) = code else {
            return self.sign_in(window, cx);
        };
        // Only a code that is good is on the page, with the sentence that
        // FerrisPass waits for it. Without one there are empty keys.
        let action = match (&code.code, self.copied.is_some()) {
            (CodeIs::Good { .. }, true) => self.main_action(tr!("join.code.copied"), window, cx),
            (CodeIs::Good { .. }, false) => self.main_action(tr!("join.code.copy"), window, cx),
            (CodeIs::OnItsWay, _) => (self.main_action(tr!("join.waits"), window, cx)).calm(true),
            (CodeIs::Over, _) => self.main_action(tr!("join.code.new"), window, cx),
        };
        let (letters, valid) = match code.code {
            CodeIs::Good { letters, valid } => (letters, Some(valid)),
            CodeIs::OnItsWay | CodeIs::Over => Default::default(),
        };
        let line = (valid.clone()).map(|valid| WaitingLine::new(tr!("join.code.waiting"), valid));
        let again = valid.map(|_| {
            self.verb(
                "start-again",
                tr!("join.code.open_again"),
                |view, _, cx| view.open_the_sign_in(cx),
                cx,
            )
        });
        let no = self.verb(
            "start-no",
            tr!("join.code.says_no"),
            |view, _, cx| {
                view.join_act(cx, |join| {
                    join.browser_says_no();
                    None
                });
            },
            cx,
        );
        let page = StartPage::new(code.title)
            .lead(code.text)
            .in_the_middle()
            .children(line)
            .action(action)
            .others(again)
            .other(no);
        StartFrame::new(Stage::Code, page).scene(CodeKeys::new(tr!("join.code.name"), letters))
    }

    /// Between the browser and the vault. If Microsoft does not answer, this
    /// is the page to ask again.
    fn looking(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let Some(looking) = self.joins(cx).map(vm::looking_page) else {
            return self.link(window, cx);
        };
        let snag = looking.snag;
        let page = StartPage::new(tr!("join.looking.title")).lead(looking.text);
        let page = match looking.trouble {
            Some(trouble) => page
                .child(error(trouble))
                .action(self.main_action(tr!("join.looking.again"), window, cx))
                .other(self.account_verb(tr!("join.no_access.use_another"), cx)),
            None => page.action(self.asks(tr!("join.looking.again"), window, cx)),
        };
        match snag {
            Some(snag) => beside(snag, page),
            None => StartFrame::new(Stage::Low, page),
        }
    }

    fn found(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let found = (self.joins(cx)).and_then(|join| vm::found_page(join, Local::now()));
        let Some(found) = found else {
            return self.link(window, cx);
        };
        let mut facts = StartFacts::new()
            .many()
            .fact(tr!("join.found.vault"), found.vault)
            .second(found.file);
        if let Some(place) = found.place {
            facts = facts.fact(tr!("join.found.kept_in"), place);
        }
        if let Some(organization) = found.organization {
            facts = facts.fact(tr!("join.found.organization"), organization.address);
            facts = match organization.compared {
                Some(compared) if organization.is_own => facts.second(compared),
                Some(compared) => facts.attention(compared),
                None => facts,
            };
        }
        if let Some(saved) = found.saved {
            facts = facts.fact(tr!("join.found.saved"), saved);
        }
        let facts = facts.fact(tr!("join.found.account"), found.account);
        let trouble = self.trouble(cx);
        let hint = trouble.clone().map(error).unwrap_or_else(|| {
            let says = found.hint.unwrap_or_else(|| tr!("join.found.copy_kept"));
            Hint::plain("start-below", says)
        });
        let take = if self.is_waiting(cx) {
            self.main_action(tr!("join.found.fetching"), window, cx)
                .calm(true)
        } else {
            self.main_action(tr!("join.found.take"), window, cx)
        };
        let page = StartPage::new(tr!("join.found.title"))
            .lead(tr!("join.found.text"))
            .facts(facts)
            .below(6., hint)
            .went_wrong(trouble)
            .action(take)
            .other(self.other_link("join.found.not_this", cx));
        StartFrame::new(Stage::Low, page)
    }

    /// The way to another link, in the words of the page.
    fn other_link(
        &self,
        words: &'static str,
        cx: &mut Context<Self>,
    ) -> crate::ui::ds::components::main_window::QuietVerb {
        let label = match words {
            "join.found.not_this" => tr!("join.found.not_this"),
            _ => tr!("join.which.paste_link"),
        };
        self.verb(
            "start-link",
            label,
            |view, _, cx| view.join_act(cx, other_link),
            cx,
        )
    }

    fn which(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let Some(join) = self.joins(cx) else {
            return self.link(window, cx);
        };
        let text = vm::list_text(join).unwrap_or_default();
        // One of the list is gone, so the others may be as well.
        let is_old = join.trouble() == Some(Stop::NoVault);
        let chosen = join.chosen();
        let rows: Vec<VaultRow> = (vm::rows(join, Local::now()).into_iter())
            .map(|row| VaultRow {
                name: row.vault,
                place: row.place.unwrap_or_default(),
                saved: row.saved,
            })
            .collect();
        let is_empty = rows.is_empty();
        let trouble = self.trouble(cx);
        let page = StartPage::new(tr!("join.which.title"))
            .with_a_list()
            .lead(text)
            .child(div().flex_none().child(SearchCapsule::new(
                "start-search",
                tr!("join.which.search"),
                &self.search,
            )))
            .child(div().flex_none().h(u(8.)));
        let page = if is_empty {
            page.below(
                12.,
                Hint::plain("start-nothing-fits", tr!("join.which.nothing_fits")),
            )
        } else {
            page.child(
                VaultRows::new(
                    "start-vaults",
                    tr!("join.which.title"),
                    rows,
                    chosen,
                    &self.vaults,
                    cx.processor(|view: &mut Self, n: usize, _, cx| view.choose_vault(n, cx)),
                )
                .has_keyboard(Self::is_focused(&self.search, window, cx)),
            )
        };
        let take = if self.is_waiting(cx) {
            self.main_action(tr!("join.found.fetching"), window, cx)
                .calm(true)
        } else {
            self.main_action(tr!("join.found.take"), window, cx)
                .why_not(is_empty.then(|| tr!("join.which.nothing_fits")))
        };
        let hint = trouble.clone().map(error).or_else(|| {
            (!is_empty).then(|| Hint::plain("start-below", tr!("join.which.copy_kept")))
        });
        let page = page
            .maybe_below(12., hint)
            .went_wrong(trouble)
            .action(take)
            .others(is_old.then(|| self.search_again(cx)))
            .other(self.other_link("join.which.paste_link", cx));
        StartFrame::new(Stage::Low, page)
    }

    fn account_verb(
        &self,
        label: SharedString,
        cx: &mut Context<Self>,
    ) -> crate::ui::ds::components::main_window::QuietVerb {
        self.verb(
            "start-account",
            label,
            |view, _, cx| view.join_act(cx, sign_in_anew),
            cx,
        )
    }

    fn search_again(
        &self,
        cx: &mut Context<Self>,
    ) -> crate::ui::ds::components::main_window::QuietVerb {
        self.verb(
            "start-again",
            tr!("join.which.none.again"),
            |view, _, cx| view.join_act(cx, Join::try_again),
            cx,
        )
    }

    fn nothing(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let text = (self.joins(cx).and_then(vm::list_text)).unwrap_or_default();
        let facts = StartFacts::new()
            .fact(
                tr!("join.which.none.link.title"),
                tr!("join.which.none.link.text"),
            )
            .fact(
                tr!("join.which.none.new.title"),
                tr!("join.which.none.new.text"),
            );
        let page = StartPage::new(tr!("join.which.none.title"))
            .lead(text)
            .facts(facts)
            .action(self.main_action(tr!("join.which.paste_link"), window, cx))
            .other(self.search_again(cx))
            .other(self.account_verb(tr!("join.no_access.use_another"), cx));
        beside(Snag::Nothing, page)
    }

    fn blocked(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let Some(blocked) = self.joins(cx).map(vm::blocked_page) else {
            return self.link(window, cx);
        };
        let page = StartPage::new(blocked.title).lead(blocked.text);
        let anew = tr!("join.blocked.sign_in_again");
        let page = match blocked.way {
            WayOn::Ask(letter) => {
                let label = if self.copied.is_some() {
                    tr!("join.code.copied")
                } else {
                    tr!("join.blocked.letter.copy")
                };
                let title = tr!("join.blocked.letter.title");
                page.keeps_its_title()
                    .child(Letter::new(title, letter.text, letter.facts))
                    .below(14., Hint::plain("start-then", tr!("join.blocked.then")))
                    .action(self.main_action(label, window, cx))
                    .other(self.account_verb(anew, cx))
            }
            WayOn::Try(rows) => {
                let facts = (rows.into_iter()).fold(StartFacts::new(), |facts, (title, text)| {
                    facts.fact(title, text)
                });
                page.facts(facts).action(self.main_action(anew, window, cx))
            }
        };
        StartFrame::new(Stage::Low, page)
    }

    fn no_access(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let Some(refused) = self.joins(cx).and_then(vm::no_access_page) else {
            return self.link(window, cx);
        };
        let mut facts = StartFacts::new()
            .fact(tr!("join.found.account"), refused.account)
            .second(tr!("join.no_access.other_account"));
        if let Some(organization) = refused.organization {
            facts = facts.fact(tr!("join.found.organization"), organization);
        }
        let on = if refused.needs_a_link {
            tr!("join.which.paste_link")
        } else {
            tr!("join.no_access.again")
        };
        let page = StartPage::new(refused.title)
            .lead(refused.text)
            .facts(facts)
            .action(self.main_action(on, window, cx))
            .other(self.account_verb(tr!("join.no_access.use_another"), cx));
        beside(Snag::NoAccess, page)
    }

    fn needs_a_link(&self, cx: &App) -> bool {
        let refused = self.joins(cx).and_then(vm::no_access_page);
        refused.is_some_and(|page| page.needs_a_link)
    }
}

fn beside(snag: Snag, page: StartPage) -> StartFrame {
    Stage::beside("join-ferris", snag, page)
}

/// Another account, or the same one once more.
fn sign_in_anew(join: &mut Join) -> Option<Ask> {
    join.sign_in_anew();
    None
}

/// Forgets the link, and is back where one is pasted.
fn other_link(join: &mut Join) -> Option<Ask> {
    join.other_link();
    None
}

fn error(says: SharedString) -> Hint {
    Hint::danger("start-error", says)
}
