//! The system line: the systems of one landscape in the order an SAP team
//! moves through them, from development to production.
//!
//! Each role is a column with its word, and the systems of that role stand
//! under it, one client under the other. The system whose entry shows is
//! semibold. A role that ought to be there and is not says so in words, since
//! an empty column would look like a mistake of the window. More than three
//! roles go on in a second row.
//!
//! For VoiceOver it is a list named after the line, with one item for each
//! system: "NHP 100, Production, open", and "Quality missing" for a gap.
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
use super::axis::{Hairline, line};
use super::control::{Press, outside_ring};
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
                let body = div()
                    .debug_selector(|| "fp-system-stop".into())
                    .relative()
                    .flex_none()
                    .rounded(px(dimension::RADIUS_XS))
                    .whitespace_nowrap()
                    .text_style(TextStyle::Body)
                    .line_height(u(16.))
                    .text_color(colors.text_secondary.hsla)
                    .when(stop.open, |this| {
                        this.font_weight(TextStyle::Headline.weight())
                            .text_color(colors.text_primary.hsla)
                    })
                    .hover(|style| style.text_color(colors.text_primary.hsla))
                    .child(stop.name);
                // An item of the list, pressed like a button.
                let place = SharedString::from(format!("system {column} {index}"));
                let press = Press::new((self.id.clone(), place), says)
                    .acts_as(Role::ListItem)
                    .handler(stop.on_open.clone());
                let (button, ringed) = press.make(body, window, cx);
                let button = button
                    .aria_position_in_set(at)
                    .aria_size_of_set(count)
                    .active(|style| style.opacity(PRESSED_OPACITY));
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
                .debug_selector(|| "fp-system-role".into())
                .pb(u(1.))
                .whitespace_nowrap()
                .text_style(TextStyle::Caption)
                .map(|this| {
                    if role.production {
                        this.font_weight(TextStyle::Headline.weight())
                            .text_color(colors.status_attention_text.hsla)
                    } else {
                        this.text_color(colors.text_secondary.hsla)
                    }
                })
                .child(word);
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
                    .when(by_need, |this| this.justify_between())
                    .children(row.into_iter().map(|cell| {
                        if by_need {
                            cell.flex_none()
                        } else {
                            cell.flex_1().min_w(px(0.))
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
                .gap(u(14.))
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
            .map(|this| {
                if shape.stacked() {
                    this.gap(u(dimension::SPACE_4))
                } else {
                    this.flex_col().items_end().gap(u(3.))
                }
            })
            .child(self.label)
            .children(self.landscape);
        line(
            shape,
            Some(label),
            if shape.narrow() { 11. } else { 13. },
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
    /// one, a role without an entry says so and cannot be pressed.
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
                    SystemRole::new("Production", [stop("NHP 100").open(true)]).production(true),
                ],
            )
            .landscape("EWM")
            .into_any_element()
        });
        let said: Vec<_> = said
            .iter()
            .map(|node| (node.role, node.name.as_str(), node.place, node.pressable))
            .collect();
        let item = Role::ListItem;
        // The items are built before the list they stand in.
        assert_eq!(
            said,
            [
                (item, "NHD 100, Development", Some((1, 4)), true),
                (item, "NHD 200, Development", Some((2, 4)), true),
                (item, "Quality missing", Some((3, 4)), false),
                (item, "NHP 100, Production, open", Some((4, 4)), true),
                (Role::List, "System line EWM", None, false),
            ]
        );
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
        // The bounds are those of the system drawn last, the second stop.
        cx.simulate_keystrokes("tab");
        cx.update(|window, cx| {
            window.focus_next(cx);
            window.focus_next(cx);
            window.draw(cx).clear(cx);
        });
        let stop = cx.debug_bounds("fp-system-stop").expect("the last system");
        assert_eq!(cx.debug_bounds("fp-focus-ring"), Some(stop.dilate(px(3.))));
        heard::press(cx, "enter");
        let before = opened.get();
        assert_eq!(before, 1, "Return opens it");
        cx.simulate_click(stop.center(), Modifiers::default());
        assert_eq!(opened.get(), before + 1);
    }
}
