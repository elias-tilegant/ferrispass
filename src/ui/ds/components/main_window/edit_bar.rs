//! The bar of the editor in the title zone of the entry: how much is not
//! saved and the ways on.
//!
//! Leaving with changes asks here and not in a dialog, [`EditBar::asks`]. The
//! question is never cut; where it has no room beside its answers it goes on
//! below them. After a save that failed the bar has three ways on, or two where
//! no further save can work, [`EditBar::failed`].

use std::rc::Rc;

use gpui::{
    App, ClickEvent, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, accesskit::Live, div, prelude::FluentBuilder as _, px,
};

use super::super::AccessibilityId;
use super::super::button::PRESSED_OPACITY;
use super::super::keycap::{keys_text, parse_keys};
use super::control::{Press, QuietVerb, outside_ring, with_keys};
use super::list_head::ZONE;
use super::name::{Fitting, tip, yields};
use super::nodes::{announced, spoken};
use super::prose::prose;
use super::{EntryShape, EntryStep};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::{Mode, dimension};
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The save button in the bar of the editor. While it can save, it is the one
/// copper surface of the window: an entry that is edited has no main action.
#[derive(IntoElement)]
pub struct SaveButton {
    press: Press,
    keys: &'static str,
    /// Fewer words for a narrow entry.
    short: Option<SharedString>,
    /// What VoiceOver reads after the label, where the bar does not show it.
    unsaved: Option<SharedString>,
    narrow: bool,
    calm: bool,
    ringed: bool,
}

impl SaveButton {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            press: Press::new(id, label),
            keys: "cmd-s",
            short: None,
            unsaved: None,
            narrow: false,
            calm: false,
            ringed: false,
        }
    }

    /// Something is wrong, and a press leads there instead of saving.
    /// `reason` is what VoiceOver reads after the label.
    pub fn calm(mut self, reason: impl Into<SharedString>) -> Self {
        self.calm = true;
        self.press.description = Some(reason.into());
        self
    }

    /// Fewer words, for a narrow entry. VoiceOver reads the label, and a
    /// tooltip shows it.
    pub fn short(mut self, words: impl Into<SharedString>) -> Self {
        self.short = Some(words.into());
        self
    }

    /// The focus handle of the caller, who moves the focus here after a save
    /// that failed.
    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.press = self.press.focus(Some(focus));
        self
    }

    /// Draws the focus ring without the focus, for a picture of it.
    pub fn ringed(mut self, ringed: bool) -> Self {
        self.ringed = ringed;
        self
    }

    /// It says more than "Save".
    fn says_more(&self) -> bool {
        (self.short.as_ref()).is_some_and(|short| *short != self.press.name)
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.press = self.press.identified(id);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.press.handler = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for SaveButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // The count is there in debug builds only.
        #[cfg(debug_assertions)]
        if !self.calm {
            super::super::copper::note(window, cx);
        }
        let ds = cx.ds();
        let colors = ds.colors;
        let (surface, hover, ink) = if self.calm {
            (
                colors.bg_entry_hover.hsla,
                colors.bg_entry_hover.hsla,
                colors.text_secondary.hsla,
            )
        } else {
            (
                colors.button_primary_bg.hsla,
                colors.button_primary_hover.hsla,
                colors.button_primary_text.hsla,
            )
        };
        let edged = self.calm && matches!(ds.mode, Mode::Dark | Mode::DarkHc);
        let keys = keys_text(&parse_keys(self.keys));
        let label = self
            .short
            .filter(|_| self.narrow)
            .unwrap_or_else(|| self.press.name.clone());
        // A narrow one says less and leaves its keys out.
        let whole = (self.narrow).then(|| with_keys(&self.press.name, Some(&keys)));
        let ring = self.ringed;
        let body = div()
            .debug_selector(|| "fp-save-button".into())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h(u(dimension::HEIGHT_CONTROL))
            .px(u(14.))
            .gap(u(dimension::SPACE_8))
            .rounded_full()
            .bg(surface)
            .whitespace_nowrap()
            .text_style(TextStyle::Headline)
            .text_color(ink)
            .hover(move |style| style.bg(hover))
            .child(label)
            .when(!self.narrow, |this| {
                this.child(div().text_style(TextStyle::Caption).child(keys.clone()))
            })
            .when(edged, |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded_full()
                        .border_1()
                        .border_color(colors.border_separator.hsla),
                )
            });
        let (button, ringed) = self.press.make(body, window, cx);
        spoken(
            button
                .active(|style| style.opacity(PRESSED_OPACITY))
                .when_some(self.unsaved, |this, count| this.aria_value(count))
                .when_some(whole, |this, whole| this.tooltip(tip(whole)))
                .aria_keyshortcuts(keys),
        )
        .children((ringed || ring).then(|| outside_ring(colors.focus_ring.hsla, None)))
    }
}

/// What the start of the bar says.
enum Says {
    /// How many changes there are, in all words and in few, and whether it
    /// stays where there is little room.
    Count(SharedString, SharedString, bool),
    /// The question.
    Asks(SharedString),
}

/// How far the save button stands from the verb before it, in points. The ring
/// of a verb that has the keyboard keeps clear of it.
const BEFORE_SAVE: f32 = dimension::SPACE_4;
const APART: f32 = 10.;

/// The bar of the editor: how much is not saved, or the question on leaving,
/// and the ways on.
#[derive(IntoElement)]
pub struct EditBar {
    id: ElementId,
    shape: EntryShape,
    says: Says,
    knowing: Option<SharedString>,
    verbs: Vec<QuietVerb>,
    save: Option<SaveButton>,
}

