//! How a [`Page`] looks. What it says is decided in `ui::vm::connect`.

use gpui::{
    Context, Div, InteractiveElement as _, ParentElement as _, SharedString, Styled as _, Window,
    div,
};
use gpui_component::input::InputContentType;

use super::ConnectView;
use crate::tr;
use crate::ui::ds::components::Ferris;
use crate::ui::ds::components::main_window::{
    EntryShape, MainAction, QuietVerb, SearchCapsule, VaultMark,
};
use crate::ui::ds::components::start::{
    CodeKeys, Doing, Heading, Hint, LargeField, Letter, Route, Stage, StartFacts, StartFrame,
    StartPage, Steps, VaultRow, VaultRows, WaitingLine, Way, Ways,
};
use crate::ui::ds::typography::u;
use crate::ui::vm::connect::{self as vm, Act, Block, Main, Page, WayOut};
use crate::ui::vm::join::{LinkSays, Row};
use crate::ui::widgets::secret_input::{Secret, SecretInput};

/// Between a line and what stands above it. Facts have room of their own below
/// the last one.
const BETWEEN: f32 = 12.;
const BELOW_FACTS: f32 = 3.;
/// A way has air of its own below its words, and in the lowest window more of it
/// would hide what follows.
const BELOW_WAYS: f32 = 0.;
/// Between a line and the button, on top of the 8 that every page has there.
const BELOW_A_LINE: f32 = 4.;

/// Between the search and the list, which has room of its own above its first line.
const BELOW_THE_SEARCH: f32 = 8.;

/// Ferris asleep, as wide as over the field for a password.
const ASLEEP: f32 = 200.;

impl ConnectView {
    pub(super) fn frame(&mut self, window: &mut Window, cx: &mut Context<Self>) -> StartFrame {
        let page = match (&self.quiet, &self.drawn) {
            (Some(_), Some(before)) => before.clone(),
            _ => self.page(self.pointed_at(window), cx),
        };
        self.drawn = Some(page.clone());
        let about = page.stage.clone();
        let is_wrong = page.is_wrong;
        let way_out = page.way_out;
        let name = self.facts.as_ref().map(|facts| facts.name.clone());
        let has_foot = page.main.is_some();
        // The picture of the way goes before a step is out of view.
        let needs_the_room = matches!(about, vm::Stage::Route(_)) && has_foot && page.has_steps();
        let needs_the_room = needs_the_room && {
            let sheet = self.sheet(page.clone(), window, cx);
            !Stage::Way.has_room_over(sheet, window, cx)
        };
        let sheet = self.sheet(page, window, cx);
        let frame = match about {
            vm::Stage::Low => StartFrame::new(Stage::Low, sheet),
            vm::Stage::Route(_) if needs_the_room => StartFrame::new(Stage::Low, sheet),
            vm::Stage::Route(route) => {
                let stage = if has_foot { Stage::Way } else { Stage::Rest };
                StartFrame::new(stage, sheet).scene(way(route))
            }
            vm::Stage::Code(letters) => StartFrame::new(Stage::Code, sheet)
                .scene(CodeKeys::new(tr!("join.code.name"), letters)),
            vm::Stage::Asleep => StartFrame::new(Stage::Asleep, sheet)
                .scene(Ferris::asleep().on_the_ground().width(ASLEEP)),
            vm::Stage::Beside(snag) => Stage::beside("connect-ferris", snag, sheet),
        };
        let frame = frame
            .still(is_wrong)
            .about(VaultMark::own(), name.unwrap_or_default());
        match way_out {
            Some(way @ WayOut::Back) => frame.back(
                tr!("common.back"),
                cx.listener(move |view, _, window, cx| view.goes_out(way, window, cx)),
            ),
            Some(way @ WayOut::Cancel) => frame.cancel(
                tr!("connect.cancel"),
                cx.listener(move |view, _, window, cx| view.goes_out(way, window, cx)),
            ),
            None => frame,
        }
    }

    /// The way that somebody points at, with the pointer or with the keys.
    pub(super) fn pointed_at(&self, window: &Window) -> Option<Act> {
        let by_key = window.last_input_was_keyboard();
        let ways = [Act::ICloudDrive, Act::OneDrive];
        let focused = self.ways.iter().position(|way| way.is_focused(window));
        let focused = focused.filter(|_| by_key).map(|at| ways[at]);
        focused.or(self.points_at)
    }

