//! A field for one day, with the calendar it is picked from.
//!
//! The calendar hangs under the field and takes the keyboard while it is
//! open: the arrows go from day to day, Page Up and Page Down from month to
//! month, Home and End to the ends of a week, Return picks, and Escape closes
//! it without a change. Tab goes round inside it. The day with the mark has the
//! focus itself, so VoiceOver reads it as it moves, and no other day can have
//! it. A key that is held down closes or picks once, and goes no further than
//! this field.
//!
//! The calendar closes when the keyboard leaves it, whoever takes it.
//!
//! The weeks start as the region says. Today has a dot, and the days of the
//! months before and after are paler, but they can be picked as well. macOS
//! makes a formatter for the text of every day, so the texts of a month stay
//! while it is shown.

use std::rc::Rc;

use chrono::{Datelike as _, NaiveDate, Weekday};
use gpui::{
    Anchor, AnyElement, App, BoxShadow, ClickEvent, Context, ElementId, Entity, EventEmitter,
    FocusHandle, Focusable, FontWeight, InteractiveElement as _, IntoElement, KeyBinding,
    MouseButton, ParentElement as _, Render, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    accesskit::{self, Live},
    actions, anchored, deferred, div, point,
    prelude::FluentBuilder as _,
    px,
};

use super::super::button::{ClickHandler, voiceover_press};
use super::super::main_window::axis::{Hairline, label, line};
use super::super::main_window::control::{Press, inside_ring};
use super::super::main_window::nodes::{announced, spoken};
use super::super::main_window::{EntryShape, QuietVerb, SelectField, Tool};
use super::calendar::{Go, can_be_picked, go, sheet};
use super::hang::sentence;
use crate::i18n::calendar::{Week, month, region, week, whole_day};
use crate::i18n::{Language, current_language};
use crate::platform::key_repeat;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, tabular_figures, u};

/// The field, in points.
const WIDTH: f32 = 180.;

/// A day in the calendar, in points: as wide as a column of numbers needs and
/// a little less high.
const DAY: (f32, f32) = (32., 28.);

/// Around the calendar and between its parts, in points.
const PADDING: f32 = dimension::SPACE_12;

/// The room above and below the field in its line, in points.
const LINE: f32 = 9.;

actions!(
    day_calendar,
    [
        DayBefore,
        DayAfter,
        SameDayBefore,
        SameDayAfter,
        MonthBefore,
        MonthAfter,
        WeekStart,
        WeekEnd,
        PickDay,
        CloseCalendar,
        NextPart,
        PartBefore,
        KeyOnField,
    ]
);

/// The context of the field and everything in it, of the open calendar, and of
/// its days: on a tool in it Return and Space press the tool.
const FIELD: &str = "DayField";
const CALENDAR: &str = "DayCalendar";
const DAYS: &str = "DaysOfCalendar";

/// The keys of the calendar. They count in it alone and go before those of the
/// window around it.
pub fn bind_keys(cx: &mut App) {
    let of = |context| Some(context);
    // The first press closes the calendar or picks a day, and the field has the
    // keyboard then. Without these the repeats would go on: Escape would leave
    // the page, and Return open the calendar again when it comes up.
    cx.bind_keys(
        ["enter", "space", "escape"].map(|key| KeyBinding::new(key, KeyOnField, of(FIELD))),
    );
    cx.bind_keys([
        KeyBinding::new("left", DayBefore, of(DAYS)),
        KeyBinding::new("right", DayAfter, of(DAYS)),
        KeyBinding::new("up", SameDayBefore, of(DAYS)),
        KeyBinding::new("down", SameDayAfter, of(DAYS)),
        KeyBinding::new("home", WeekStart, of(DAYS)),
        KeyBinding::new("end", WeekEnd, of(DAYS)),
        KeyBinding::new("enter", PickDay, of(DAYS)),
        KeyBinding::new("space", PickDay, of(DAYS)),
        KeyBinding::new("pageup", MonthBefore, of(CALENDAR)),
        KeyBinding::new("pagedown", MonthAfter, of(CALENDAR)),
        KeyBinding::new("escape", CloseCalendar, of(CALENDAR)),
        KeyBinding::new("tab", NextPart, of(CALENDAR)),
        KeyBinding::new("shift-tab", PartBefore, of(CALENDAR)),
    ]);
}