impl EditBar {
    /// `count` says how many changes there are and that they are not saved,
    /// `short` the same for an entry without the room for it. Both are empty
    /// while nothing changed. `cancel` leaves the editor.
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        count: impl Into<SharedString>,
        short: impl Into<SharedString>,
        cancel: QuietVerb,
        save: SaveButton,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            says: Says::Count(count.into(), short.into(), true),
            knowing: None,
            verbs: vec![cancel],
            save: Some(save),
        }
    }

    /// Somebody leaves with changes: `question` asks whether to save first.
    /// VoiceOver reads it out at once. The place they were going to opens
    /// after the answer. `keep` goes on editing; the caller gives it the
    /// focus, and it shows its ring however the question came up.
    pub fn asks(
        id: impl Into<ElementId>,
        shape: EntryShape,
        question: impl Into<SharedString>,
        discard: QuietVerb,
        keep: QuietVerb,
        save: SaveButton,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            says: Says::Asks(question.into()),
            knowing: None,
            verbs: vec![discard, keep.rings_for_any_focus()],
            save: Some(save),
        }
    }

    /// What somebody has to know before they discard something: "You copied the new
    /// password." It has a line of its own below the question or the count and is
    /// read out with it.
    pub fn knowing(mut self, words: impl Into<Option<SharedString>>) -> Self {
        self.knowing = words.into();
        self
    }

    /// Saving failed, and an [`EditSays::failed`](super::EditSays::failed)
    /// says why. `discard` goes back to what is in the file, `close` leaves
    /// with the changes kept in the open vault, and `save` tries once more, if
    /// that can work. The count goes first where the room beside three ways on
    /// gets small.
    pub fn failed(
        id: impl Into<ElementId>,
        shape: EntryShape,
        count: impl Into<SharedString>,
        short: impl Into<SharedString>,
        discard: QuietVerb,
        close: QuietVerb,
        save: impl Into<Option<SaveButton>>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            says: Says::Count(count.into(), short.into(), false),
            knowing: None,
            verbs: vec![discard, close],
            save: save.into(),
        }
    }
}

impl RenderOnce for EditBar {
    fn render(mut self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let shape = self.shape;
        let stacked = shape.stacked();
        let left = if shape.narrow() {
            dimension::SPACE_6
        } else {
            shape.label() + shape.gap()
        };
        if let Some(save) = &mut self.save {
            save.narrow = shape.narrow();
        }
        // The labels of the fields say what changed where the bar has no room
        // to count. They are not heard from up here, so the button has it, or
        // "Close" where there is no button.
        let full = shape.step() == EntryStep::Full;
        let counts = !stacked && (full || !matches!(self.says, Says::Count(_, _, false)));
        let mut verbs = self.verbs;
        if let Says::Count(words, ..) = &self.says
            && !words.is_empty()
            && !counts
        {
            if let Some(save) = &mut self.save {
                save.unsaved = Some(words.clone());
            } else if let Some(close) = verbs.pop() {
                verbs.push(close.description(words.clone()));
            }
        }
        // Three long answers are more than a row holds before the entry is
        // narrow, so the button keeps its words and its keys, and the others
        // give way.
        let button_says_more = self.save.as_ref().is_some_and(SaveButton::says_more);
        let gives_way = shape.tight() && button_says_more && matches!(self.says, Says::Asks(..));
        let verbs: Vec<_> = verbs
            .into_iter()
            .map(|verb| {
                let verb = verb.in_shape(shape);
                let verb = if gives_way { verb.in_few_words() } else { verb };
                if gives_way || shape.narrow() {
                    verb.keys_unseen()
                } else {
                    verb
                }
            })
            .collect();
        let says = div()
            .id(self.id)
            .debug_selector(|| "fp-edit-count".into())
            .flex()
            .min_w(px(0.));
        let before = match self.says {
            Says::Asks(..) => APART - dimension::SPACE_4,
            Says::Count(..) => BEFORE_SAVE,
        };
        let save = (self.save).map(|save| div().flex_none().ml(u(before)).child(save));
        // The verbs keep their place in the title zone. What has no room
        // beside them goes on below, the first in the bar last.
        let bar = div()
            .debug_selector(|| "fp-edit-bar".into())
            .flex()
            .w_full()
            .items_center()
            .justify_end()
            .gap_x(u(dimension::SPACE_4));
        let verbs = verbs.into_iter().map(IntoElement::into_any_element);
        let verbs = verbs.chain(save.map(IntoElement::into_any_element));
        let verbs = div()
            .debug_selector(|| "fp-edit-verbs".into())
            .flex()
            .flex_wrap()
            .max_w_full()
            .min_h(u(ZONE))
            // Two rows of them have the room over and under them that one has.
            // What scrolls below begins and fades in there. A quarter of a
            // point less, or rounding makes a bar with one row higher.
            .py(u((ZONE - dimension::HEIGHT_CONTROL) / 2. - 0.25))
            .items_center()
            .content_center()
            .justify_end()
            .gap(u(dimension::SPACE_4))
            .children(verbs);
        let knowing = self.knowing;
        // It begins where the words above it do.
        let mut in_from = 0.;
        let bar = match self.says {
            Says::Count(words, short, _) => {
                let shown = !words.is_empty() && counts;
                if shown {
                    in_from = left;
                }
                let long = full.then(|| words.clone());
                let height = u(TextStyle::Callout.line_height());
                // The words begin where the values do, the longer ones too.
                // Only where the short ones have no room there, what is
                // before them gives way.
                let before = yields(div().w(u(left)).min_w(px(0.)));
                let wordings = long.into_iter().chain([short.clone()]);
                let counted = Fitting::new(wordings, height).asking_for(short);
                let says = says
                    .flex_1()
                    .text_style(TextStyle::Callout)
                    .text_color(colors.text_secondary.hsla)
                    .when(shown, |this| this.child(before).child(counted));
                let words = Some(words).filter(|words| !words.is_empty());
                let says_all: Vec<_> = words.into_iter().chain(knowing.clone()).collect();
                let says = if says_all.is_empty() {
                    says.into_any_element()
                } else {
                    announced(says, says_all.join(". "), Live::Polite).into_any_element()
                };
                bar.child(says).child(verbs)
            }
            Says::Asks(question) => {
                let words = prose(question.clone())
                    .debug_selector(|| "fp-edit-question".into())
                    .min_w(px(0.));
                // What is before the words gives way first. With a line below
                // it that needs the room, the question begins where that does.
                let left = if knowing.is_some() { 0. } else { left };
                let before = div().flex_1().min_w(px(0.)).max_w(u(left));
                let says_all = match &knowing {
                    Some(knowing) => format!("{question} {knowing}").into(),
                    None => question,
                };
                // The question is what the verbs answer, so it is never left
                // out and never cut. It comes first for VoiceOver, wherever
                // it stands.
                let says = says
                    .text_style(TextStyle::Headline)
                    .text_color(colors.text_primary.hsla)
                    .max_w_full()
                    .map(|this| {
                        if stacked {
                            this.w_full().pb(u(dimension::SPACE_8))
                        } else {
                            // A long one goes under its answers here as well.
                            // The room over and under it is no more than the
                            // zone has, so it moves nothing beside them.
                            this.flex_auto().py(u(dimension::SPACE_8)).child(before)
                        }
                    })
                    .child(words);
                bar.flex_wrap_reverse()
                    .child(announced(says, says_all, Live::Assertive))
                    .child(verbs)
            }
        };
        let Some(knowing) = knowing else {
            return bar;
        };
        let knowing = prose(knowing)
            .debug_selector(|| "fp-edit-knowing".into())
            // It belongs to the bar, so it is nearer to that than to the entry
            // below.
            .mt(u(-dimension::SPACE_6))
            .pb(u(dimension::SPACE_16))
            .pl(u(in_from))
            .text_style(TextStyle::Body)
            .text_color(colors.text_primary.hsla);
        div().flex().flex_col().w_full().child(bar).child(knowing)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, Role, TestAppContext, VisualTestContext};

