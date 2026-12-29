//! "All at once" in "Differences": the page with one answer for all entries
//! that are still open, and what a press on it does.
//!
//! What it is about and what it says is worked out in
//! `ui::vm::main::differences`. Its answers count like those to one question:
//! only for what has stood on the screen for a moment.

use gpui::{
    AnyElement, ClickEvent, Context, IntoElement as _, ScrollHandle, WeakEntity, Window,
    prelude::FluentBuilder as _,
};

use super::differences::{Press, Stops};
use super::{MainView, on};
use crate::keepass::merge::Side;
use crate::tr;
use crate::ui::ds::components::main_window::{
    Answer, Answers, Edge, EntryColumn, EntryShape, HeldBlock, MoreBelow, QuietVerb,
};
use crate::ui::ds::components::security::{PageHead, SideNote, Tallies, Tally};
use crate::ui::vm::main::differences::Counted;

/// The page, while it is asked for. What it says over its answers can be longer
/// than there is room, and a verb on the line leads on then, as on the page
/// about one.
pub(super) fn page(
    main: &MainView,
    this: &WeakEntity<MainView>,
    shape: EntryShape,
    scroll: &ScrollHandle,
    edge: &Edge,
    stops: &Stops,
) -> Option<AnyElement> {
    let page = main.vm.all_at_once()?;
    let back = QuietVerb::new("differences-back", tr!("common.back"))
        .keys("escape")
        .edged()
        .on_click(on(this, |main, click: &ClickEvent, window, cx| {
            main.decide_later(click, window, cx);
        }));
    let title = page.title.clone();
    let head = PageHead::new("differences-title", shape, title).text(page.about.clone());
    let stays_open = page.stays_open.clone().map(|why| {
        let label = tr!("differences.at_once.open");
        SideNote::new("differences-stays-open", shape, label, why)
    });
    let two = page.answers.each_ref().map(|answer| {
        let (side, id) = match answer.side {
            Side::Local => (Side::Local, "differences-all-here"),
            Side::Remote => (Side::Remote, "differences-all-there"),
        };
        let drawn = Answer::new(id, answer.label.clone(), answer.says.clone());
        let drawn = match side {
            Side::Local => drawn.focus_handle(stops.first_answer.clone()),
            Side::Remote => drawn,
        };
        drawn.on_click(on(this, move |main, click: &ClickEvent, window, cx| {
            main.answer_all(side, click, window, cx)
        }))
    });
    let answers = Answers::new("differences-answers", shape, page.asks.clone(), two);
    let fate = if shape.narrow() {
        // One paragraph takes a line less than two.
        vec![page.fate.join(" ").into()]
    } else {
        page.fate.to_vec()
    };
    let more = MoreBelow::new(
        |_| {
            let words = tr!("differences.at_once.read_on");
            (words.clone(), words)
        },
        on(this, |main, click: &ClickEvent, window, cx| {
            main.press_in_question(Press::ReadOn, click, window, cx);
        }),
    );
    let main = this.clone();
    let more = more.when_gone(stops.more.clone(), move |window, cx| {
        let _ = main.update(cx, |main, cx| main.go_to_the_answers(window, cx));
    });
    let column = EntryColumn::new("main-differences", tr!("differences.name"), shape)
        .verbs([back.into_any_element()])
        .scroll(scroll)
        .edge(edge)
        .child(head)
        .child(tallies(shape, &page.kinds).edge(edge))
        .when_some(stays_open, |column, note| column.child(note.edge(edge)))
        .child(
            HeldBlock::new(edge, shape)
                .child(answers.fate(fate))
                .more(more),
        );
    Some(column.into_any_element())
}

/// How many there are of each kind.
pub(super) fn tallies(shape: EntryShape, kinds: &[Counted]) -> Tallies {
    let kinds = kinds.iter();
    let kinds = kinds.map(|kind| Tally::new(kind.number, kind.name.clone(), kind.why.clone()));
    Tallies::new("differences-kinds", shape, kinds)
}

impl MainView {
    /// Whether the page is on the screen, whose entries the list marks.
    pub(super) fn asks_about_all(&self) -> bool {
        self.page_is_on_screen() && self.vm.all_at_once().is_some()
    }

    /// The verb over the list. It answers nothing, and does nothing more once
    /// the page is there, so the keyboard goes on in the list.
    pub(super) fn ask_about_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asks_about_all() {
            return;
        }
        let opens = move |main: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            main.vm.ask_about_all();
            main.acted(window, cx);
            main.focus_list(window, cx);
        };
        self.close_menu(window, cx);
        self.leave_then(opens, window, cx);
    }

    /// One answer for all the page is about. What stays open is asked next, and
    /// the keyboard is on its row.
    pub(super) fn answer_all(
        &mut self,
        side: Side,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let began = self.began(click, cx).at;
        if !self.means_the_answers(began, window, cx) {
            self.back_to_the_list(click, window, cx);
            return;
        }
        let taken = self.vm.answering_all().map_or(0, |asked| {
            self.state.update(cx, |state, cx| {
                state.answer_differences(asked.vault, &asked.about, side, asked.stamp, cx)
            })
        });
        if taken == 0 {
            // The app took none of it, so the press was for nothing. What an
            // earlier one led to goes with it, as on the page about one.
            self.acted(window, cx);
            self.back_to_the_list(click, window, cx);
            return;
        }
        self.vm.all_are_answered();
        self.acted(window, cx);
        self.bring_the_row_into_view(window, cx);
        self.another_page_came(click);
    }
}
