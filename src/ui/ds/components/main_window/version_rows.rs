//! The earlier versions of an entry, one below the other: when each was made,
//! and what was different in the one after it.
//!
//! The day stands where labels stand, once for all versions of one day, and
//! what somebody looks for starts on the axis, behind the time. A row opens
//! its version. Over them stands the entry as it is, which opens nothing.
//!
//! The rows are one stop for Tab. The caller keeps a focus handle for each of
//! them and says which one is the stop; the arrow keys go from one to the
//! next.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, Div, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, RenderOnce, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, accesskit, div,
    prelude::FluentBuilder as _, px,
};

use super::super::button::voiceover_press;
use super::super::settings::InView;
use super::EntryShape;
use super::axis::{Hairline, REACH, label, line};
use super::control::{QuietVerb, inner_ring, keep_press};
use super::nodes::spoken;
use super::prose::prose;
use super::sidebar::moved;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};

/// The line of the text in a row, in points.
const TEXT: f32 = TextStyle::Body.line_height();

/// The height of a row, in points.
const ROW: f32 = 36.;

/// One version.
pub struct VersionRow {
    /// What the version is to its entry, which stays when the words change.
    pub number: usize,
    /// "today", "10/28/2026". The row under one with the same day leaves it
    /// out.
    pub day: SharedString,
    pub time: Option<SharedString>,
    /// What was different in the version after it.
    pub what: SharedString,
    /// All of it for VoiceOver.
    pub says: SharedString,
    /// The same handle for the same row in every frame.
    pub focus: FocusHandle,
}

/// The entry as it is, in the words of [`VersionRow`].
pub struct NowRow {
    pub day: SharedString,
    pub time: Option<SharedString>,
    pub what: SharedString,
    pub says: SharedString,
}

type OnOpen = Rc<dyn Fn(usize, &ClickEvent, &mut Window, &mut App)>;
type OnPress = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type OnMove = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// The list of them.
#[derive(IntoElement)]
pub struct VersionRows {
    id: ElementId,
    shape: EntryShape,
    name: SharedString,
    heads: [SharedString; 2],
    now: Option<NowRow>,
    rows: Vec<VersionRow>,
    stop: usize,
    left_out: Option<(SharedString, QuietVerb)>,
    page: ScrollHandle,
    on_open: Option<OnOpen>,
    on_move: Option<OnMove>,
}

