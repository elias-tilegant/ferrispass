//! A slip of paper with something that came by itself and that somebody has to
//! know. It lies under the sheet and covers nothing: the sheet makes room. On
//! the lock screen, which has no ground, it lies on the paper with an edge.
//!
//! It stays until somebody closes it. One lies there at a time, and beside its
//! cross it says how many there are.

use gpui::{
    App, ElementId, FocusHandle, IntoElement, ParentElement as _, Pixels, RenderOnce, Role,
    SharedString, Styled as _, Window, accesskit::Live, div, prelude::*, px,
};

use super::control::{QuietVerb, Tool, VerbTone};
use super::measure::{lines_in, width_in};
use super::nodes::{announced, spoken};
use super::prose::prose;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};

/// The column of the sign, in points.
const SIGN: f32 = 32.;

/// From one column to the next.
const GAP: f32 = dimension::SPACE_12;

/// The end stands this much higher than the text, so that the cross is in the
/// middle of the first line.
const END_UP: f32 = (dimension::HEIGHT_CONTROL - 18.) / 2.;

/// What a slip lies on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiesOn {
    /// The ground of the window, under the sheet.
    Ground,
    /// The lock screen.
    Paper,
}

impl LiesOn {
    /// The longest line of text, in points.
    fn measure(self) -> f32 {
        match self {
            Self::Ground => 640.,
            Self::Paper => 720.,
        }
    }
}

/// See the module.
#[derive(IntoElement)]
pub struct Slip {
    id: ElementId,
    name: SharedString,
    text: SharedString,
    on: LiesOn,
    is_new: bool,
    verb: Option<QuietVerb>,
    count: Option<SharedString>,
    close: Tool,
    focus: Option<FocusHandle>,
}

impl Slip {
    /// `name` is what VoiceOver calls it, `close` the cross.
    pub fn new(
        id: impl Into<ElementId>,
        on: LiesOn,
        name: impl Into<SharedString>,
        text: impl Into<SharedString>,
        close: Tool,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            text: text.into(),
            on,
            is_new: false,
            verb: None,
            count: None,
            close,
            focus: None,
        }
    }

    /// VoiceOver reads it out by itself. Only where it comes up, and not where
    /// somebody finds it again.
    pub fn read_out(mut self, is_new: bool) -> Self {
        self.is_new = is_new;
        self
    }

    /// The one thing to do about it.
    pub fn verb(mut self, verb: Option<QuietVerb>) -> Self {
        self.verb = verb;
        self
    }

    /// "1 of 3", if it is not the only one.
    pub fn count(mut self, count: Option<SharedString>) -> Self {
        self.count = count;
        self
    }

    /// Tells whether the keyboard is on it.
    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    /// How high it is where it is `wide`, for whatever has to know how much
    /// room is left.
    pub fn height(&self, wide: Pixels, window: &Window) -> Pixels {
        // The layout puts every edge on a pixel of the screen, and a text takes
        // a whole number of them.
        let scale = window.scale_factor();
        let exact = |points: f32| u(points).to_pixels(window.rem_size());
        let points = |points: f32| (exact(points) * scale).round() / scale;
        let count = self.count.as_ref().map_or(px(0.), |count| {
            let wide = width_in(count, TextStyle::Callout, tabular_figures(), window);
            wide.ceil() + points(dimension::SPACE_8)
        });
        let end = points(dimension::HEIGHT_CONTROL) + points(dimension::SPACE_12) - points(2.);
        let beside = points(dimension::SPACE_16) + points(SIGN) + 2. * points(GAP) + end;
        let room = (wide - beside - count).min(points(self.on.measure()));
        let lines = lines_in(&self.text, TextStyle::Body, room, window) as f32;
        // GPUI draws a line as high as a whole number of pixels.
        let text = exact(TextStyle::Body.line_height()).round() * lines;
        let verb = self.verb.as_ref().map_or(0., |_| dimension::HEIGHT_CONTROL);
        let end = points(dimension::HEIGHT_CONTROL - END_UP);
        (text + points(verb)).max(end) + points(2. * dimension::SPACE_12)
    }
}

