//! The switch with its label next to it and a sentence below that says what
//! changes.
//!
//! It is the switch of the settings ([`Toggle`]), so there is one drawing of a
//! switch. The GPUI Kit's own paints the thumb in one color, whether it is on
//! or off, and in the dark that is hardly lighter than the track of one that
//! is off. A switch is a setting, not the action a view is for, so "on" is
//! `switch_on_bg`, the color of text, and copper stays with the one button
//! that has it. The track grows with the text.
//!
//! The sentence below is a node of its own, a label with the sentence as its
//! value, which VoiceOver reaches right after the switch.
//!
//! A screen that has to know whether the switch has the focus gives the handle
//! of a frame around the track, with [`Switch::track_focus`]. The frame is
//! never a tab stop, and nothing else in it can take focus.

use std::rc::Rc;

use gpui::{
    App, ElementId, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use gpui_base::TestSupportExt as _;

use super::main_window::prose;
use super::settings::Toggle;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

type ChangeHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// A labelled switch. The screen owns the value: the handler gets the value
/// asked for, and the screen passes it back through [`Switch::checked`].
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    label: SharedString,
    words: bool,
    note: Option<SharedString>,
    checked: bool,
    disabled: bool,
    at_the_end: bool,
    frame: Option<FocusHandle>,
    on_change: Option<ChangeHandler>,
}

impl Switch {
    /// `label` stands next to the switch and is its name for VoiceOver.
    /// Panics if it is empty.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        let label = label.into();
        assert!(!label.is_empty(), "a switch needs a name");
        Self {
            id: id.into(),
            label,
            words: true,
            note: None,
            checked: false,
            disabled: false,
            at_the_end: false,
            frame: None,
            on_change: None,
        }
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The label comes first and the track stands at the end of the line, as
    /// in a list of settings that has its values there.
    pub fn at_the_end(mut self) -> Self {
        self.at_the_end = true;
        self
    }

    /// The handle of the frame around the track, from the screen: it
    /// contains the focus while the switch has it.
    pub fn track_focus(mut self, frame: &FocusHandle) -> Self {
        self.frame = Some(frame.clone());
        self
    }

    /// Without the words beside the track, for a row that has them already.
    /// VoiceOver still hears them.
    pub fn without_words(mut self) -> Self {
        self.words = false;
        self
    }

    /// The sentence under the switch about what changes when it is on.
    pub fn note(mut self, sentence: impl Into<SharedString>) -> Self {
        self.note = Some(sentence.into());
        self
    }

    /// Gets the value a click, Space or VoiceOver asks for. A disabled switch
    /// does not call it.
    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let note = self
            .note
            .map(|sentence| note_line(self.id.clone(), sentence, cx));
        let mut switch = Toggle::new(self.id, self.checked)
            .name(self.label.clone())
            .leaves_the_focus();
        if !self.disabled {
            // Without a handler of its own it can still have the focus.
            let handler = self.on_change;
            switch = switch.on_flip(move |on, window, cx| {
                if let Some(handler) = &handler {
                    handler(&on, window, cx);
                }
            });
        }
        div()
            .flex()
            .flex_col()
            .gap(u(dimension::SPACE_4))
            .child(
                div()
                    .flex()
                    .when(self.at_the_end, |this| {
                        this.flex_row_reverse().justify_between()
                    })
                    .items_center()
                    .gap(u(dimension::SPACE_8))
                    .child(
                        div()
                            .debug_selector(|| "fp-switch-track".into())
                            .flex_none()
                            .when_some(self.frame.filter(|_| !self.disabled), |this, frame| {
                                this.track_focus(&frame)
                            })
                            .child(switch),
                    )
                    .children(self.words.then(|| {
                        div()
                            // Words too long for the row go on below, and the
                            // track stays at its end.
                            .when(self.at_the_end, |this| this.min_w(px(0.)))
                            .text_style(TextStyle::Body)
                            .text_color(if self.disabled {
                                colors.text_tertiary.hsla
                            } else {
                                colors.text_primary.hsla
                            })
                            .child(self.label)
                    })),
            )
            .children(note)
    }
}