impl VersionRows {
    /// `name` is what VoiceOver calls the list. `heads` stand over the days
    /// and over what was different, and `page` is what the list scrolls in.
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        name: impl Into<SharedString>,
        heads: [SharedString; 2],
        page: &ScrollHandle,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            name: name.into(),
            heads,
            now: None,
            rows: Vec::new(),
            stop: 0,
            left_out: None,
            page: page.clone(),
            on_open: None,
            on_move: None,
        }
    }

    /// The first line, which is no version.
    pub fn now(mut self, now: NowRow) -> Self {
        self.now = Some(now);
        self
    }

    pub fn rows(mut self, rows: impl IntoIterator<Item = VersionRow>) -> Self {
        self.rows = rows.into_iter().collect();
        self
    }

    /// The place of the row that Tab comes to.
    pub fn stop(mut self, at: usize) -> Self {
        self.stop = at;
        self
    }

    /// The last line, for a list that is longer: how many older ones there
    /// are, and the verb that shows more of them.
    pub fn left_out(mut self, words: impl Into<SharedString>, verb: QuietVerb) -> Self {
        self.left_out = Some((words.into(), verb));
        self
    }

    /// Runs with the number of a version: a click on it, Return or Space.
    pub fn on_open(
        mut self,
        handler: impl Fn(usize, &ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open = Some(Rc::new(handler));
        self
    }

    /// Runs with the place of the row that an arrow key has given the focus.
    pub fn on_move(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_move = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for VersionRows {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let shape = self.shape;
        let stacked = shape.stacked();
        let count = self.rows.len();
        let stop = self.stop.min(count.saturating_sub(1));
        // Every row keeps the room of the longest time, so that the words of
        // all of them start at one place.
        let now = self.now.as_ref().and_then(|now| now.time.clone());
        let times = self.rows.iter().filter_map(|row| row.time.clone());
        let times = times.chain(now);
        let longest = times.max_by_key(|time| time.chars().count());
        let time_room = move |time: Option<SharedString>| {
            div()
                .relative()
                .flex_none()
                .whitespace_nowrap()
                .font_features(tabular_figures())
                .children(longest.clone().map(|time| div().invisible().child(time)))
                .children(time.map(|time| div().absolute().top_0().left_0().child(time)))
        };
        let [when, what] = self.heads;
        let head = |words: SharedString| {
            div()
                .text_style(TextStyle::Caption)
                .text_color(colors.text_secondary.hsla)
                .child(words)
        };
        let heads = line(
            shape,
            (!stacked).then(|| head(when)),
            0.,
            div()
                .flex()
                .gap(u(dimension::SPACE_12))
                .pb(u(dimension::SPACE_4))
                .when(!stacked, |this| {
                    this.child(time_room(None).text_style(TextStyle::Body).h(px(0.)))
                })
                .child(head(what)),
            Hairline::None,
            cx,
        );
        // The text starts so far down that one line stands in the middle of the
        // row, and a second one makes the row higher.
        let above = (ROW - TEXT) / 2.;
        let row_of = move || {
            div()
                .relative()
                .flex()
                .w_full()
                .min_h(u(ROW - 1.))
                .py(u(above - 0.5))
        };
        let words_of = || div().relative().flex().w_full().gap(u(dimension::SPACE_12));
        // In a narrow entry the day stands in the row itself, over the words,
        // so that the ring and the light of the pointer go around both.
        let day_over = move |day: &SharedString| {
            let day = stacked.then(|| label(shape, day.clone()));
            day.map(|day| day.relative().text_color(colors.text_secondary.hsla))
        };
        let day_of = move |day: &SharedString, time: &Option<SharedString>| match time {
            Some(time) if stacked => format!("{day}, {time}").into(),
            _ => day.clone(),
        };
        let to_the_day = (ROW - TextStyle::Callout.line_height()) / 2. + 0.5;
        let in_line = |day: Option<SharedString>, row: Div, cx: &App| {
            if stacked {
                let lined = div().w_full().border_t_1();
                return lined.border_color(colors.entry_line.hsla).child(row);
            }
            let day = day.map(|day| label(shape, day));
            line(shape, day, to_the_day, row, Hairline::Above, cx)
        };
        let mut day_before: Option<SharedString> = None;
        let before = usize::from(self.now.is_some());
        let now = self.now.map(|now| {
            let day = day_of(&now.day, &now.time);
            day_before = Some(now.day);
            let row = row_of()
                .debug_selector(|| "fp-version-now".into())
                .text_color(colors.text_secondary.hsla)
                .flex_col()
                .children(day_over(&day))
                .child(
                    words_of()
                        .when(!stacked, |this| this.child(time_room(now.time)))
                        .child(
                            prose(now.what)
                                .debug_selector(|| "fp-version-now-what".into())
                                .flex_1()
                                .min_w(px(0.)),
                        ),
                );
            let row = row
                .id((self.id.clone(), "now"))
                .role(Role::ListItem)
                .aria_label(now.says)
                .aria_position_in_set(1)
                .aria_size_of_set(before + count);
            in_line(Some(day), div().child(spoken(row)), cx)
        });
        let handles: Vec<FocusHandle> = self.rows.iter().map(|row| row.focus.clone()).collect();
        let rows: Vec<_> = self
            .rows
            .into_iter()
            .enumerate()
            .map(|(at, row)| {
                let is_new_day = day_before.as_ref() != Some(&row.day);
                day_before = Some(row.day.clone());
                let day = day_of(&row.day, &row.time);
                let ringed = row.focus.is_focused(window) && window.last_input_was_keyboard();
                let number = row.number;
                let open = self.on_open.clone();
                let opens: OnPress = Rc::new(move |click, window, cx| {
                    if let Some(open) = &open {
                        open(number, click, window, cx);
                    }
                });
                let hover = colors.bg_entry_hover.hsla;
                let light = div()
                    .absolute()
                    .top(px(1.))
                    .bottom(px(1.))
                    .left(px(-REACH))
                    .right(px(-REACH))
                    .rounded(px(dimension::RADIUS_MD))
                    .group_hover("fp-version", move |style| style.bg(hover));
                let words = words_of()
                    .when(!stacked, |this| {
                        this.child(time_room(row.time).text_color(colors.text_secondary.hsla))
                    })
                    .child(
                        prose(row.what)
                            .debug_selector(|| "fp-version-what".into())
                            .flex_1()
                            .min_w(px(0.))
                            // Three names and how many more, in the narrowest
                            // window and the longer language.
                            .line_clamp(3)
                            .text_ellipsis(),
                    )
                    .child(
                        div().flex().flex_none().h(u(TEXT)).items_center().child(
                            glyph(FpIcon::ChevronRight, IconSize::Chip12)
                                .text_color(colors.text_secondary.hsla),
                        ),
                    );
                let body = row_of()
                    .debug_selector(move || format!("fp-version-{at}"))
                    .group("fp-version")
                    .flex_col()
                    .child(light)
                    .children(day_over(&day))
                    .child(words)
                    .children(ringed.then(|| {
                        inner_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_MD))
                            .top_0()
                            .left(px(-REACH))
                            .bottom_0()
                            .right(px(-REACH))
                    }));
                let click = opens.clone();
                let id = ElementId::from((self.id.clone(), number.to_string()));
                let button = keep_press(
                    body.id(id.clone())
                        .role(Role::ListItem)
                        .aria_label(row.says)
                        .aria_position_in_set(before + at + 1)
                        .aria_size_of_set(before + count)
                        .track_focus(&row.focus.clone().tab_stop(at == stop)),
                    row.focus,
                )
                .cursor_pointer()
                .on_a11y_action(accesskit::Action::Click, voiceover_press(opens))
                .on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    click(event, window, cx);
                });
                let day = is_new_day.then_some(day);
                let drawn = in_line(day, div().child(spoken(button)), cx);
                InView::new((id, "in view"), &self.page, drawn)
            })
            .collect();
        let left_out = self.left_out.map(|(words, verb)| {
            let row = row_of()
                .debug_selector(|| "fp-versions-left-out".into())
                .text_color(colors.text_secondary.hsla)
                .gap(u(dimension::SPACE_12))
                .child(prose(words).flex_1().min_w(px(0.)))
                .child(
                    // The word of a verb ends at the edge and not its box,
                    // and the box does not make the row higher.
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .h(u(TEXT))
                        .mr(u(-dimension::SPACE_8))
                        .child(verb),
                );
            in_line(None, div().child(row), cx)
        });
        let on_move = self.on_move;
        spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-versions".into())
                .role(Role::List)
                .aria_label(self.name)
                .on_key_down(move |press: &KeyDownEvent, window, cx| {
                    let stroke = &press.keystroke;
                    let at = handles.iter().position(|focus| focus.is_focused(window));
                    let to = at.and_then(|at| moved(&stroke.key, at, handles.len()));
                    let Some(to) = to.filter(|_| !stroke.modifiers.modified()) else {
                        return;
                    };
                    window.focus(&handles[to], cx);
                    if let Some(on_move) = &on_move {
                        on_move(to, window, cx);
                    }
                    cx.stop_propagation();
                }),
        )
        .flex()
        .flex_col()
        .w_full()
        .text_style(TextStyle::Body)
        .child(heads)
        .children(now)
        .children(rows)
        .children(left_out)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::{Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext};

    use super::super::FieldLine;
    use super::super::nodes::heard;
    use super::*;
    use crate::ui::ds::components::probe;

    const DAYS: [(&str, Option<&str>, &str); 4] = [
        ("today", Some("10:39"), "Password"),
        ("today", Some("8:05"), "Password and website"),
        ("10/28/2026", Some("16:10"), "Notes"),
        ("no date", None, "Customer number"),
    ];

    /// Later on the day of the first version.
    fn now() -> NowRow {
        NowRow {
            day: "today".into(),
            time: Some("17:05".into()),
            what: "Current version".into(),
            says: "Current version, today, 17:05".into(),
        }
    }

    fn rows(focus: &[FocusHandle]) -> Vec<VersionRow> {
        let rows = DAYS.iter().zip(focus).enumerate();
        rows.map(|(number, ((day, time, what), focus))| VersionRow {
            number,
            day: (*day).into(),
            time: time.map(Into::into),
            what: (*what).into(),
            says: format!("{day}: {what}").into(),
            focus: focus.clone(),
        })
        .collect()
    }

    type Opened = Rc<RefCell<Vec<usize>>>;

    /// The list in a page of this width, over the line of a field.
    fn list(
        cx: &mut TestAppContext,
        width: f32,
        points: f32,
    ) -> (&mut VisualTestContext, Opened, Vec<FocusHandle>) {
        let focus: Vec<_> = DAYS
            .iter()
            .map(|_| cx.update(|cx| cx.focus_handle()))
            .collect();
        let opened = Opened::default();
        let (handles, open) = (focus.clone(), opened.clone());
        let page = ScrollHandle::new();
        let cx = probe::window(cx, move |window, _| {
            window.set_rem_size(px(points));
            let shape = EntryShape::for_width(px(width), px(points));
            let open = open.clone();
            let list = VersionRows::new(
                "versions",
                shape,
                "Earlier versions",
                ["As of".into(), "Changed after that".into()],
                &page,
            )
            .now(now())
            .rows(rows(&handles))
            .on_open(move |number, _, _, _| open.borrow_mut().push(number))
            .left_out("2 older ones", QuietVerb::new("more", "Show more"));
            div()
                .debug_selector(|| "whole".into())
                .ml(px(20.))
                .w(px(width - 2. * shape.margin() * points / 13.))
                .child(FieldLine::text("field", shape, "User", "nora"))
                .child(list)
                .into_any_element()
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (cx, opened, focus)
    }

    #[track_caller]
    fn at(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
        cx.debug_bounds(selector).expect("on the screen")
    }

    /// The rows start and end where the line of a field does, and are as high
    /// as each other. The words of all of them start at one place, and the
    /// days end where the labels end.
    #[gpui::test]
    fn the_rows_keep_to_the_axis(cx: &mut TestAppContext) {
        for points in [13., 15.] {
            for width in [900., 620., 540.] {
                let (cx, ..) = list(cx, width, points);
                let case = format!("{width} at {points}");
                let whole = at(cx, "whole");
                let value = at(cx, "fp-field-value");
                let rows = [
                    "fp-version-now",
                    "fp-version-0",
                    "fp-version-1",
                    "fp-version-2",
                    "fp-version-3",
                    "fp-versions-left-out",
                ]
                .map(|row| at(cx, row));
                let label = at(cx, "fp-label User");
                for row in rows {
                    assert_eq!(row.left(), value.left(), "{case}: the axis");
                    assert_eq!(row.right(), whole.right(), "{case}: the edge");
                    assert_eq!(row.size.height, rows[0].size.height, "{case}: the height");
                }
                let steps = [0, 1, 2, 3, 4].map(|at| rows[at + 1].top() - rows[at].top());
                assert_eq!(steps, [steps[0]; 5], "{case}: one step");
                for day in ["fp-label today", "fp-label 10/28/2026", "fp-label no date"] {
                    assert_eq!(at(cx, day).right(), label.right(), "{case}: {day}");
                }
                let today = at(cx, "fp-label today");
                assert!(today.top() < rows[0].bottom(), "{case}: a day stands once");
                // The box of a label goes on below its text.
                let day = at(cx, "fp-label 10/28/2026").top();
                let unit = cx.update(|window, _| u(1.).to_pixels(window.rem_size()));
                let day = day + unit * (TextStyle::Callout.line_height() / 2.);
                let off = day - rows[3].center().y;
                assert!(
                    off.abs() <= px(1.),
                    "{case}: the day is level with its row, not {off:?}"
                );
            }
        }
    }

    /// Whichever line has the longest time, the words keep clear of it.
    #[gpui::test]
    fn the_longest_time_says_where_the_words_start(cx: &mut TestAppContext) {
        let mut starts = |time: &'static str| {
            let focus = cx.update(|cx| cx.focus_handle());
            let page = ScrollHandle::new();
            let cx = probe::window(cx, move |_, _| {
                let mut row = rows(std::slice::from_ref(&focus)).remove(0);
                row.time = Some(time.into());
                VersionRows::new(
                    "versions",
                    EntryShape::default(),
                    "Earlier versions",
                    ["As of".into(), "Changed after that".into()],
                    &page,
                )
                .now(now())
                .rows([row])
                .into_any_element()
            });
            ["fp-version-now-what", "fp-version-what"].map(|words| at(cx, words).left())
        };
        let longest = starts("17:05");
        assert_eq!(longest[0], longest[1]);
        assert_eq!(starts("8:05"), longest);
    }

    /// With large text in a small window a label stands over its value, and
    /// so does the day.
    #[gpui::test]
    fn a_narrow_page_puts_the_day_over_the_words(cx: &mut TestAppContext) {
        let (cx, ..) = list(cx, 300., 13.);
        let whole = at(cx, "whole");
        for row in ["fp-version-now", "fp-version-0", "fp-version-3"] {
            let row = at(cx, row);
            assert_eq!((row.left(), row.right()), (whole.left(), whole.right()));
        }
        let row = at(cx, "fp-version-3");
        let (day, words) = (at(cx, "fp-label no date"), at(cx, "fp-version-what"));
        assert!(day.bottom() <= words.top());
        assert_eq!(day.top() - row.top(), row.bottom() - words.bottom());
        let (above, below) = (at(cx, "fp-version-1"), at(cx, "fp-version-2"));
        assert_eq!(
            above.bottom() + px(1.),
            below.top(),
            "the hairline and no more"
        );
    }

    /// What was changed takes the lines it needs and is not cut at the side:
    /// GPUI lets the rest of a text run out of the last line it may have.
    #[gpui::test]
    fn what_was_changed_is_not_cut(cx: &mut TestAppContext) {
        const LONG: &str = "The name of a field that somebody has written with very many words, and every one of them is changed, and one more";
        let lines = |cx: &mut TestAppContext, what: &'static str| {
            let focus = cx.update(|cx| cx.focus_handle());
            let page = ScrollHandle::new();
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                let row = VersionRow {
                    number: 0,
                    day: "Oct 21, 2025".into(),
                    time: Some("10:51 AM".into()),
                    what: what.into(),
                    says: what.into(),
                    focus: focus.clone(),
                };
                let shape = EntryShape::for_width(px(360.), px(13.));
                let list = VersionRows::new(
                    "versions",
                    shape,
                    "Earlier versions",
                    ["As of".into(), "Changed after that".into()],
                    &page,
                );
                div()
                    .w(px(325.))
                    .child(list.rows(vec![row]))
                    .into_any_element()
            });
            (at(cx, "fp-version-what").size.height / px(TEXT)).round()
        };
        assert_eq!(lines(cx, "Password"), 1.);
        assert_eq!(lines(cx, "Password, User name, Notes and 1 more"), 3.);
        assert_eq!(lines(cx, LONG), 3.);
    }

    #[gpui::test]
    fn a_click_and_return_open_the_version_of_the_row(cx: &mut TestAppContext) {
        let (cx, opened, focus) = list(cx, 620., 13.);
        for (row, came) in [("fp-version-now", &[][..]), ("fp-version-1", &[1])] {
            let middle = at(cx, row).center();
            cx.simulate_click(middle, Modifiers::default());
            assert_eq!(*opened.borrow(), came, "a click on {row}");
        }
        cx.simulate_keystrokes("tab");
        cx.update(|window, cx| window.focus(&focus[0], cx));
        cx.simulate_keystrokes("up");
        heard::press(cx, "enter");
        assert_eq!(*opened.borrow(), [1, 0], "no key goes above the versions");
        cx.simulate_keystrokes("down down up end home end");
        heard::press(cx, "enter");
        assert_eq!(
            *opened.borrow(),
            [1, 0, 3],
            "the keyboard is on the last row"
        );
        cx.simulate_keystrokes("down");
        heard::press(cx, "space");
        assert_eq!(*opened.borrow(), [1, 0, 3, 3], "and stays there");
    }

    /// Tab comes to one row of the list and not to each of them.
    #[gpui::test]
    fn the_list_is_one_stop(cx: &mut TestAppContext) {
        let (cx, _, focus) = list(cx, 620., 13.);
        let mut stops = Vec::new();
        for _ in 0..8 {
            cx.update(|window, cx| window.focus_next(cx));
            let at = cx.update(|window, _| focus.iter().position(|it| it.is_focused(window)));
            stops.extend(at);
        }
        stops.dedup();
        assert_eq!(stops.first(), Some(&0));
        assert!(stops.iter().all(|at| *at == 0), "no other row");
    }

    /// VoiceOver reads a list, and each row in one piece with its day, also
    /// where the eye finds the day only in the row above.
    #[gpui::test]
    fn voiceover_reads_each_row_with_its_day(cx: &mut TestAppContext) {
        let focus: Vec<_> = DAYS
            .iter()
            .map(|_| cx.update(|cx| cx.focus_handle()))
            .collect();
        let page = ScrollHandle::new();
        let said = heard::of(cx, move |_, _| {
            VersionRows::new(
                "versions",
                EntryShape::default(),
                "Earlier versions",
                ["As of".into(), "Changed after that".into()],
                &page,
            )
            .now(now())
            .rows(rows(&focus))
            .on_open(|_, _, _, _| {})
            .into_any_element()
        });
        let names = heard::names(&said);
        for says in [
            "Earlier versions",
            "Current version, today, 17:05",
            "today: Password",
            "today: Password and website",
            "no date: Customer number",
        ] {
            let times = names.iter().filter(|name| **name == says).count();
            assert_eq!(times, 1, "{says}");
        }
        let rows = said.iter().filter(|node| node.role == Role::ListItem);
        let places: Vec<_> = rows.map(|row| row.place).collect();
        let all = [1, 2, 3, 4, 5].map(|at| Some((at, 5)));
        assert_eq!(places, all, "the entry as it is counts as well");
    }
}