/// Somebody picked a day, or took it away.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DayPicked(pub Option<NaiveDate>);

/// The calendar while it is open.
struct Open {
    /// The day with the mark.
    at: NaiveDate,
    week: Week,
    /// The page was turned while something else than a day has the focus. It
    /// stays there, so the month has to be read out.
    turned: bool,
    texts: Option<Texts>,
    /// Hears when one of the parts loses the keyboard.
    _leaves: Vec<Subscription>,
}

/// What the calendar says of the month it shows.
struct Texts {
    of: TextsOf,
    month: SharedString,
    /// The days of its sheet, each with everything there is to say about it.
    weeks: Vec<[(NaiveDate, SharedString); 7]>,
}

/// What the texts depend on.
#[derive(PartialEq)]
struct TextsOf {
    month: (i32, u32),
    first: Weekday,
    language: Language,
    region: String,
}

impl Open {
    /// The texts of the month that is shown.
    fn texts(&mut self) -> &Texts {
        let of = TextsOf {
            month: (self.at.year(), self.at.month()),
            first: self.week.first,
            language: current_language(),
            region: region(),
        };
        let kept = self.texts.take().filter(|texts| texts.of == of);
        self.texts.insert(kept.unwrap_or_else(|| {
            let weeks = sheet(self.at, of.first).into_iter();
            Texts {
                month: month(self.at).into(),
                weeks: weeks
                    .map(|week| week.map(|day| (day, whole_day(day).into())))
                    .collect(),
                of,
            }
        }))
    }
}

/// What can have the keyboard in the open calendar, in the order of Tab.
struct Parts {
    days: FocusHandle,
    remove: FocusHandle,
    before: FocusHandle,
    after: FocusHandle,
}

/// The day and the words around it, new with every frame.
#[derive(Clone)]
pub struct DayShown {
    /// What the day is, on the axis: "Last day".
    pub label: SharedString,
    pub day: Option<NaiveDate>,
    /// Where the calendar has its dot.
    pub today: NaiveDate,
    /// The day in words, or what to do without one: "Choose the day".
    pub text: SharedString,
    /// Beside the field.
    pub note: SharedString,
    /// The verb that takes the day away. It is there while there is one.
    pub remove: SharedString,
}

/// A field that shows a day and opens a calendar. What it keeps is the
/// calendar and the focus. The day comes from outside with every frame, and
/// whoever hears [`DayPicked`] stores the new one. [`DayRow`] draws it.
pub struct DayField {
    shown: Option<(EntryShape, DayShown)>,
    field: FocusHandle,
    parts: Parts,
    open: Option<Open>,
    /// Whether the calendar was open when the button went down on the field.
    /// That press closed it, and the click it ends in does not open it again.
    was_open: bool,
}