    use super::super::super::probe;
    use super::super::nodes::heard;
    use super::*;

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    fn save(calm: bool) -> SaveButton {
        let save = SaveButton::new("save", "Save");
        if calm {
            save.calm("The system number has two digits.")
        } else {
            save
        }
    }

    /// The count waits until VoiceOver is done, and the question on leaving is
    /// read out at once, each in full also where a narrow entry shows less. The question comes
    /// before its answers. The buttons keep their whole names.
    #[gpui::test]
    fn the_bar_counts_and_asks(cx: &mut TestAppContext) {
        for step in [EntryStep::Full, EntryStep::Narrow, EntryStep::Stacked] {
            let shape = EntryShape::of(step);
            let said = heard::of(cx, move |_, _| {
                let verb = |id: &'static str, words: &'static str| QuietVerb::new(id, words);
                div()
                    .child(EditBar::new(
                        "count",
                        shape,
                        "3 changes, not saved",
                        "3 changes",
                        verb("cancel", "Cancel"),
                        save(false),
                    ))
                    .child(EditBar::asks(
                        "ask",
                        shape,
                        "Save first?",
                        verb("discard", "Discard").short("No"),
                        verb("keep", "Keep editing").short("Back"),
                        save(true),
                    ))
                    .into_any_element()
            });
            assert_eq!(
                heard::read_out(&said),
                [
                    ("3 changes, not saved", Live::Polite),
                    ("Save first?", Live::Assertive),
                ],
                "{step:?}"
            );
            // What is read out is a text with a value, everything else is named.
            let seen: Vec<_> = said
                .iter()
                .map(|node| match node.role {
                    Role::Label => (node.role, node.value.as_str()),
                    role => (role, node.name.as_str()),
                })
                .collect();
            let button = Role::Button;
            assert_eq!(
                seen,
                [
                    (Role::Label, "3 changes, not saved"),
                    (button, "Cancel"),
                    (button, "Save"),
                    (Role::Label, "Save first?"),
                    (button, "Discard"),
                    (button, "Keep editing"),
                    (button, "Save"),
                ],
                "{step:?}"
            );
            assert_eq!(said[2].description, "");
            assert_eq!(said[6].description, "The system number has two digits.");
            // Nobody hears the count from the button where the bar shows it.
            let unsaved = match step {
                EntryStep::Stacked => "3 changes, not saved",
                _ => "",
            };
            assert_eq!([&said[2].value, &said[6].value], [unsaved, ""], "{step:?}");
        }
    }

    /// The count for a bar without room for the whole sentence.
    const SHORT_COUNT: &str = "Zwei Änderungen";