/// The sentence under a switch, a node of its own, which VoiceOver reaches
/// right after the switch. A text without an id and a role writes no node at
/// all.
fn note_line(switch: ElementId, sentence: SharedString, cx: &App) -> impl IntoElement {
    div()
        .id((switch, "note"))
        // The tests find the node through this; in the app it is the plain
        // element.
        .test_support()
        .role(Role::Label)
        .aria_value(sentence.clone())
        .text_style(TextStyle::Callout)
        .text_color(cx.ds().colors.text_secondary.hsla)
        .child(prose(sentence))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::{Hsla, Modifiers, TestAppContext, px, size};

    use super::super::{Button, probe};
    use super::*;
    use crate::app::settings::ThemeChoice;
    use crate::ui::ds::tokens::contrast::ratio;
    use crate::ui::ds::tokens::{Mode, TEXT_SIZE_STANDARD};
    use crate::ui::ds::{self, A11yPrefs, Appearance};

    fn text(value: &'static str) -> SharedString {
        SharedString::new_static(value)
    }

    fn apply(cx: &mut TestAppContext, mode: Mode) {
        cx.update(|cx| {
            gpui_component::init(cx);
            ds::apply(
                cx,
                Appearance {
                    choice: if mode.is_dark() {
                        ThemeChoice::Dark
                    } else {
                        ThemeChoice::Light
                    },
                    prefs: A11yPrefs {
                        increase_contrast: mode.increased_contrast(),
                        ..A11yPrefs::default()
                    },
                    text_size: TEXT_SIZE_STANDARD,
                },
            );
        });
    }

    /// The opaque fills a window with one switch paints.
    fn fills(cx: &mut TestAppContext, checked: bool) -> Vec<Hsla> {
        let cx = probe::window(cx, move |_, _| {
            Switch::new("autolock", text("Lock when idle"))
                .checked(checked)
                .into_any_element()
        });
        cx.update(|window, _| {
            window
                .painted_quads()
                .into_iter()
                .filter_map(|quad| quad.background.as_solid())
                .map(|color| Hsla { a: 1.0, ..color })
                .collect()
        })
    }

    #[test]
    #[should_panic(expected = "a switch needs a name")]
    fn a_switch_needs_a_name_in_every_build() {
        let _ = Switch::new("unnamed", SharedString::default());
    }

    #[gpui::test]
    fn switch_on_is_never_copper(cx: &mut TestAppContext) {
        for mode in Mode::ALL {
            apply(cx, mode);
            let colors = mode.colors();
            let copper = [
                colors.accent_fill.hsla,
                colors.accent_fill_hover.hsla,
                colors.button_primary_bg.hsla,
            ];
            for checked in [true, false] {
                let painted = fills(cx, checked);
                assert!(
                    !painted.iter().any(|color| copper.contains(color)),
                    "{mode:?}, on: {checked}: {painted:?}"
                );
            }
            assert!(
                fills(cx, true).contains(&colors.switch_on_bg.hsla),
                "{mode:?}: on is switch_on_bg"
            );
        }
    }

    #[gpui::test]
    fn switch_has_role_name_and_state(cx: &mut TestAppContext) {
        let asked = Rc::new(Cell::new(None));
        let seen = asked.clone();
        let cx = probe::window(cx, move |_, _| {
            let seen = seen.clone();
            Switch::new("autolock", text("Lock when idle"))
                .checked(true)
                .note(text("After four minutes without input."))
                .on_change(move |checked, _, _| seen.set(Some(*checked)))
                .into_any_element()
        });
        let switch = cx.update(|window, _| {
            gpui_base::test_support::snapshots(window)
                .into_iter()
                .find(|element| element.role() == Some(Role::Switch))
                .expect("a switch node")
        });
        assert_eq!(switch.label(), Some("Lock when idle"));
        assert_eq!(switch.checked(), Some(true));

        cx.simulate_click(switch.bounds().center(), Modifiers::default());
        assert_eq!(asked.get(), Some(false), "a click asks for off");
    }

    /// The track of a switch that is off is hardly darker than what is behind
    /// it, so an edge goes around it.
    #[gpui::test]
    fn a_switch_that_is_off_has_an_edge(cx: &mut TestAppContext) {
        for checked in [false, true] {
            let cx = probe::window(cx, move |_, _| {
                Switch::new("autolock", text("Lock when idle"))
                    .checked(checked)
                    .into_any_element()
            });
            let track = cx.debug_bounds("fp-switch-track").expect("the track");
            let edge = cx.debug_bounds("fp-switch-edge");
            assert_eq!(edge, (!checked).then_some(track), "on: {checked}");
        }
    }

    /// Whoever looks at a switch sees where it is and which way it is turned,
    /// in every look: the edge of one that is off stands out from what is
    /// behind it, and so does the track of one that is on, and the thumb
    /// stands out from its track.
    #[gpui::test]
    fn a_switch_is_seen_off_and_on(cx: &mut TestAppContext) {
        for mode in Mode::ALL {
            apply(cx, mode);
            let colors = mode.colors();
            for checked in [false, true] {
                let window = probe::window(cx, move |_, _| {
                    Switch::new("autolock", text("Lock when idle"))
                        .checked(checked)
                        .into_any_element()
                });
                // Away from it: a switch is brighter under the pointer.
                let away = gpui::point(px(500.), px(500.));
                window.simulate_mouse_move(away, None, gpui::Modifiers::default());
                let thumb = window.debug_bounds("fp-toggle-thumb").expect("the thumb");
                let track = window.debug_bounds("fp-switch-track").expect("the track");
                let drawn = window.update(|window, _| {
                    let scale = window.scale_factor();
                    let quads = window.painted_quads().into_iter();
                    quads
                        .filter_map(|quad| {
                            let size = quad.bounds.size.map(|side| px(side.0 / scale));
                            Some((size, quad.background.as_solid()?, quad.border_color))
                        })
                        .collect::<Vec<_>>()
                });
                let near = |a: gpui::Size<gpui::Pixels>, b: gpui::Size<gpui::Pixels>| {
                    (a.width - b.width).abs() < px(1.) && (a.height - b.height).abs() < px(1.)
                };
                let of = |part: gpui::Size<gpui::Pixels>| {
                    drawn.iter().filter(move |(size, ..)| near(*size, part))
                };
                let thumb = of(thumb.size).next_back().expect("its color").1;
                let mut grounds = of(track.size).map(|(_, fill, _)| *fill);
                let ground = grounds.rfind(|fill| fill.a > 0.).expect("its color");
                let edge = of(track.size).next_back().expect("its edge").2;
                let seen = if checked { ground } else { edge };
                let rgb = |color: Hsla| {
                    let color = gpui::Rgba::from(color);
                    let [r, g, b] = [color.r, color.g, color.b].map(|part| {
                        // From 0 to 1, so it fits.
                        (part * 255.).round() as u32
                    });
                    r << 16 | g << 8 | b
                };
                let says = format!("{mode:?}, on: {checked}");
                let inside = ratio(rgb(thumb), rgb(ground));
                assert!(inside >= 3., "{says}: the thumb has {inside:.2}");
                for behind in [colors.bg_window, colors.bg_entry] {
                    let outside = ratio(rgb(seen), behind.rgb);
                    assert!(outside >= 3., "{says}: the switch has {outside:.2}");
                }
            }
        }
    }

    /// Tab shows the ring around the track and takes it to the button after
    /// the switch, and a click does not show it.
    #[gpui::test]
    fn the_switch_shows_the_focus_ring_for_the_keyboard_only(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |window, _| {
            window.set_rem_size(px(TEXT_SIZE_STANDARD));
            div()
                .p(px(8.))
                .child(Switch::new("autolock", text("Lock when idle")).checked(true))
                .child(Button::secondary("done", text("Done")))
                .into_any_element()
        });
        let track = probe::assert_keyboard_focus_ring(cx, "fp-switch-track");
        assert_eq!(
            track.size,
            size(px(36.), px(20.)),
            "the ring goes around the track"
        );
    }

    /// The sentence under a switch is a node of its own, a label with the
    /// sentence as its value, drawn below the switch.
    #[gpui::test]
    fn a_switch_note_is_a_node_with_its_sentence(cx: &mut TestAppContext) {
        const NOTE: &str = "After four minutes without input.";
        let cx = probe::window(cx, |_, _| {
            Switch::new("autolock", text("Lock when idle"))
                .checked(true)
                .note(text(NOTE))
                .into_any_element()
        });
        let nodes = cx.update(|window, _| gpui_base::test_support::snapshots(window));
        let switch = nodes
            .iter()
            .find(|node| node.role() == Some(Role::Switch))
            .expect("a switch node");
        let note = nodes
            .iter()
            .find(|node| node.role() == Some(Role::Label) && node.value() == Some(NOTE))
            .unwrap_or_else(|| panic!("a label node with the sentence: {nodes:?}"));
        assert!(note.visible(), "the sentence is drawn: {note:?}");
        assert!(
            note.bounds().top() >= switch.bounds().bottom(),
            "the sentence is below the switch: {note:?}, switch {switch:?}"
        );
    }
    /// In a list of settings the track stands at the end of the line, and the
    /// label still belongs to it.
    #[gpui::test]
    fn the_track_can_stand_at_the_end(cx: &mut TestAppContext) {
        let changed = Rc::new(Cell::new(None));
        let kept = changed.clone();
        let cx = probe::window(cx, move |_, _| {
            let kept = kept.clone();
            let switch = Switch::new("symbols", text("Symbols"))
                .at_the_end()
                .on_change(move |on, _, _| kept.set(Some(*on)));
            div().w(px(300.)).child(switch).into_any_element()
        });
        let track = cx.debug_bounds("fp-switch-track").expect("the track");
        assert_eq!(track.right(), px(300.));
        cx.simulate_click(track.center(), Modifiers::default());
        assert_eq!(changed.get(), Some(true));
    }

    /// Words that are too long for the row take a second line.
    #[gpui::test]
    fn long_words_leave_the_track_at_the_end(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |_, _| {
            let words = text("No characters that somebody could take for each other");
            let switch = Switch::new("alike", words).at_the_end();
            let row = div().debug_selector(|| "row".into()).child(switch);
            div().w(px(160.)).child(row).into_any_element()
        });
        let row = cx.debug_bounds("row").expect("the row");
        let track = cx.debug_bounds("fp-switch-track").expect("the track");
        assert_eq!(track.right(), px(160.));
        assert_eq!(
            track.size,
            cx.debug_bounds("fp-switch-edge").expect("its edge").size
        );
        assert!(row.size.height > px(30.), "one line: {row:?}");
    }

    /// A row that has the words already gets the track alone.
    #[gpui::test]
    fn the_words_can_stand_elsewhere(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |_, _| {
            let switch = Switch::new("login", text("Start with the Mac")).without_words();
            let around = div().debug_selector(|| "around".into()).child(switch);
            div().flex().child(around).into_any_element()
        });
        let around = cx.debug_bounds("around").expect("what is around it");
        let track = cx.debug_bounds("fp-switch-track").expect("the track");
        assert_eq!(around.size.width, track.size.width);
    }
}
