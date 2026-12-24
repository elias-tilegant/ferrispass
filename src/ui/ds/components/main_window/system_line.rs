//! The system line: the systems of one landscape in the order an SAP team
//! moves through them, from development to production.
//!
//! Each role is a column with its word, and the systems of that role stand
//! under it, one client under the other. The system whose entry shows is
//! semibold. A role that ought to be there and is not says so in words, since
//! an empty column would look like a mistake of the window. More than three
//! roles go on in a second row, and in a narrow entry so does any that has no
//! room beside the others. A long name takes several lines in its column.
//!
//! For VoiceOver it is a list named after the line, with one part for each
//! system: a button that opens it, "NHD 100, Development", or an item where
//! there is nothing to open: "Quality missing", or "NHP 100, Production,
//! open" when the caller gives the open system nothing to do. Such a system is
//! no stop for Tab. It still shows the ring while it has the focus, which is
//! where somebody stands who just opened it with the keyboard.
//!
//! The same part shows where a remote access leads to.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::super::button::{ClickHandler, PRESSED_OPACITY};
use super::EntryShape;
use super::axis::{Hairline, label, line};
use super::control::{Press, outside_ring};
use super::name::wrapped;
use super::nodes::spoken;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// A system of the line.
pub struct SystemStop {
    name: SharedString,
    open: bool,
    on_open: Option<ClickHandler>,
}

impl SystemStop {
    /// `name` is the system and its client: "NHP 100".
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            open: false,
            on_open: None,
        }
    }

    /// The system whose entry shows.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn on_open(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open = Some(Rc::new(handler));
        self
    }
}

/// A role of the line with its systems.
pub struct SystemRole {
    word: SharedString,
    production: bool,
    stops: Vec<SystemStop>,
    missing: Option<SharedString>,
}

impl SystemRole {
    pub fn new(word: impl Into<SharedString>, stops: impl IntoIterator<Item = SystemStop>) -> Self {
        Self {
            word: word.into(),
            production: false,
            stops: stops.into_iter().collect(),
            missing: None,
        }
    }

    /// A role that belongs in the line and has no entry. `word` says so:
    /// "missing".
    pub fn gap(role: impl Into<SharedString>, word: impl Into<SharedString>) -> Self {
        Self {
            missing: Some(word.into()),
            ..Self::new(role, [])
        }
    }

    pub fn production(mut self, production: bool) -> Self {
        self.production = production;
        self
    }
}

/// Up to this many roles stand side by side.
const COLUMNS: usize = 3;

/// Between two rows of roles, in points.
const ROWS: f32 = 14.;

/// How much lower the label begins than the first role beside it, and the gap
/// between its two lines, in points. The label is set a little larger than a
/// role and smaller than a system. With these its first line stands on the
/// baseline of the roles, and the name of the landscape on that of the first
/// systems.
const LABEL_DROPS: f32 = -0.5;
const LABEL_GAP: f32 = 5.;

/// The systems of a landscape by role.
#[derive(IntoElement)]
pub struct SystemLine {
    id: ElementId,
    shape: EntryShape,
    label: SharedString,
    landscape: Option<SharedString>,
    roles: Vec<SystemRole>,
}

impl SystemLine {
    /// `label` says what the line is: "System line", or "Leads to" for a
    /// remote access.
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        label: impl Into<SharedString>,
        roles: impl IntoIterator<Item = SystemRole>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            label: label.into(),
            landscape: None,
            roles: roles.into_iter().collect(),
        }
    }

    /// The name of the landscape, under the label: "EWM".
    pub fn landscape(mut self, name: impl Into<SharedString>) -> Self {
        self.landscape = Some(name.into());
        self
    }
}

/// How many roles stand in one row: three, and two for a longer line in a
/// narrow entry.
fn columns(shape: EntryShape, roles: usize) -> usize {
    if shape.narrow() && roles > COLUMNS {
        2
    } else {
        COLUMNS
    }
}