    fn sheet(&self, page: Page, window: &Window, cx: &mut Context<Self>) -> StartPage {
        let has_steps = page.has_steps();
        let mut sheet = StartPage::new(page.title);
        if let Some(lead) = page.lead {
            sheet = sheet.lead(lead);
        }
        if let Some(strong) = page.strong {
            sheet = sheet.strong(&strong);
        }
        sheet = match page.blocks.as_slice() {
            [Block::Waiting(..)] => sheet.in_the_middle(),
            _ if has_steps => sheet.with_steps(),
            [Block::List(_), ..] => sheet.with_a_list(),
            [Block::Facts(_), ..] => sheet.with_facts(),
            _ => sheet,
        };
        let mut above = BETWEEN;
        let below = page.main.as_ref().map_or(0., |_| BELOW_A_LINE);
        let line = |hint: Hint| {
            let hint = div()
                .debug_selector(|| "fp-connect-line".into())
                .child(hint);
            div().pb(u(below)).child(hint)
        };
        let why_not = page.main.as_ref().and_then(|main| main.why_not.clone());
        for (n, block) in page.blocks.into_iter().enumerate() {
            let then = match block {
                Block::Facts(_) => BELOW_FACTS,
                Block::Ways(_) => BELOW_WAYS,
                _ => BETWEEN,
            };
            sheet = match block {
                Block::Heading(words) => sheet.child(Heading::new(words)),
                Block::Ways(ways) => sheet.child(self.choices(ways, cx)),
                Block::Facts(all) => sheet.facts(facts(all)),
                Block::Steps(steps) => sheet.steps(self.steps(steps, cx)),
                Block::Doing(steps, done) => sheet.child(Doing::new(steps, done)),
                Block::Waiting(waits, left) => sheet.child(WaitingLine::new(waits, left)),
                Block::Letter(letter) => sheet.child(Letter::new(
                    tr!("join.blocked.letter.title"),
                    letter.text,
                    letter.facts,
                )),
                Block::Password(wrong) => self.password(sheet, wrong, line, window, cx),
                Block::Link(says) => {
                    let label = tr!("join.link.label");
                    let field = LargeField::plain(label, &self.fields.link)
                        .focused(Self::has_the_caret(&self.fields.link, window, cx));
                    let hint = what_is_known(says.clone()).map(line);
                    let sheet = sheet.child(field).maybe_below(above, hint);
                    sheet.went_wrong(what_is_wrong(says))
                }
                Block::List(rows) => self.list(sheet, rows, window, cx),
                Block::Small(words) => {
                    sheet.below(above, line(Hint::plain(("connect-small", n), words)))
                }
                Block::Attention(words) => {
                    // See `Page::pressed_too_soon`.
                    let answers = why_not.clone().filter(|why_not| *why_not == words);
                    let hint = Hint::attention(("connect-attention", n), words);
                    let sheet = sheet.below(above, line(hint));
                    match answers {
                        Some(why_not) => sheet.went_wrong(Some(why_not)),
                        None => sheet,
                    }
                }
            };
            above = then;
        }
        let Some(main) = page.main else {
            return sheet.ends_with_its_words();
        };
        let others = page.others.into_iter();
        let others: Vec<_> = others
            .map(|(act, label)| self.verb(act, label, cx))
            .collect();
        sheet
            .action(self.main_action(main, window, cx))
            .others(others)
    }