    /// The bar in an entry `width` pixels wide while text is set at `points`,
    /// with the count or the question.
    fn bar(cx: &mut TestAppContext, width: f32, points: f32, asks: bool) -> &mut VisualTestContext {
        in_an_entry(cx, width, points, move |shape| {
            if asks {
                EditBar::asks(
                    "bar",
                    shape,
                    "Erst sichern?",
                    QuietVerb::new("discard", "Verwerfen"),
                    QuietVerb::new("keep", "Weiter bearbeiten").short("Bleiben"),
                    SaveButton::new("save", "Sichern"),
                )
            } else {
                EditBar::new(
                    "bar",
                    shape,
                    "Zwei Änderungen, nicht gesichert",
                    SHORT_COUNT,
                    QuietVerb::new("cancel", "Abbrechen"),
                    SaveButton::new("save", "Sichern"),
                )
            }
        })
    }

    fn in_an_entry(
        cx: &mut TestAppContext,
        width: f32,
        points: f32,
        bar: impl Fn(EntryShape) -> EditBar + 'static,
    ) -> &mut VisualTestContext {
        let cx = probe::window(cx, move |_, _| {
            let shape = EntryShape::for_width(px(width), px(points));
            let column = super::super::EntryColumn::new("entry", "Entry", shape).bar(bar(shape));
            div()
                .w(px(width))
                .h(px(300.))
                .child(column)
                .into_any_element()
        });
        cx.update(|window, cx| {
            gpui_component::Theme::global_mut(cx).font_size = px(points);
            window.refresh();
            window.draw(cx).clear(cx);
        });
        draw(cx);
        cx
    }

    /// The count begins where the values of the entry do, as long as its short
    /// words have room between there and the verbs. Where they do not, they
    /// begin further left and are whole.
    #[gpui::test]
    fn the_count_begins_with_the_values(cx: &mut TestAppContext) {
        let (mut few, mut moved) = (0, 0);
        let mut short = Vec::new();
        let cancels = [
            "Cancel",
            "Discard the changes",
            "Discard all of the changes",
        ];
        let widths = (521..=700).step_by(12);
        for (cancel, width) in cancels
            .iter()
            .flat_map(|c| widths.clone().map(move |w| (*c, w)))
        {
            let shape = EntryShape::for_width(px(width as f32), px(13.));
            let left = px(shape.label() + shape.gap());
            let cx = in_an_entry(cx, width as f32, 13., move |shape| {
                EditBar::new(
                    "bar",
                    shape,
                    "Two changes, not saved",
                    "2 changes",
                    QuietVerb::new("cancel", cancel),
                    SaveButton::new("save", "Save"),
                )
            });
            let mut of = |name: &'static str| cx.debug_bounds(name);
            let long = of("fp-wording-0");
            let shown = long.or(of("fp-wording-last")).expect("the count");
            let (all, verbs) = (of("fp-edit-bar").unwrap(), of("fp-edit-verbs").unwrap());
            let room = verbs.left() - all.left();
            if long.is_none() {
                short.push(shown.size.width);
            }
            if room < left + short.first().copied().unwrap_or(shown.size.width) {
                assert!(long.is_none(), "{width}: the long words are never moved");
                moved += 1;
                continue;
            }
            few += u32::from(room < left * 2.);
            assert_eq!(shown.left() - all.left(), left, "{width}");
        }
        assert!(few > 3, "{few} bars with little room");
        assert!(moved > 0, "a bar where the short words begin further left");
        let whole = short[0];
        assert!(short.iter().all(|width| *width == whole), "{short:?}");
    }