impl DayField {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let focus = || cx.focus_handle();
        Self {
            shown: None,
            field: focus(),
            parts: Parts {
                days: focus(),
                remove: focus(),
                before: focus(),
                after: focus(),
            },
            open: None,
            was_open: false,
        }
    }

    /// Empties the field, for a lock: the day, the words about it, and the
    /// calendar. The next frame that draws a [`DayRow`] brings a new day.
    pub fn forget(&mut self, cx: &mut Context<Self>) {
        self.shown = None;
        self.open = None;
        self.was_open = false;
        cx.notify();
    }

    fn day(&self) -> Option<NaiveDate> {
        self.shown.as_ref().and_then(|(_, shown)| shown.day)
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Opens the calendar at the day, or at today. The days have the keyboard
    /// then.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_with(week(), window, cx);
    }

    fn open_with(&mut self, week: Week, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, shown)) = &self.shown else {
            return;
        };
        let at = shown.day.filter(|day| can_be_picked(*day));
        let at = at.unwrap_or(shown.today);
        let parts = &self.parts;
        let parts = [&parts.days, &parts.remove, &parts.before, &parts.after];
        let leaves = parts.map(|part| {
            cx.on_focus_out(part, window, |this, _, window, cx| {
                this.a_part_was_left(window, cx);
            })
        });
        self.open = Some(Open {
            at,
            week,
            turned: false,
            texts: None,
            _leaves: leaves.into(),
        });
        window.focus(&self.parts.days, cx);
        cx.notify();
    }

    /// Closes the calendar without a change. The field gets the keyboard back
    /// if the calendar had it; a press elsewhere has taken it by itself.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.take().is_none() {
            return;
        }
        if self.has_the_keyboard(window) {
            window.focus(&self.field, cx);
        }
        cx.notify();
    }

    fn has_the_keyboard(&self, window: &Window) -> bool {
        self.in_turn().iter().any(|part| part.is_focused(window))
    }

    /// One of the parts has lost the keyboard, to another one as a rule. The
    /// window can be in the background too, and then nothing else has it.
    fn a_part_was_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_the_keyboard(window) {
            return;
        }
        if self.is_open() && self.parts.remove.is_focused(window) {
            // The day went away, and with it the verb.
            window.focus(&self.parts.days, cx);
        } else {
            self.close(window, cx);
        }
    }

    fn pick(&mut self, day: Option<NaiveDate>, window: &mut Window, cx: &mut Context<Self>) {
        self.close(window, cx);
        if self.day() != day {
            cx.emit(DayPicked(day));
        }
    }

    fn go(&mut self, by: Go, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.open {
            open.at = go(open.at, by, open.week.first);
            open.turned = false;
            cx.notify();
        }
    }

    /// Page Up and Page Down. On a day the focus goes along, and VoiceOver
    /// reads the day.
    fn page(&mut self, months: i32, window: &mut Window, cx: &mut Context<Self>) {
        if self.parts.days.is_focused(window) {
            self.go(Go::Months(months), cx);
        } else {
            self.turn(months, cx);
        }
    }

    /// Turns the page while the focus is on something else than a day.
    fn turn(&mut self, months: i32, cx: &mut Context<Self>) {
        self.go(Go::Months(months), cx);
        if let Some(open) = &mut self.open {
            open.turned = true;
        }
    }

    /// What Tab goes through. There is nothing to remove without a day.
    fn in_turn(&self) -> Vec<FocusHandle> {
        let parts = &self.parts;
        let remove = self.day().map(|_| parts.remove.clone());
        [parts.days.clone()]
            .into_iter()
            .chain(remove)
            .chain([parts.before.clone(), parts.after.clone()])
            .collect()
    }

    fn tab(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let parts = self.in_turn();
        let at = parts.iter().position(|part| part.is_focused(window));
        let next = match at {
            Some(at) => (at as isize + by).rem_euclid(parts.len() as isize) as usize,
            None => 0,
        };
        window.focus(&parts[next], cx);
        cx.notify();
    }

    fn click(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let was_open = std::mem::take(&mut self.was_open);
        if was_open && matches!(event, ClickEvent::Mouse(_)) {
            return;
        }
        if self.is_open() {
            self.close(window, cx);
        } else {
            self.open(window, cx);
        }
    }

    fn calendar(
        &self,
        open: &mut Open,
        shown: &DayShown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.ds().colors;
        let shadows: Vec<BoxShadow> = colors
            .raised
            .iter()
            .map(|layer| BoxShadow {
                color: layer.color.hsla,
                offset: point(px(0.), px(layer.offset_y)),
                blur_radius: px(layer.blur),
                spread_radius: px(layer.spread),
                inset: layer.inset,
            })
            .collect();
        let at = open.at;
        let texts = open.texts();
        let mut days = Vec::with_capacity(texts.weeks.len());
        for week in &texts.weeks {
            days.push(
                div().flex().children(
                    week.each_ref()
                        .map(|(day, says)| self.day_of(at, shown, *day, says, window, cx)),
                ),
            );
        }
        let month = texts.month.clone();
        let names = open.week.names.iter().map(|name| {
            div()
                .flex()
                .justify_center()
                .w(u(DAY.0))
                .text_style(TextStyle::Caption)
                .text_color(colors.text_tertiary.hsla)
                .child(SharedString::from(name.clone()))
        });
        spoken(
            div()
                .id("calendar")
                .debug_selector(|| "fp-calendar".into())
                .role(Role::Group)
                .aria_label(shown.label.clone()),
        )
        .key_context(CALENDAR)
        .on_action(cx.listener(|this, _: &MonthBefore, window, cx| this.page(-1, window, cx)))
        .on_action(cx.listener(|this, _: &MonthAfter, window, cx| this.page(1, window, cx)))
        .on_action(cx.listener(|this, _: &CloseCalendar, window, cx| {
            if !key_repeat::is_a_repeat() {
                this.close(window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &NextPart, window, cx| this.tab(1, window, cx)))
        .on_action(cx.listener(|this, _: &PartBefore, window, cx| this.tab(-1, window, cx)))
        .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close(window, cx)))
        .occlude()
        .flex()
        .flex_col()
        .p(u(PADDING))
        .rounded(px(dimension::RADIUS_LG))
        .bg(colors.bg_elevated.hsla)
        .shadow(shadows)
        .child(self.head(month, open.turned, cx))
        .child(
            div()
                .flex()
                .pt(u(dimension::SPACE_8))
                .pb(u(dimension::SPACE_4))
                .children(names),
        )
        .child(
            div()
                .key_context(DAYS)
                .on_action(cx.listener(|this, _: &DayBefore, _, cx| this.go(Go::Days(-1), cx)))
                .on_action(cx.listener(|this, _: &DayAfter, _, cx| this.go(Go::Days(1), cx)))
                .on_action(cx.listener(|this, _: &SameDayBefore, _, cx| this.go(Go::Days(-7), cx)))
                .on_action(cx.listener(|this, _: &SameDayAfter, _, cx| this.go(Go::Days(7), cx)))
                .on_action(cx.listener(|this, _: &WeekStart, _, cx| this.go(Go::WeekStart, cx)))
                .on_action(cx.listener(|this, _: &WeekEnd, _, cx| this.go(Go::WeekEnd, cx)))
                .on_action(cx.listener(|this, _: &PickDay, window, cx| {
                    if !key_repeat::is_a_repeat() {
                        let day = this.open.as_ref().map(|open| open.at);
                        this.pick(day, window, cx);
                    }
                }))
                .children(days),
        )
        .children(shown.day.map(|_| {
            div()
                .flex()
                .mt(u(dimension::SPACE_8))
                .pt(u(dimension::SPACE_8))
                .border_t_1()
                .border_color(colors.entry_line.hsla)
                .child(
                    QuietVerb::new("remove", shown.remove.clone())
                        .focus_handle(self.parts.remove.clone())
                        .on_click(cx.listener(|this, _, window, cx| this.pick(None, window, cx))),
                )
        }))
        .into_any_element()
    }

    /// The month and the two tools that turn the page.
    fn head(&self, words: SharedString, turned: bool, cx: &mut Context<Self>) -> AnyElement {
        let title = div()
            .id("month")
            .debug_selector(|| "fp-calendar-month".into())
            .flex_1()
            // Over the numbers of the first column.
            .pl(u(dimension::SPACE_8))
            .text_style(TextStyle::Headline)
            .text_color(cx.ds().colors.text_primary.hsla)
            .child(words.clone());
        let title = if turned {
            announced(title, words, Live::Polite).into_any_element()
        } else {
            let heading = title.role(Role::Heading).aria_level(3);
            spoken(heading.aria_label(words)).into_any_element()
        };
        let tool = |id, icon, name, focus: &FocusHandle, months| {
            // Its glyph stands over the middle of a column.
            div().flex().justify_center().w(u(DAY.0)).child(
                Tool::new(id, icon, name)
                    .focus_handle(focus.clone())
                    .on_click(cx.listener(move |this, _, _, cx| this.turn(months, cx))),
            )
        };
        let parts = &self.parts;
        div()
            .flex()
            .items_center()
            .child(title)
            .child(tool(
                "before",
                FpIcon::ChevronLeft,
                tr!("calendar.previous_month"),
                &parts.before,
                -1,
            ))
            .child(tool(
                "after",
                FpIcon::ChevronRight,
                tr!("calendar.next_month"),
                &parts.after,
                1,
            ))
            .into_any_element()
    }

    /// `at` has the mark.
    fn day_of(
        &self,
        at: NaiveDate,
        shown: &DayShown,
        day: NaiveDate,
        says: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.ds().colors;
        let marked = day == at;
        let chosen = shown.day == Some(day);
        let today = day == shown.today;
        let of_month = day.month() == at.month();
        let (width, height) = DAY;
        if !can_be_picked(day) {
            // Its place alone, so that the others keep their columns.
            return div().w(u(width)).h(u(height)).into_any_element();
        }
        let mut says = says.clone();
        if today {
            says = tr!("calendar.today", day = says);
        }
        let ink = if of_month || chosen {
            colors.text_primary
        } else {
            colors.text_tertiary
        };
        let hover = colors.bg_entry_hover.hsla;
        let number = div()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .w(u(width))
            .h(u(height))
            .rounded(px(dimension::RADIUS_SM))
            .text_style(TextStyle::Body)
            .font_features(tabular_figures())
            .text_color(ink.hsla)
            .map(|this| {
                if chosen {
                    this.font_weight(FontWeight::SEMIBOLD)
                        .bg(colors.action_selected_bg.hsla)
                        // Its edge shows with increased contrast only.
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .border_1()
                                .border_color(colors.row_selected_border.hsla)
                                .rounded(px(dimension::RADIUS_SM)),
                        )
                } else {
                    this.when(today, |this| this.font_weight(MEDIUM))
                        .hover(move |style| style.bg(hover))
                }
            })
            .child(SharedString::from(day.day().to_string()))
            .when(today, |this| {
                this.child(
                    div()
                        .debug_selector(|| "fp-calendar-today".into())
                        .absolute()
                        .bottom(u(2.))
                        .left(u((width - DOT) / 2.))
                        .size(u(DOT))
                        .rounded_full()
                        .bg(ink.hsla),
                )
            });
        let handler: ClickHandler =
            Rc::new(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.pick(Some(day), window, cx);
            }));
        let id = ElementId::Name(day.format("%Y-%m-%d").to_string().into());
        // The mark is the focus itself: one handle, and it goes along. A day
        // without the mark has none, or a press that ends beside it would leave
        // the keyboard on a day the arrows do not start from.
        let (button, ringed) = if marked {
            let press = Press::new(id, says).focus(Some(self.parts.days.clone()));
            let (button, ringed) = press.handler(Some(handler)).make(number, window, cx);
            (spoken(button.aria_selected(chosen)), ringed)
        } else {
            let click = handler.clone();
            let button = number
                .id(id)
                .role(Role::Button)
                .aria_label(says)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_a11y_action(accesskit::Action::Click, voiceover_press(handler))
                .on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    click(event, window, cx);
                });
            (spoken(button.aria_selected(chosen)), false)
        };
        button
            .debug_selector(move || format!("fp-day-{day}"))
            .children(
                ringed.then(|| inside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_SM))),
            )
            .into_any_element()
    }
}