    fn password(
        &self,
        sheet: StartPage,
        wrong: Option<SharedString>,
        line: impl Fn(Hint) -> Div,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> StartPage {
        let label = tr!("connect.already.closed.label");
        let field = &self.fields.password;
        let pasted = SecretInput::turned_away(field, Secret::Password, cx);
        let pasted = pasted.map(|words| line(Hint::attention("connect-pasted", words)));
        let input = SecretInput::new(field, true, Some(InputContentType::Password))
            .name(label.clone())
            .framed_elsewhere_in(LargeField::TEXT);
        let field = LargeField::new(label, input)
            .focused(Self::has_the_caret(field, window, cx))
            .error(wrong.is_some());
        let others_may_listen = self.fields.is_unguarded.then(|| {
            let words = tr!("lock.secure_input_refused");
            line(Hint::attention("connect-unguarded", words))
        });
        let says = wrong.clone();
        let says = says.map(|wrong| line(Hint::danger("connect-wrong", wrong)));
        sheet
            .child(field)
            .maybe_below(BETWEEN, others_may_listen)
            .maybe_below(BETWEEN, says)
            .maybe_below(BETWEEN, pasted)
            .went_wrong(wrong)
    }

    fn list(
        &self,
        sheet: StartPage,
        rows: Vec<Row>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> StartPage {
        let search = SearchCapsule::new(
            "connect-search",
            tr!("join.which.search"),
            &self.fields.search,
        );
        let sheet = sheet
            .child(div().flex_none().child(search))
            .child(div().flex_none().h(u(BELOW_THE_SEARCH)));
        if rows.is_empty() {
            return sheet;
        }
        let rows = rows.into_iter().map(|row| VaultRow {
            name: row.vault,
            place: row.place.unwrap_or_default(),
            saved: row.saved,
        });
        let chosen = self.join(cx).map_or(0, |join| join.chosen());
        let choose =
            cx.processor(|view: &mut Self, n: usize, _, cx| view.chooses_in_the_list(n, cx));
        let title = tr!("join.which.title");
        let list = &self.fields.list;
        let rows = VaultRows::new(
            "connect-vaults",
            title,
            rows.collect(),
            chosen,
            list,
            choose,
        );
        sheet.child(rows.has_keyboard(Self::has_the_caret(&self.fields.search, window, cx)))
    }

    fn main_action(&self, main: Main, window: &Window, cx: &mut Context<Self>) -> MainAction {
        let act = main.act;
        let has_copied = act.is_some_and(|act| self.has_copied(act));
        let label = match has_copied {
            true => tr!("join.code.copied"),
            false => main.label,
        };
        let is_calm = act.is_none() || !main.has_return || !window.is_window_active();
        // A press that began on the button of another page is none on this one.
        let id = act.map_or("connect-waits".into(), name_of);
        let action = MainAction::new(id, EntryShape::default(), label);
        let action = action.calm(is_calm).why_not(main.why_not);
        action.on_click(cx.listener(move |view, _, window, cx| {
            if let Some(act) = act {
                view.run(act, window, cx);
            }
        }))
    }

    fn verb(&self, act: Act, label: SharedString, cx: &mut Context<Self>) -> QuietVerb {
        let label = match self.has_copied(act) {
            true => tr!("join.code.copied"),
            false => label,
        };
        QuietVerb::new(name_of(act), label)
            .on_click(cx.listener(move |view, _, window, cx| view.run(act, window, cx)))
    }

    fn choices(&self, ways: Vec<vm::Way>, cx: &mut Context<Self>) -> Ways {
        let ways = ways.into_iter().zip(1..).zip(&self.ways);
        Ways::new(ways.map(|((way, key), focus)| {
            let act = way.act;
            Way::new(
                key,
                way.name,
                cx.listener(move |view, _, window, cx| view.run(act, window, cx)),
            )
            .text(way.about)
            .focus(focus)
            .on_hover(cx.listener(move |view, over: &bool, _, cx| {
                if *over {
                    view.points_at = Some(act);
                } else if view.points_at == Some(act) {
                    view.points_at = None;
                }
                cx.notify();
            }))
        }))
    }

    fn steps(&self, steps: Vec<vm::Step>, cx: &mut Context<Self>) -> Steps {
        steps.into_iter().fold(Steps::new(), |all, step| {
            let mut all = all.step(step.says);
            if let Some(file) = step.file {
                all = all.file(file);
            }
            if let Some(second) = step.second {
                all = all.second(second);
            }
            match step.does {
                Some((act, label)) => all.verb(self.verb(act, label, cx)),
                None => all,
            }
        })
    }
}

/// What a link that somebody has pasted leads to, or why it is none.
fn what_is_known(says: LinkSays) -> Option<Hint> {
    Some(match says {
        LinkSays::Nothing => return None,
        LinkSays::PointsTo(what) => Hint::good("connect-link", what),
        LinkSays::Odd { said, what_helps } => {
            Hint::attention_to("connect-link", said, None).then(what_helps)
        }
        LinkSays::Trouble(what) => Hint::danger("connect-link", what),
    })
}

/// The end of the page says it, and has to come into view.
fn what_is_wrong(says: LinkSays) -> Option<SharedString> {
    match says {
        LinkSays::Nothing | LinkSays::PointsTo(_) => None,
        LinkSays::Odd { said, .. } => Some(said),
        LinkSays::Trouble(what) => Some(what),
    }
}

/// What a button is for, whatever it is called and wherever it stands.
fn name_of(act: Act) -> SharedString {
    format!("connect-{act:?}").into()
}

fn way(route: vm::Route) -> Route {
    let says = route.says();
    let way = Route::new(says, tr!("connect.route.this_mac"), route.first);
    let way = match route.place {
        Some(place) => way.place(place, route.is_there),
        None => way,
    };
    match route.second {
        Some(leg) => way.others(leg, tr!("connect.route.other_macs")),
        None => way,
    }
}

fn facts(facts: Vec<vm::Fact>) -> StartFacts {
    facts.into_iter().fold(StartFacts::new(), |all, fact| {
        let mut all = all.fact(fact.name, fact.says);
        if fact.is_a_file {
            all = all.is_a_file();
        }
        match fact.second {
            Some(second) => all.second(second),
            None => all,
        }
    })
}
