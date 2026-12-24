//! The pages for a vault that somebody shares: the link, the sign-in at
//! Microsoft with its code, which vault it is, and the two pages for when it
//! does not work.
//!
//! What they say is decided in `ui::vm::join`. The browser opens once, after
//! somebody pressed the button that says so.

use std::time::{Duration, SystemTime};

use chrono::Local;
use gpui::{
    App, ClipboardItem, Context, IntoElement as _, ParentElement as _, Styled as _, Window, div,
};
use gpui_component::FocusableExt as _;
use gpui_component::input::Input;

use super::{StartView, below};
use crate::app::start::join::{Ask, Join, Page as JoinPage};
use crate::tr;
use crate::ui::ds::components::main_window::SearchCapsule;
use crate::ui::ds::components::start::{
    CodeKeys, Hint, LargeField, Letter, Stage, StartFacts, StartFrame, StartPage, VaultRow,
    VaultRows, WaitingLine,
};
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};
use crate::ui::vm::join::{self as vm, LinkSays};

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
                match code {
                    Some(code) if !code.has_expired => self.copy(code.code.to_string(), cx),
                    _ => self.join_act(cx, Join::sign_in),
                }
            }
            JoinPage::Found | JoinPage::Which => self.join_act(cx, Join::take),
            JoinPage::Nothing => self.join_act(cx, other_link),
            JoinPage::Blocked => {
                if let Some(letter) = self.joins(cx).map(|join| vm::blocked_page(join).to_copy()) {
                    self.copy(letter, cx);
                }
            }
            JoinPage::NoAccess => self.join_act(cx, Join::try_again),
        }
    }

    /// Nothing that is copied here is a secret: the code is for Microsoft's
    /// page and good for minutes, the letter is meant to be sent.
    fn copy(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.note_copied(cx);
    }

    /// The page Microsoft names, in the browser.
    pub(super) fn open_the_sign_in(&self, cx: &App) {
        let address = (self.joins(cx).and_then(Join::code)).map(|code| code.address.clone());
        if let Some(address) = address.filter(|address| address.starts_with("https://")) {
            cx.open_url(&address);
        }
    }

    /// Opens the browser when the code is there that somebody asked for on the
    /// page before, and keeps the clock of that page going.
    pub(super) fn code_follows(&mut self, cx: &mut Context<Self>) {
        let Some(join) = self.joins(cx) else {
            self.opens_browser = false;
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
        self.vaults.scroll_to_item(n);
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
            JoinPage::Found => self.found(window, cx),
            JoinPage::Which => self.which(window, cx),
            JoinPage::Nothing => self.nothing(window, cx),
            JoinPage::Blocked => self.blocked(window, cx),
            JoinPage::NoAccess => self.no_access(window, cx),
        }
    }

    /// What Microsoft did not do, on a page that has no better place for it.
    fn trouble(&self, cx: &App) -> Option<Hint> {
        let stop = self.joins(cx)?.trouble()?;
        Some(Hint::danger("start-error", vm::trouble(stop)))
    }

    fn is_waiting(&self, cx: &App) -> bool {
        self.joins(cx).is_some_and(Join::is_waiting)
    }

    /// The button of a page, or that an answer is on its way.
    fn asks(
        &self,
        label: gpui::SharedString,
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
        let field = Input::new(&self.link)
            .aria_label(tr!("join.link.label"))
            .appearance(false)
            .focus_ring(false)
            .px_0()
            .text_style(TextStyle::Identifier);
        let none = self.verb(
            "start-no-link",
            tr!("join.link.none"),
            |view, _, cx| view.join_act(cx, Join::no_link),
            cx,
        );
        let page = StartPage::new(tr!("join.link.title"))
            .lead(tr!("join.link.text"))
            .child(
                LargeField::new(tr!("join.link.label"), field)
                    .focused(Self::is_focused(&self.link, window, cx)),
            )
            .children(hint.map(|hint| below(14., hint)))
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
        let page = StartPage::new(tr!("join.sign_in.title"))
            .lead(text)
            .child(facts)
            .children(self.trouble(cx).map(|hint| below(14., hint)))
            .action(self.asks(tr!("join.sign_in.button"), window, cx));
        StartFrame::new(Stage::Low, page)
    }

    fn code(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let code = (self.joins(cx)).and_then(|join| vm::code_page(join, SystemTime::now()));
        let Some(code) = code else {
            return self.sign_in(window, cx);
        };
        let line = if code.has_expired {
            Hint::attention("start-over", code.valid.clone()).into_any_element()
        } else {
            WaitingLine::new(tr!("join.code.waiting"), code.valid.clone()).into_any_element()
        };
        let label = match (code.has_expired, self.copied.is_some()) {
            (true, _) => tr!("join.code.new"),
            (_, true) => tr!("join.code.copied"),
            _ => tr!("join.code.copy"),
        };
        let again = (!code.has_expired).then(|| {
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
        let page = StartPage::new(tr!("join.code.title"))
            .lead(code.text)
            .in_the_middle()
            .child(line)
            .action(self.main_action(label, window, cx))
            .others(again)
            .other(no);
        StartFrame::new(Stage::High, page)
            .scene(CodeKeys::new(tr!("join.code.name"), code.code).quiet(code.has_expired))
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
        if !found.place.is_empty() {
            facts = facts.fact(tr!("join.found.kept_in"), found.place);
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
        let hint = (self.trouble(cx)).unwrap_or_else(|| {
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
            .child(facts)
            .child(below(6., hint))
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
        let account = join.account().map(|account| account.address.clone());
        let chosen = join.chosen();
        let rows: Vec<VaultRow> = (vm::rows(join, Local::now()).into_iter())
            .map(|row| VaultRow {
                name: row.vault,
                place: row.place,
                saved: row.saved,
            })
            .collect();
        let is_empty = rows.is_empty();
        let trouble = self.trouble(cx);
        let page = StartPage::new(tr!("join.which.title"))
            .lead(tr!(
                "join.which.text",
                account = account.unwrap_or_default()
            ))
            .child(div().flex_none().child(SearchCapsule::new(
                "start-search",
                tr!("join.which.search"),
                &self.search,
            )))
            .child(div().flex_none().h(u(8.)));
        let page = if is_empty {
            page.child(below(
                12.,
                Hint::plain("start-nothing-fits", tr!("join.which.nothing_fits")),
            ))
        } else {
            page.child(VaultRows::new(
                "start-vaults",
                tr!("join.which.title"),
                rows,
                chosen,
                &self.vaults,
                cx.processor(|view: &mut Self, n: usize, _, cx| view.choose_vault(n, cx)),
            ))
        };
        let take = if self.is_waiting(cx) {
            self.main_action(tr!("join.found.fetching"), window, cx)
                .calm(true)
        } else {
            self.main_action(tr!("join.found.take"), window, cx)
                .why_not(is_empty.then(|| tr!("join.which.nothing_fits")))
        };
        let hint = trouble.or_else(|| {
            (!is_empty).then(|| Hint::plain("start-below", tr!("join.which.copy_kept")))
        });
        let page = page
            .children(hint.map(|hint| below(12., hint)))
            .action(take)
            .other(self.other_link("join.which.paste_link", cx));
        StartFrame::new(Stage::Low, page)
    }

    fn account_verb(
        &self,
        label: gpui::SharedString,
        cx: &mut Context<Self>,
    ) -> crate::ui::ds::components::main_window::QuietVerb {
        self.verb(
            "start-account",
            label,
            |view, _, cx| {
                view.join_act(cx, |join| {
                    join.sign_in_anew();
                    None
                });
            },
            cx,
        )
    }

    fn nothing(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let account = (self.joins(cx).and_then(Join::account))
            .map(|account| account.address.clone())
            .unwrap_or_default();
        let facts = StartFacts::new()
            .fact(
                tr!("join.which.none.link.title"),
                tr!("join.which.none.link.text"),
            )
            .fact(
                tr!("join.which.none.new.title"),
                tr!("join.which.none.new.text"),
            );
        let again = self.verb(
            "start-again",
            if self.is_waiting(cx) {
                tr!("join.waits")
            } else {
                tr!("join.which.none.again")
            },
            |view, _, cx| view.join_act(cx, Join::try_again),
            cx,
        );
        let page = StartPage::new(tr!("join.which.none.title"))
            .lead(tr!("join.which.none.text", account = account))
            .child(facts)
            .children(self.trouble(cx).map(|hint| below(14., hint)))
            .action(self.main_action(tr!("join.which.paste_link"), window, cx))
            .other(again)
            .other(self.account_verb(tr!("join.which.none.account"), cx));
        StartFrame::new(Stage::Low, page)
    }

    fn blocked(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let Some(blocked) = self.joins(cx).map(vm::blocked_page) else {
            return self.link(window, cx);
        };
        let letter = Letter::new(
            tr!("join.blocked.letter.title"),
            blocked.letter,
            blocked.facts,
        );
        let label = if self.copied.is_some() {
            tr!("join.code.copied")
        } else {
            tr!("join.blocked.letter.copy")
        };
        let page = StartPage::new(tr!("join.blocked.title"))
            .lead(blocked.text)
            .child(letter)
            .child(below(
                14.,
                Hint::plain("start-then", tr!("join.blocked.then")),
            ))
            .action(self.main_action(label, window, cx))
            .other(self.account_verb(tr!("join.blocked.sign_in_again"), cx));
        StartFrame::new(Stage::Low, page)
    }

    fn no_access(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let Some(join) = self.joins(cx) else {
            return self.link(window, cx);
        };
        let text = vm::no_access_text(join);
        let account = join.account().map(|account| account.address.clone());
        let organization = join.link().and_then(|link| link.organization());
        let mut facts = StartFacts::new();
        if let Some(account) = account {
            facts = facts
                .fact(tr!("join.found.account"), account)
                .second(tr!("join.no_access.other_account"));
        }
        if let Some(organization) = organization {
            facts = facts.fact(tr!("join.found.organization"), organization);
        }
        let page = StartPage::new(tr!("join.no_access.title"))
            .lead(text)
            .child(facts)
            .children(self.trouble(cx).map(|hint| below(14., hint)))
            .action(self.asks(tr!("join.no_access.again"), window, cx))
            .other(self.account_verb(tr!("join.no_access.use_another"), cx));
        StartFrame::new(Stage::Low, page)
    }
}

/// Forgets the link, and is back where one is pasted.
fn other_link(join: &mut Join) -> Option<Ask> {
    join.other_link();
    None
}