impl RenderOnce for SystemLine {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let shape = self.shape;
        let columns = columns(shape, self.roles.len());
        // In a narrow entry three roles share the room by what they need.
        let by_need = shape.narrow() && columns == COLUMNS;
        let count: usize = self
            .roles
            .iter()
            .map(|role| role.stops.len() + usize::from(role.missing.is_some()))
            .sum();
        let mut at = 0;
        let mut cells = Vec::with_capacity(self.roles.len());
        for (column, role) in self.roles.into_iter().enumerate() {
            let word = role.word.clone();
            let mut stops = Vec::new();
            for (index, stop) in role.stops.into_iter().enumerate() {
                at += 1;
                let mut says = format!("{}, {word}", stop.name);
                if stop.open {
                    says = format!("{says}, {}", tr!("a11y.opened"));
                }
                let opens = stop.on_open.is_some();
                let body = div()
                    .debug_selector(move || format!("fp-system-stop-{column}"))
                    .relative()
                    .max_w_full()
                    .rounded(px(dimension::RADIUS_XS))
                    .text_style(TextStyle::Body)
                    .line_height(u(16.))
                    .text_color(if opens || stop.open {
                        colors.text_primary.hsla
                    } else {
                        colors.text_secondary.hsla
                    })
                    .when(stop.open, |this| {
                        this.font_weight(TextStyle::Headline.weight())
                    })
                    .when(opens, |this| {
                        // Their color says that they lead somewhere, and the
                        // line under one that the pointer is on it.
                        this.hover(|style| style.underline())
                    })
                    .child(wrapped(stop.name));
                let place = SharedString::from(format!("system {column} {index}"));
                let press = Press::new((self.id.clone(), place), says)
                    .acts_as(if opens { Role::Button } else { Role::ListItem })
                    .handler(stop.on_open);
                let (button, ringed) = press.make(body, window, cx);
                let button = button
                    .aria_position_in_set(at)
                    .aria_size_of_set(count)
                    .when(opens, |this| {
                        this.active(|style| style.opacity(PRESSED_OPACITY))
                    });
                stops.push(
                    spoken(button)
                        .children(ringed.then(|| {
                            outside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_XS))
                        }))
                        .into_any_element(),
                );
            }
            if let Some(missing) = role.missing {
                at += 1;
                stops.push(
                    spoken(
                        div()
                            .id(("system-gap", column))
                            .role(Role::ListItem)
                            .aria_label(format!("{word} {missing}"))
                            .aria_position_in_set(at)
                            .aria_size_of_set(count),
                    )
                    .text_style(TextStyle::Body)
                    .line_height(u(16.))
                    .text_color(colors.text_secondary.hsla)
                    .child(missing)
                    .into_any_element(),
                );
            }
            let head = div()
                .debug_selector(move || format!("fp-system-role-{column}"))
                .pb(u(1.))
                .max_w_full()
                .text_style(TextStyle::Caption)
                .map(|this| {
                    if role.production {
                        this.font_weight(TextStyle::Headline.weight())
                            .text_color(colors.status_attention_text.hsla)
                    } else {
                        this.text_color(colors.text_secondary.hsla)
                    }
                })
                .child(wrapped(word));
            cells.push(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(u(dimension::SPACE_4))
                    .child(head)
                    .children(stops),
            );
        }
        let mut rows = Vec::new();
        let mut cells = cells.into_iter().peekable();
        while cells.peek().is_some() {
            let row: Vec<_> = cells.by_ref().take(columns).collect();
            let empty = if by_need { 0 } else { columns - row.len() };
            rows.push(
                div()
                    .flex()
                    .w_full()
                    .when(by_need, |this| {
                        this.flex_wrap()
                            .justify_between()
                            .gap_x(u(dimension::SPACE_12))
                            .gap_y(u(ROWS))
                    })
                    .children(row.into_iter().map(|cell| {
                        if by_need {
                            cell.flex_none().max_w_full()
                        } else {
                            // The room between two columns belongs to the
                            // first, so that each starts at its share.
                            cell.flex_1().min_w(px(0.)).pr(u(dimension::SPACE_12))
                        }
                    }))
                    .children((0..empty).map(|_| div().flex_1())),
            );
        }
        let says: SharedString = match &self.landscape {
            Some(name) => format!("{} {name}", self.label).into(),
            None => self.label.clone(),
        };
        let pad = if shape.narrow() {
            dimension::SPACE_12
        } else {
            14.
        };
        let value = spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-system-line".into())
                .role(Role::List)
                .aria_label(says)
                .flex()
                .flex_col()
                .gap(u(ROWS))
                .map(|this| {
                    if shape.stacked() {
                        this.pt(u(dimension::SPACE_4)).pb(u(10.))
                    } else {
                        this.py(u(pad))
                    }
                }),
        )
        .children(rows);
        let label = div()
            .flex()
            .min_w(px(0.))
            .map(|this| {
                if shape.stacked() {
                    this.flex_wrap().gap(u(dimension::SPACE_4))
                } else {
                    // As wide as the column, which the labels then share.
                    this.w_full().flex_col().items_end().gap(u(LABEL_GAP))
                }
            })
            .child(label(shape, self.label))
            .children(self.landscape.map(|name| label(shape, name)));
        line(
            shape,
            Some(label),
            pad + LABEL_DROPS,
            div().child(value),
            Hairline::Above,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext};

    use super::super::super::probe;
    use super::super::EntryStep;
    use super::super::nodes::heard;
    use super::*;

    #[test]
    fn more_than_three_roles_go_on_in_a_second_row() {
        let wide = EntryShape::default();
        let narrow = EntryShape::of(EntryStep::Narrow);
        assert_eq!((columns(wide, 3), columns(wide, 5)), (3, 3));
        assert_eq!((columns(narrow, 3), columns(narrow, 5)), (3, 2));
    }

    /// The line is a list. A system says its role and whether it is the open
    /// one, and is a button if it opens. A role without an entry says so and
    /// cannot be pressed.
    #[gpui::test]
    fn the_line_reads_as_a_list(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            let stop = |name| SystemStop::new(name).on_open(|_, _, _| {});
            SystemLine::new(
                "line",
                EntryShape::default(),
                "System line",
                [
                    SystemRole::new("Development", [stop("NHD 100"), stop("NHD 200")]),
                    SystemRole::gap("Quality", "missing"),
                    SystemRole::new(
                        "Production",
                        [SystemStop::new("NHP 100").open(true), stop("NHP 200")],
                    )
                    .production(true),
                ],
            )
            .landscape("EWM")
            .into_any_element()
        });
        let said: Vec<_> = said
            .iter()
            .map(|node| (node.role, node.name.as_str(), node.place, node.pressable))
            .collect();
        let (item, button) = (Role::ListItem, Role::Button);
        // The items are built before the list they stand in.
        assert_eq!(
            said,
            [
                (button, "NHD 100, Development", Some((1, 5)), true),
                (button, "NHD 200, Development", Some((2, 5)), true),
                (item, "Quality missing", Some((3, 5)), false),
                (item, "NHP 100, Production, open", Some((4, 5)), false),
                (button, "NHP 200, Production", Some((5, 5)), true),
                (Role::List, "System line EWM", None, false),
            ]
        );
    }

    /// Somebody who opened a system with Return stands on it afterwards, when
    /// there is nothing left to open: the ring stays, and Tab goes on.
    #[gpui::test]
    fn the_focus_stays_on_a_system_that_was_opened(cx: &mut TestAppContext) {
        let opened = Rc::new(std::cell::Cell::new(false));
        let state = opened.clone();
        let cx = probe::window(cx, move |_, _| {
            let shows = state.clone();
            let stop = SystemStop::new("NHP 100").open(shows.get());
            let stop = if shows.get() {
                stop
            } else {
                stop.on_open(move |_, window, _| {
                    shows.set(true);
                    window.refresh();
                })
            };
            div()
                .p(px(20.))
                .child(SystemLine::new(
                    "line",
                    EntryShape::default(),
                    "System line",
                    [SystemRole::new("Production", [stop])],
                ))
                .into_any_element()
        });
        cx.simulate_keystrokes("tab");
        cx.update(|window, cx| {
            window.blur(cx);
            window.focus_next(cx);
            window.refresh();
            window.draw(cx).clear(cx);
        });
        heard::press(cx, "enter");
        assert!(opened.get(), "Return opens it");
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("fp-focus-ring").is_some());
    }

    /// The two lines of the label stand each on a line of its own, and the
    /// column is as wide for them as for any other.
    #[gpui::test]
    fn the_landscape_stands_under_the_label(cx: &mut TestAppContext) {
        for step in [EntryStep::Full, EntryStep::Narrow, EntryStep::Stacked] {
            let shape = EntryShape::of(step);
            let height = |cx: &mut TestAppContext, landscape: Option<&'static str>| {
                let cx = probe::window(cx, move |_, _| {
                    let roles = [SystemRole::new("Production", [SystemStop::new("NHP 100")])];
                    let line = SystemLine::new("line", shape, "Systemlinie", roles);
                    let line = match landscape {
                        Some(name) => line.landscape(name),
                        None => line,
                    };
                    div().w(px(500.)).child(line).into_any_element()
                });
                let last = landscape.map_or("fp-label Systemlinie", |_| "fp-label EWM");
                cx.debug_bounds(last).expect("the label")
            };
            let one = height(cx, None);
            let two = height(cx, Some("EWM"));
            assert_eq!(two.size.height, one.size.height, "{step:?}: {two:?}");
        }
    }

    /// No system and no role leaves its place or reaches into the one beside
    /// it, whatever they are called and however narrow the entry is.
    #[gpui::test]
    fn no_column_reaches_into_the_next(cx: &mut TestAppContext) {
        const PARTS: [[&str; 2]; 3] = [
            ["fp-system-role-0", "fp-system-stop-0"],
            ["fp-system-role-1", "fp-system-stop-1"],
            ["fp-system-role-2", "fp-system-stop-2"],
        ];
        let words = ["Entwicklung", "Qualitätssicherung", "Produktion"];
        let short = ["NHD 100", "NHQ 100", "NHP 100"];
        let long = [
            "ERP Entwicklungssystem Nordhafen",
            "ERP Qualitätssystem Nordhafen",
            "ERP Produktivsystem Nordhafen",
        ];
        for (step, width) in [
            (EntryStep::Stacked, 260.),
            (EntryStep::Narrow, 206.),
            (EntryStep::Narrow, 340.),
            (EntryStep::NoCopiedDots, 337.),
            (EntryStep::Full, 460.),
        ] {
            for names in [short, long] {
                let shape = EntryShape::of(step);
                let cx = probe::window(cx, move |_, _| {
                    let roles = (0..3).map(|at| {
                        let stop = SystemStop::new(names[at]).on_open(|_, _, _| {});
                        SystemRole::new(words[at], [stop])
                    });
                    let before = if shape.stacked() {
                        0.
                    } else {
                        shape.label() + shape.gap()
                    };
                    div()
                        .w(u(width + before))
                        .child(SystemLine::new("line", shape, "Line", roles))
                        .into_any_element()
                });
                let line = cx.debug_bounds("fp-system-line").expect("the line");
                let places = PARTS.map(|parts| {
                    parts.map(|part| {
                        let place = cx.debug_bounds(part).expect(part);
                        let inside = place.right() <= line.right() + px(0.5);
                        assert!(inside, "{step:?}, {width}: {part} {place:?} in {line:?}");
                        place
                    })
                });
                for (a, b) in [(0, 1), (0, 2), (1, 2)] {
                    for one in places[a] {
                        for other in places[b] {
                            let apart = !one.intersects(&other);
                            assert!(apart, "{step:?}, {width}: {one:?} and {other:?}");
                            let level = one.top() < other.bottom() && other.top() < one.bottom();
                            let room = other.left() - one.right();
                            let what = format!("{step:?}, {width}: {room:?} between");
                            assert!(!level || room >= px(dimension::SPACE_12), "{what}");
                        }
                    }
                }
            }
        }
    }

    #[gpui::test]
    fn a_system_opens_its_entry(cx: &mut TestAppContext) {
        let opened = Rc::new(std::cell::Cell::new(0));
        let count = opened.clone();
        let cx = probe::window(cx, move |_, _| {
            let count = count.clone();
            let stop =
                SystemStop::new("NHP 100").on_open(move |_, _, _| count.set(count.get() + 1));
            let other = SystemStop::new("NHD 100");
            let roles = [
                SystemRole::new("Development", [other]),
                SystemRole::new("Production", [stop]),
            ];
            div()
                .p(px(20.))
                .w(px(620.))
                .child(SystemLine::new(
                    "line",
                    EntryShape::default(),
                    "System line",
                    roles,
                ))
                .into_any_element()
        });
        cx.simulate_keystrokes("tab");
        cx.update(|window, cx| {
            window.blur(cx);
            // The first system opens nothing, so Tab passes it by.
            window.focus_next(cx);
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let stop = cx
            .debug_bounds("fp-system-stop-1")
            .expect("the last system");
        assert_eq!(cx.debug_bounds("fp-focus-ring"), Some(stop.dilate(px(3.))));
        heard::press(cx, "enter");
        let before = opened.get();
        assert_eq!(before, 1, "Return opens it");
        cx.simulate_click(stop.center(), Modifiers::default());
        assert_eq!(opened.get(), before + 1);
    }
}