/// The dot of today, in points.
const DOT: f32 = 3.;

impl EventEmitter<DayPicked> for DayField {}

/// When somebody was there last is nobody's business in a log. These two say
/// only whether there is a day.
impl std::fmt::Debug for DayPicked {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "DayPicked(is_a_day: {})", self.0.is_some())
    }
}

impl std::fmt::Debug for DayShown {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DayShown")
            .field("is_a_day", &self.day.is_some())
            .finish()
    }
}

impl Focusable for DayField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.field.clone()
    }
}

impl Render for DayField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((shape, shown)) = self.shown.clone() else {
            return div();
        };
        let field = SelectField::new("day", shape, shown.label.clone(), shown.text.clone())
            .unset(shown.day.is_none())
            .open(self.is_open())
            .width(WIDTH)
            .focus_handle(self.field.clone())
            .on_open(cx.listener(|this, event, window, cx| this.click(event, window, cx)));
        let hung = self.open.take().map(|mut open| {
            let calendar = self.calendar(&mut open, &shown, window, cx);
            self.open = Some(open);
            // Under the field, with the same left edge. The sheet of the window
            // ends 8 before the window does, and the calendar stays on it. The
            // room is part of what hangs here: a margin of `anchored` counts
            // only once the calendar is past the edge of the window.
            let room = px(dimension::SPACE_16);
            let hung = anchored()
                .anchor(Anchor::TopLeft)
                .offset(point(px(0.), px(dimension::SPACE_4)))
                .snap_to_window()
                .child(div().pr(room).pb(room).child(calendar));
            div()
                .absolute()
                .left_0()
                .bottom_0()
                .size_0()
                .child(deferred(hung).with_priority(1))
        });
        div()
            .debug_selector(|| "fp-day-field".into())
            .key_context(FIELD)
            .on_action(|_: &KeyOnField, _, cx| {
                if !key_repeat::is_a_repeat() {
                    cx.propagate();
                }
            })
            .relative()
            .max_w_full()
            // Before the calendar hears of the same press and closes.
            .capture_any_mouse_down(cx.listener(|this, _, _, _| {
                this.was_open = this.is_open();
            }))
            .child(field)
            .children(hung)
    }
}