    /// The count is never cut: where the long words have no room beside the
    /// verbs, the short ones take their place, in every entry that is not
    /// stacked and at both text sizes. 628 is the entry of a window of 1180.
    #[gpui::test]
    fn the_count_is_never_cut(cx: &mut TestAppContext) {
        let mut seen = std::collections::BTreeSet::new();
        // How wide the short words are, whole, at each size.
        let whole = [13., 15.].map(|points| {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(points));
                div()
                    .flex()
                    .child(
                        div()
                            .debug_selector(|| "whole".into())
                            .text_style(TextStyle::Callout)
                            .child(SHORT_COUNT),
                    )
                    .into_any_element()
            });
            (
                points,
                cx.debug_bounds("whole").expect("the words").size.width,
            )
        });
        for (width, points) in [
            (628., 13.),
            (628., 15.),
            (601., 13.),
            (560., 13.),
            (530., 13.),
            (521., 13.),
            (400., 13.),
            (341., 13.),
        ] {
            let cx = bar(cx, width, points, false);
            let long = cx.debug_bounds("fp-wording-0");
            let short = cx.debug_bounds("fp-wording-last");
            let shown = long.or(short).expect("the count");
            assert!(long.is_none() || short.is_none(), "one of the two");
            let verb = cx.debug_bounds("fp-quiet-verb").expect("the verb");
            assert!(
                shown.right() <= verb.left(),
                "{width} at {points}: {shown:?} {verb:?}"
            );
            let (_, whole) = whole.into_iter().find(|(at, _)| *at == points).unwrap();
            assert!(
                shown.size.width >= whole,
                "{width} at {points}: {shown:?} of {whole:?}"
            );
            seen.insert(long.is_some());
        }
        assert_eq!(seen.len(), 2, "both wordings are used");
    }

    /// The question on leaving shows at every width, inside the entry and
    /// beside or under its answers, never over them.
    #[gpui::test]
    fn the_question_shows_at_every_width(cx: &mut TestAppContext) {
        for (width, points, under) in [
            (628., 13., false),
            (628., 15., false),
            (420., 13., false),
            (360., 13., true),
            (360., 15., true),
            (320., 13., true),
        ] {
            let cx = bar(cx, width, points, true);
            let question = cx.debug_bounds("fp-edit-question").expect("the question");
            let zone = cx.debug_bounds("fp-entry-zone").expect("the zone");
            let save = cx.debug_bounds("fp-save-button").expect("the button");
            let verbs = cx.debug_bounds("fp-edit-verbs").expect("the answers");
            let step = format!("{width} at {points}: {question:?} {verbs:?}");
            assert!(question.bottom() <= zone.bottom(), "{step}: {question:?}");
            assert!(save.right() <= px(width), "{step}: {save:?}");
            assert_eq!(question.top() >= save.bottom(), under, "{step}");
            if !under {
                assert!(question.right() <= verbs.left(), "{step}");
            }
        }
    }

    /// What somebody has to know for the answer stands below the question and
    /// begins where that does, inside the entry at every width. VoiceOver reads
    /// both in one go.
    #[gpui::test]
    fn what_there_is_to_know_stands_below_the_question(cx: &mut TestAppContext) {
        const KNOWING: &str = "Du hast das neue Passwort kopiert. Wenn es schon gilt, sichere es \
                               hier.";
        let asks = |shape| {
            EditBar::asks(
                "bar",
                shape,
                "Erst sichern?",
                QuietVerb::new("discard", "Verwerfen"),
                QuietVerb::new("keep", "Weiter bearbeiten").short("Bleiben"),
                SaveButton::new("save", "Sichern"),
            )
            .knowing(SharedString::from(KNOWING))
        };
        for (width, points) in [
            (900., 13.),
            (628., 13.),
            (628., 15.),
            (560., 13.),
            (420., 13.),
            (360., 15.),
            (320., 13.),
        ] {
            let cx = in_an_entry(cx, width, points, asks);
            let mut of = |name: &'static str| cx.debug_bounds(name).expect(name);
            let (question, knowing) = (of("fp-edit-question"), of("fp-edit-knowing"));
            let (zone, save) = (of("fp-entry-zone"), of("fp-save-button"));
            let step = format!("{width} at {points}: {question:?} {knowing:?}");
            assert_eq!(question.left(), knowing.left(), "{step}");
            assert!(question.bottom() <= knowing.top(), "{step}");
            assert!(save.bottom() <= knowing.top(), "{step}: {save:?}");
            assert!(knowing.right() <= px(width), "{step}");
            assert!(knowing.bottom() <= zone.bottom(), "{step}: {zone:?}");
        }
        let said = heard::of(cx, move |_, _| {
            asks(EntryShape::of(EntryStep::Full)).into_any_element()
        });
        let all = format!("Erst sichern? {KNOWING}");
        assert_eq!(heard::read_out(&said), [(all.as_str(), Live::Assertive)]);
    }

    /// The same below the ways on after a save that failed. It begins where the
    /// count does, or at the edge of the entry where the count has no room.
    #[gpui::test]
    fn what_there_is_to_know_stands_below_a_failed_save(cx: &mut TestAppContext) {
        const KNOWING: &str = "Du hast das neue Passwort kopiert. Wenn es schon gilt, verwirf es \
                               nicht.";
        const COUNT: &str = "3 Änderungen, nicht gesichert";
        let failed = |shape| {
            EditBar::failed(
                "bar",
                shape,
                COUNT,
                "3 Änderungen",
                QuietVerb::new("discard", "Verwerfen"),
                QuietVerb::new("close", "Schließen"),
                SaveButton::new("save", "Erneut sichern").short("Sichern"),
            )
            .knowing(SharedString::from(KNOWING))
        };
        for (width, points) in [
            (900., 13.),
            (628., 13.),
            (628., 15.),
            (560., 13.),
            (420., 13.),
            (360., 15.),
            (320., 13.),
        ] {
            let cx = in_an_entry(cx, width, points, failed);
            let mut of = |name: &'static str| cx.debug_bounds(name).expect(name);
            let (verbs, knowing) = (of("fp-edit-verbs"), of("fp-edit-knowing"));
            let (zone, save) = (of("fp-entry-zone"), of("fp-save-button"));
            let step = format!("{width} at {points}: {verbs:?} {knowing:?}");
            assert!(save.bottom() <= knowing.top(), "{step}: {save:?}");
            assert!(knowing.left() >= zone.left(), "{step}: {zone:?}");
            assert!(knowing.right() <= px(width), "{step}");
            assert!(knowing.bottom() <= zone.bottom(), "{step}: {zone:?}");
        }
        for step in [EntryStep::Full, EntryStep::Stacked] {
            let shape = EntryShape::of(step);
            let said = heard::of(cx, move |_, _| failed(shape).into_any_element());
            let all = format!("{COUNT}. {KNOWING}");
            assert_eq!(heard::read_out(&said), [(all.as_str(), Live::Polite)]);
        }
    }

    /// What a save does to an entry that was deleted takes many words. In an
    /// entry that is not narrow the answers stand in one row all the same, and
    /// "keep" has its long words wherever there is room for them. A narrow one
    /// shows no keys, whatever the button says.
    #[gpui::test]
    fn the_answers_stand_in_one_row(cx: &mut TestAppContext) {
        const LONG: &str = "Wiederherstellen und sichern";
        // How wide "keep" and the whole row are.
        let mut row = |width: f32, points: f32, words: &'static str, keys: bool| {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(points));
                let shape = EntryShape::for_width(px(width), px(points));
                let discard = QuietVerb::new("discard", "Verwerfen");
                let bar = EditBar::asks(
                    "bar",
                    shape,
                    "Erst sichern?",
                    if keys {
                        discard.keys("cmd-backspace")
                    } else {
                        discard
                    },
                    QuietVerb::new("keep", "Weiter bearbeiten").short("Bleiben"),
                    SaveButton::new("save", words).short("Sichern"),
                );
                div()
                    .debug_selector(|| "whole".into())
                    .w(px(width - 2. * shape.margin()))
                    .child(bar)
                    .into_any_element()
            });
            let whole = cx.debug_bounds("whole").expect("the bar");
            let verbs = cx.debug_bounds("fp-edit-verbs").expect("the answers");
            let keep = cx.debug_bounds("fp-quiet-verb").expect("the last verb");
            let save = cx.debug_bounds("fp-save-button").expect("the button");
            let step = format!("{width} at {points}: {keep:?} {save:?}");
            assert_eq!(keep.center().y, save.center().y, "{step}");
            assert!(keep.right() <= save.left(), "{step}");
            assert!(verbs.left() >= whole.left(), "{step}");
            assert!(save.right() <= whole.right() + px(0.5), "{step}");
            (keep.size.width, verbs.size.width)
        };
        for (width, points, fewer) in [
            (521., 13., true),
            (600., 13., true),
            (602., 15., true),
            (628., 15., true),
            // The letters of the tests are wider than those of macOS, so the
            // first width with the long words is not one of these.
            (628., 13., false),
            (725., 15., false),
        ] {
            let (beside_many, _) = row(width, points, LONG, true);
            let (beside_few, _) = row(width, points, "Sichern", true);
            assert_eq!(beside_many < beside_few, fewer, "{width} at {points}");
        }
        for (width, points) in [(520., 13.), (400., 13.), (600., 15.), (400., 15.)] {
            let keyed = row(width, points, LONG, true);
            assert_eq!(keyed, row(width, points, LONG, false), "{width}");
        }
        let (_, keyed) = row(521., 13., "Sichern", true);
        assert!(keyed > row(521., 13., "Sichern", false).1, "there is room");
    }

    /// A narrow entry says "Save" on a button that takes the entry out of the
    /// trash. The tooltip has its whole name and its keys. With all of it on
    /// the button there is none.
    #[gpui::test]
    fn a_button_that_says_less_has_a_tooltip(cx: &mut TestAppContext) {
        for (step, tips) in [
            (EntryStep::Full, false),
            (EntryStep::NoCopiedDots, false),
            (EntryStep::Narrow, true),
            (EntryStep::Stacked, true),
        ] {
            let cx = probe::window(cx, move |_, _| {
                EditBar::new(
                    "bar",
                    EntryShape::of(step),
                    "",
                    "",
                    QuietVerb::new("cancel", "Cancel"),
                    SaveButton::new("save", "Restore and save").short("Save"),
                )
                .into_any_element()
            });
            let save = cx.debug_bounds("fp-save-button").expect("the button");
            let tip = heard::tooltip_at(cx, save.center());
            assert_eq!(tip.is_some(), tips, "{step:?}");
        }
    }

    /// A long question and long German verbs, at every width: the question
    /// takes as many lines as it needs and the verbs go on below each other
    /// before one lies on another.
    #[gpui::test]
    fn the_bar_has_room_for_long_words(cx: &mut TestAppContext) {
        let mut under_unstacked = 0;
        for width in [250., 320., 350., 400., 521., 551., 601., 628.] {
            let cx = probe::window(cx, move |_, _| {
                let shape = EntryShape::for_width(px(width), px(13.));
                let bar = EditBar::asks(
                    "bar",
                    shape,
                    "Sollen die Änderungen an diesem Eintrag gesichert werden?",
                    QuietVerb::new("discard", "Verwerfen"),
                    QuietVerb::new("keep", "Weiterbearbeiten"),
                    SaveButton::new("save", "Speichern"),
                );
                div()
                    .debug_selector(|| "whole".into())
                    .ml(px(100.))
                    .w(u(width - 2. * shape.margin()))
                    .child(bar)
                    .into_any_element()
            });
            let whole = cx.debug_bounds("whole").expect("the bar");
            let question = cx.debug_bounds("fp-edit-question").expect("the question");
            let save = cx.debug_bounds("fp-save-button").expect("the button");
            let verb = cx.debug_bounds("fp-quiet-verb").expect("the last verb");
            let verbs = cx.debug_bounds("fp-edit-verbs").expect("the answers");
            for part in [question, verbs, save, verb] {
                assert!(part.left() >= whole.left(), "{width}: {part:?}");
                assert!(part.right() <= whole.right() + px(0.5), "{width}: {part:?}");
                assert!(part.bottom() <= whole.bottom() + px(0.5), "{width}");
            }
            assert!(!question.intersects(&verbs), "{width}: {question:?}");
            assert!(!verb.intersects(&save), "{width}: {verb:?} {save:?}");
            // The name of the entry comes next, in a box of its own.
            if question.top() >= verbs.bottom() {
                let free = whole.bottom() - question.bottom();
                assert!(free >= px(dimension::SPACE_8 - 0.5), "{width}: {free:?}");
                let shape = EntryShape::for_width(px(width), px(13.));
                under_unstacked += usize::from(!shape.stacked());
            }
        }
        assert!(
            under_unstacked > 0,
            "beside its answers it needs no such room"
        );
    }

    /// The save button takes the copper from the main action, which an
    /// edited entry has not, and none while something is wrong.
    #[cfg(debug_assertions)]
    #[gpui::test]
    fn only_a_button_that_saves_is_copper(cx: &mut TestAppContext) {
        for (calm, surfaces) in [(false, 1), (true, 0)] {
            let cx = probe::window(cx, move |_, _| save(calm).into_any_element());
            assert_eq!(
                cx.update(|window, cx| super::super::super::copper::surfaces(window, cx)),
                surfaces
            );
        }
    }

    /// After a save that failed there are three ways on, and the count is
    /// there as long as it has room. Without it the labels of the fields say
    /// what changed.
    #[gpui::test]
    fn a_failed_save_has_three_ways_on(cx: &mut TestAppContext) {
        for (width, points, counts) in [
            (628., 13., true),
            (628., 15., false),
            (400., 13., false),
            (400., 15., false),
        ] {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(points));
                let shape = EntryShape::for_width(px(width), px(points));
                let bar = EditBar::failed(
                    "bar",
                    shape,
                    "Zwei Änderungen, nicht gesichert",
                    SHORT_COUNT,
                    QuietVerb::new("discard", "Verwerfen"),
                    QuietVerb::new("close", "Schließen"),
                    SaveButton::new("save", "Erneut sichern").short("Sichern"),
                );
                div()
                    .debug_selector(|| "whole".into())
                    .w(px(width - 2. * shape.margin()))
                    .child(bar)
                    .into_any_element()
            });
            let count = cx
                .debug_bounds("fp-wording-0")
                .or(cx.debug_bounds("fp-wording-last"));
            assert_eq!(count.is_some(), counts, "{width} at {points}");
            let whole = cx.debug_bounds("whole").expect("the bar");
            let save = cx.debug_bounds("fp-save-button").expect("the button");
            let close = cx
                .debug_bounds("fp-quiet-verb")
                .expect("the verb before it");
            assert!(close.right() <= save.left(), "{width} at {points}");
            assert!(
                save.right() <= whole.right() + px(0.5),
                "{width} at {points}"
            );
        }
        let said = heard::of(cx, |_, _| {
            EditBar::failed(
                "bar",
                EntryShape::of(EntryStep::Narrow),
                "2 changes, not saved",
                "2 changes",
                QuietVerb::new("discard", "Discard"),
                QuietVerb::new("close", "Close"),
                SaveButton::new("save", "Save again").short("Save"),
            )
            .into_any_element()
        });
        assert_eq!(heard::names(&said)[1..], ["Discard", "Close", "Save again"]);
        assert_eq!(said[3].value, "2 changes, not saved");
        assert_eq!(
            heard::read_out(&said),
            [("2 changes, not saved", Live::Polite)]
        );
    }

    /// Where no save can work, "Close" is the last thing in the bar, and says
    /// how much is not saved where the bar does not show it.
    #[gpui::test]
    fn close_counts_where_there_is_no_button(cx: &mut TestAppContext) {
        for (step, heard_from_it) in [
            (EntryStep::Full, ""),
            (EntryStep::Narrow, "2 changes, not saved"),
            (EntryStep::Stacked, "2 changes, not saved"),
        ] {
            let said = heard::of(cx, move |_, _| {
                EditBar::failed(
                    "bar",
                    EntryShape::of(step),
                    "2 changes, not saved",
                    "2 changes",
                    QuietVerb::new("discard", "Discard"),
                    QuietVerb::new("close", "Close"),
                    None,
                )
                .into_any_element()
            });
            assert_eq!(heard::names(&said)[1..], ["Discard", "Close"], "{step:?}");
            let descriptions = [&said[1], &said[2]].map(|verb| verb.description.as_str());
            assert_eq!(descriptions, ["", heard_from_it], "{step:?}");
        }
    }

    /// The three ways on stay inside the bar, in the least entry with large
    /// text and in one with less room than any window has.
    #[gpui::test]
    fn the_ways_on_are_never_pushed_out(cx: &mut TestAppContext) {
        for (width, points) in [(384., 15.), (384., 13.), (260., 15.), (628., 15.)] {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(points));
                let shape = EntryShape::for_width(px(width), px(points));
                let bar = EditBar::failed(
                    "bar",
                    shape,
                    "12 Änderungen, nicht gesichert",
                    "12 Änderungen",
                    QuietVerb::new("discard", "Änderungen verwerfen"),
                    QuietVerb::new("close", "Schließen"),
                    SaveButton::new("save", "Erneut sichern").short("Sichern"),
                );
                div()
                    .debug_selector(|| "whole".into())
                    .ml(px(100.))
                    .w(px(width - 2. * shape.margin()))
                    .child(bar)
                    .into_any_element()
            });
            let whole = cx.debug_bounds("whole").expect("the bar");
            for part in ["fp-edit-verbs", "fp-save-button", "fp-quiet-verb"] {
                let part = cx.debug_bounds(part).expect(part);
                let step = format!("{width} at {points}: {part:?} in {whole:?}");
                assert!(part.left() >= whole.left() - px(0.5), "{step}");
                assert!(part.right() <= whole.right() + px(0.5), "{step}");
                assert!(part.bottom() <= whole.bottom() + px(0.5), "{step}");
            }
        }
    }

    /// What has gone up in the entry fades under the bar and not over it: not
    /// over a second row of verbs, the ring around a button or the question.
    #[gpui::test]
    fn the_fade_of_the_entry_does_not_touch_the_bar(cx: &mut TestAppContext) {
        const RING: f32 = dimension::FOCUS_GAP + dimension::FOCUS_WIDTH;
        let (mut in_rows, mut below) = (0, 0);
        for (width, points) in [
            (250., 13.),
            (260., 15.),
            (320., 13.),
            (384., 15.),
            (521., 13.),
            (628., 15.),
        ] {
            for says in ["counts", "asks", "failed"] {
                let cx = probe::window(cx, move |window, _| {
                    window.set_rem_size(px(points));
                    let shape = EntryShape::for_width(px(width), px(points));
                    let save = SaveButton::new("save", "Erneut sichern").short("Sichern");
                    let verb = QuietVerb::new("discard", "Änderungen verwerfen");
                    let bar = match says {
                        "counts" => EditBar::new("bar", shape, "Zwei Änderungen", "2", verb, save),
                        "asks" => EditBar::asks(
                            "bar",
                            shape,
                            "Sollen die Änderungen an diesem Eintrag gesichert werden?",
                            verb,
                            QuietVerb::new("keep", "Weiterbearbeiten"),
                            save,
                        ),
                        _ => EditBar::failed(
                            "bar",
                            shape,
                            "Zwei Änderungen",
                            "2",
                            verb,
                            QuietVerb::new("close", "Schließen"),
                            save,
                        ),
                    };
                    let column = super::super::EntryColumn::new("entry", "Entry", shape)
                        .bar(bar)
                        .child(div().h(px(900.)).w_full());
                    div()
                        .w(px(width))
                        .h(px(300.))
                        .child(column)
                        .into_any_element()
                });
                cx.simulate_event(gpui::ScrollEvent {
                    position: gpui::point(px(100.), px(250.)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-100.))),
                    ..Default::default()
                });
                draw(cx);
                let fade = cx.update(|window, _| {
                    let scale = window.scale_factor();
                    let quads = window.painted_quads().into_iter();
                    let fades = quads
                        .filter(|quad| format!("{:?}", quad.background).contains("Gradient"))
                        .map(|quad| quad.bounds.origin.y.0 / scale);
                    fades.fold(f32::INFINITY, f32::min)
                });
                assert!(fade < 200., "{says} at {width}: the one above, {fade}");
                let verbs = cx.debug_bounds("fp-edit-verbs").expect("the verbs");
                in_rows += usize::from(verbs.size.height > u(ZONE + 1.).to_pixels(px(points)));
                for (part, ring) in [
                    ("fp-quiet-verb", RING),
                    ("fp-save-button", RING),
                    ("fp-edit-question", 0.),
                ] {
                    let Some(at) = cx.debug_bounds(part) else {
                        continue;
                    };
                    below += usize::from(part == "fp-edit-question" && at.top() >= verbs.bottom());
                    let free = fade - f32::from(at.bottom()) - ring;
                    assert!(free >= -0.5, "{says} at {width}: {part} by {free}");
                }
            }
        }
        assert!(in_rows > 0 && below > 0, "{in_rows} {below}");
    }

    /// A narrow bar has no room for the keys of a verb. VoiceOver still reads
    /// them.
    #[gpui::test]
    fn a_narrow_bar_keeps_its_keys(cx: &mut TestAppContext) {
        let mut widths = Vec::new();
        for step in [EntryStep::Full, EntryStep::Narrow] {
            let bar = move || {
                EditBar::asks(
                    "bar",
                    EntryShape::of(step),
                    "Save first?",
                    QuietVerb::new("discard", "Discard").keys("cmd-backspace"),
                    QuietVerb::new("keep", "Keep editing"),
                    SaveButton::new("save", "Save"),
                )
            };
            let said = heard::of(cx, move |_, _| bar().into_any_element());
            let keys: Vec<_> = said.iter().map(|node| node.keys.as_str()).collect();
            assert_eq!(keys, ["", "⌘⌫", "", "⌘S"], "{step:?}");
            let cx = probe::window(cx, move |_, _| {
                div().w(px(700.)).child(bar()).into_any_element()
            });
            let verbs = cx.debug_bounds("fp-edit-verbs").expect("the verbs");
            widths.push(verbs.size.width);
        }
        assert!(widths[1] < widths[0] - px(40.), "{widths:?}");
    }

    /// The question comes up with the focus on "Keep editing", so that Return
    /// loses nothing. Its ring shows although nobody pressed a key.
    #[gpui::test]
    fn the_way_back_shows_its_ring(cx: &mut TestAppContext) {
        let focus = cx.update(|cx| cx.focus_handle());
        let handle = focus.clone();
        let cx = probe::window(cx, move |_, _| {
            let nothing = |_: &ClickEvent, _: &mut Window, _: &mut App| {};
            EditBar::asks(
                "bar",
                EntryShape::default(),
                "Save first?",
                QuietVerb::new("discard", "Discard").on_click(nothing),
                QuietVerb::new("keep", "Keep editing")
                    .focus_handle(handle.clone())
                    .on_click(nothing),
                SaveButton::new("save", "Save").on_click(nothing),
            )
            .into_any_element()
        });
        assert_eq!(cx.debug_bounds("fp-focus-ring"), None);
        cx.simulate_mouse_move(gpui::point(px(3.), px(3.)), None, Modifiers::default());
        cx.update(|window, cx| window.focus(&focus, cx));
        draw(cx);
        assert!(!cx.update(|window, _| window.last_input_was_keyboard()));
        let ring = cx.debug_bounds("fp-focus-ring").expect("the ring");
        let verb = cx.debug_bounds("fp-quiet-verb").expect("the last verb");
        assert!(ring.intersects(&verb), "{ring:?} around {verb:?}");
    }
}