impl RenderOnce for Slip {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let sentence = div()
            .id((self.id.clone(), "text"))
            .debug_selector(|| "fp-slip-text".into())
            .max_w(u(self.on.measure()))
            .text_style(TextStyle::Body)
            .text_color(colors.text_primary.hsla)
            .child(prose(self.text.clone()));
        let sentence = if self.is_new {
            announced(sentence, self.text, Live::Polite).into_any_element()
        } else {
            spoken(sentence.role(Role::Label).aria_value(self.text)).into_any_element()
        };
        let text = div()
            .flex_1()
            .min_w(px(0.))
            .child(sentence)
            .children(self.verb.map(|verb| {
                div()
                    .flex()
                    .mt(u(dimension::SPACE_4))
                    .mb(u(-dimension::SPACE_4))
                    .ml(u(-QuietVerb::PADDING))
                    .child(verb.tone(VerbTone::Primary))
            }));
        let count = self.count.map(|count| {
            spoken(
                div()
                    .id((self.id.clone(), "count"))
                    .debug_selector(|| "fp-slip-count".into())
                    .role(Role::Label)
                    .aria_value(count.clone()),
            )
            .text_style(TextStyle::Callout)
            .font_features(tabular_figures())
            .text_color(colors.text_secondary.hsla)
            .whitespace_nowrap()
            .child(count)
        });
        let end = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(dimension::SPACE_8))
            .h(u(dimension::HEIGHT_CONTROL))
            .mt(u(-END_UP))
            .mr(u(-2.))
            .children(count)
            .child(self.close);
        let sign = div().flex().flex_none().justify_center().w(u(SIGN)).child(
            glyph(FpIcon::StatusAttention, IconSize::Standard16)
                .mt(u(1.))
                .text_color(colors.status_attention_text.hsla),
        );
        spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-slip".into())
                .role(Role::Group)
                .aria_label(self.name),
        )
        .when_some(self.focus, |this, focus| this.track_focus(&focus))
        .flex()
        .flex_none()
        .items_start()
        .gap(u(GAP))
        .py(u(dimension::SPACE_12))
        .pl(u(dimension::SPACE_16))
        .pr(u(dimension::SPACE_12))
        .rounded(px(dimension::RADIUS_LG))
        .bg(colors.bg_entry.hsla)
        .relative()
        .child(sign)
        .child(text)
        .child(end)
        .when(self.on == LiesOn::Paper, |this| {
            this.child(
                div()
                    .debug_selector(|| "fp-slip-edge".into())
                    .absolute()
                    .inset_0()
                    .rounded(px(dimension::RADIUS_LG))
                    .border_1()
                    .border_color(colors.border_separator.hsla),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::{Modifiers, TestAppContext};

    use super::super::super::probe;
    use super::super::nodes::heard;
    use super::*;

    const SHORT: &str = "Touch ID is off.";
    const LONG: &str = "The new copy of “Household” could not be deleted again. It is in the \
        folder “FerrisPass” in iCloud Drive and is not synced. “Summer family” could not be \
        removed all the way, so it is still in the list. Sync is disconnected and Touch ID is off.";
    /// A number stays with the word behind it, so this can take a line more.
    const COUNTS: &str = "10 entries in 12 folders of 3 vaults were not saved, and 24 files of 7 \
        entries in 15 folders are still on their way.";

    fn slip(on: LiesOn, text: &'static str, more: bool) -> Slip {
        let close = Tool::new("close", FpIcon::Close, "Close").on_click(|_, _, _| {});
        let verb = more.then(|| QuietVerb::new("verb", "Show in Finder").on_click(|_, _, _| {}));
        let count = more.then(|| "1 of 3".into());
        Slip::new("slip", on, "Notice", text, close)
            .verb(verb)
            .count(count)
    }

    /// The window asks for the height before the slip is drawn, to know what
    /// is left. A wrong one would cut Ferris off or move him.
    #[gpui::test]
    fn it_is_as_high_as_it_says(cx: &mut TestAppContext) {
        for on in [LiesOn::Ground, LiesOn::Paper] {
            for text in [SHORT, LONG, COUNTS] {
                for more in [false, true] {
                    let low = (420..700).step_by(20).map(|wide| (wide as f32, 16.));
                    for (wide, rem) in low.chain([(668., 24.), (1200., 16.)]) {
                        let says = Rc::new(RefCell::new(px(0.)));
                        let told = says.clone();
                        let cx = probe::window(cx, move |window, _| {
                            window.set_rem_size(px(rem));
                            let slip = slip(on, text, more);
                            told.replace(slip.height(px(wide), window));
                            div().w(px(wide)).child(slip).into_any_element()
                        });
                        let drawn = cx.debug_bounds("fp-slip").expect("the slip").size.height;
                        let says = *says.borrow();
                        // Each part ends on a whole pixel of the screen.
                        assert!(
                            (drawn - says).abs() < px(1.),
                            "{drawn} is not {says}: {on:?}, {wide}, {rem}, {more}, {}",
                            text.len()
                        );
                    }
                }
            }
        }
    }

    /// The end of the row stays inside, and the text beside it.
    #[gpui::test]
    fn nothing_leaves_the_slip(cx: &mut TestAppContext) {
        for (wide, rem) in [(420., 16.), (668., 24.)] {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(rem));
                let slip = slip(LiesOn::Paper, LONG, true);
                div().w(px(wide)).child(slip).into_any_element()
            });
            let mut of = |name| cx.debug_bounds(name).expect(name);
            let (slip, text, count) = (of("fp-slip"), of("fp-slip-text"), of("fp-slip-count"));
            assert!(text.right() <= count.left(), "{text:?} {count:?}");
            assert!(count.right() < slip.right());
            assert!(text.bottom() < slip.bottom());
            assert_eq!(of("fp-slip-edge"), slip);
        }
    }

    /// VoiceOver reads it out where it comes up, and only there.
    #[gpui::test]
    fn it_is_read_out_while_it_is_new(cx: &mut TestAppContext) {
        for is_new in [true, false] {
            let heard = heard::of(cx, move |_, _| {
                let slip = slip(LiesOn::Ground, SHORT, true).read_out(is_new);
                slip.into_any_element()
            });
            let aloud = heard::read_out(&heard);
            assert_eq!(aloud.len(), usize::from(is_new));
            let texts: Vec<_> = heard.iter().map(|node| node.value.as_str()).collect();
            assert!(texts.contains(&SHORT) && texts.contains(&"1 of 3"));
            let around = |node: &heard::Heard| node.role == Role::Group && node.name == "Notice";
            assert!(heard.iter().any(around));
        }
    }

    #[gpui::test]
    fn the_cross_closes_it(cx: &mut TestAppContext) {
        let closed = Rc::new(RefCell::new(0));
        let count = closed.clone();
        let cx = probe::window(cx, move |_, _| {
            let count = count.clone();
            let close = Tool::new("close", FpIcon::Close, "Close")
                .on_click(move |_, _, _| *count.borrow_mut() += 1);
            let slip = Slip::new("slip", LiesOn::Ground, "Notice", LONG, close);
            div().w(px(600.)).child(slip).into_any_element()
        });
        let slip = cx.debug_bounds("fp-slip").expect("the slip");
        let cross = slip.top_right() + gpui::point(px(-24.), px(21.));
        cx.simulate_click(cross, Modifiers::default());
        assert_eq!(*closed.borrow(), 1);
        cx.simulate_click(slip.center(), Modifiers::default());
        assert_eq!(*closed.borrow(), 1, "a click on the text closes nothing");
    }
}