/// The line the field stands in: its name on the axis, and a note beside it,
/// or under it where there is no room.
#[derive(IntoElement)]
pub struct DayRow {
    id: ElementId,
    shape: EntryShape,
    field: Entity<DayField>,
    shown: DayShown,
}

impl DayRow {
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        field: &Entity<DayField>,
        shown: DayShown,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            field: field.clone(),
            shown,
        }
    }
}

impl RenderOnce for DayRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let shape = self.shape;
        let DayShown {
            label: name, note, ..
        } = self.shown.clone();
        self.field
            .update(cx, |field, _| field.shown = Some((shape, self.shown)));
        let note = spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-day-note".into())
                .role(Role::Label)
                .aria_value(note.clone())
                .min_w(px(0.)),
        )
        .child(sentence(note, cx));
        let narrow = shape.narrow();
        let value = div()
            .flex()
            .map(|this| {
                if narrow {
                    this.flex_col().items_start().gap(u(dimension::SPACE_6))
                } else {
                    this.items_center().gap(u(dimension::SPACE_12))
                }
            })
            .pt(u(if shape.stacked() {
                dimension::SPACE_4
            } else {
                LINE
            }))
            .pb(u(LINE))
            .child(self.field)
            .child(note);
        let middle = (dimension::HEIGHT_CONTROL_LG - TextStyle::Callout.line_height()) / 2.;
        line(
            shape,
            Some(label(shape, name)),
            LINE + middle + 1.,
            value,
            Hairline::Above,
            cx,
        )
    }
}

#[cfg(test)]
mod tests;
