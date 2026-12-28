//! The head of the editor: the tile, the name in its field, the kind and the
//! place under it, and one sentence about the whole entry.
//!
//! The head stands where the reading view has it. Under it comes the sentence,
//! [`EditSays`], where there is one. Without one the fields begin right there:
//! an empty line in its place looked as if something was missing.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, accesskit::Live, div, prelude::FluentBuilder as _, px,
};

use super::EntryShape;
use super::control::{Press, outside_ring};
use super::edit_kinds::KindWords;
use super::edit_place::PlaceWord;
use super::editor::{EditField, INSET, edit_line};
use super::nodes::{announced, spoken};
use super::prose::prose;
use super::tile::EntryTile;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, tabular_figures, u};

/// The tile and the name of the entry, with its kind and its place.
#[derive(IntoElement)]
pub struct EditTitle {
    shape: EntryShape,
    tile: EntryTile,
    name: EditField,
    kind: Option<KindWords>,
    place: Option<PlaceWord>,
}

impl EditTitle {
    /// `name` is the field for the name. It gets the size the name has in the
    /// reading view.
    pub fn new(shape: EntryShape, tile: EntryTile, name: EditField) -> Self {
        Self {
            shape,
            tile,
            name: name.entry_name(shape),
            kind: None,
            place: None,
        }
    }

    pub fn kind(mut self, kind: KindWords) -> Self {
        self.kind = Some(kind);
        self
    }

    pub fn place(mut self, place: PlaceWord) -> Self {
        self.place = Some(place);
        self
    }
}

impl RenderOnce for EditTitle {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let shape = self.shape;
        // The field is a little higher than its text, which stays on its line.
        let up = if shape.narrow() { -9. } else { -8. };
        let name = div()
            .flex()
            .mt(u(up))
            .when(!shape.stacked(), |this| this.ml(px(-INSET)))
            .child(self.name);
        let texts = div()
            .flex_1()
            .min_w(px(0.))
            .child(name)
            .children(self.kind.map(|kind| div().pt(u(7.)).child(kind)))
            .children(
                self.place
                    .map(|place| div().pt(u(dimension::SPACE_4)).child(place)),
            );
        let tile = self.tile.large(shape);
        if shape.stacked() {
            // As in the reading view, the tile stands beside the texts.
            return div()
                .flex()
                .w_full()
                .gap(u(BESIDE_TILE))
                .child(tile)
                .child(texts);
        }
        edit_line(shape, Some(div().child(tile)), 0., texts, cx)
    }
}

/// What is between the tile and the texts where the tile stands beside them.
pub(super) const BESIDE_TILE: f32 = 14.;

/// Over and under the sentence about the whole entry, and the line of one that
/// is short, in points. The first field has some room over it as well.
const OVER_SAYS: f32 = dimension::SPACE_12;
const UNDER_SAYS: f32 = dimension::SPACE_4;
const A_LINE: f32 = 16.;

/// Between the head and the first line without a sentence, in points. With what
/// a field has over it that is as much as the reading view has between the head
/// and the main action.
const NO_SAYS: f32 = 18.;

/// How the sentence about the whole entry is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    /// What there is to know.
    Soft,
    /// Something happened elsewhere while the entry is edited.
    Elsewhere,
    /// Saving failed.
    Failed,
}

/// Whether the sentence has its room while it says nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SaysRoom {
    /// It has none. The sentence is there from the start, or it comes for
    /// something that happened to the entry.
    #[default]
    Open,
    /// It has, in an entry with room for it: the sentence comes and goes with
    /// what somebody types, and the fields stay where they are.
    Kept,
}

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// One sentence about the whole entry between its head and its fields, or the
/// room for it.
#[derive(IntoElement)]
pub struct EditSays {
    id: ElementId,
    shape: EntryShape,
    room: SaysRoom,
    tone: Tone,
    parts: Vec<Part>,
    reaches: Option<SharedString>,
}

/// A part of the sentence as it is written.
enum Part {
    Words(SharedString),
    /// The name of a field, which leads there.
    Field {
        name: SharedString,
        says: SharedString,
        handler: Handler,
    },
}

impl Part {
    fn text(&self) -> &str {
        match self {
            Self::Words(words) => words,
            Self::Field { name, .. } => name,
        }
    }
}

impl EditSays {
    /// The room without a sentence.
    pub fn new(id: impl Into<ElementId>, shape: EntryShape, room: SaysRoom) -> Self {
        Self {
            id: id.into(),
            shape,
            room,
            tone: Tone::Soft,
            parts: Vec::new(),
            reaches: None,
        }
    }

    /// Whom the change reaches: "Once saved, this applies to everyone in “Team
    /// Beratung”." It is there as long as the editor is, on a line of its own below
    /// the sentence, whatever that says.
    pub fn reaches(mut self, words: impl Into<SharedString>) -> Self {
        self.reaches = Some(words.into());
        self
    }

    /// What there is to know about the entry as it is in the form.
    pub fn note(self, words: impl Into<SharedString>) -> Self {
        self.of(Tone::Soft, words)
    }

    /// The entry changed elsewhere while it was edited.
    pub fn elsewhere(self, words: impl Into<SharedString>) -> Self {
        self.of(Tone::Elsewhere, words)
    }

    /// Saving failed: what happened, why, and where the changes are. VoiceOver
    /// reads it out at once.
    pub fn failed(self, words: impl Into<SharedString>) -> Self {
        self.of(Tone::Failed, words)
    }

    fn of(mut self, tone: Tone, words: impl Into<SharedString>) -> Self {
        self.tone = tone;
        self.words(words)
    }

    /// More of the sentence, with the spaces as they are written.
    pub fn words(mut self, words: impl Into<SharedString>) -> Self {
        self.parts.push(Part::Words(words.into()));
        self
    }

    /// The name of a field as the sentence has it. A press on it leads there,
    /// and `label` is what VoiceOver calls the field: a sentence may name it
    /// in another form.
    pub fn field(
        mut self,
        name: impl Into<SharedString>,
        label: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.parts.push(Part::Field {
            name: name.into(),
            says: tr!("main.edit.go_to", field = label.into()),
            handler: Rc::new(handler),
        });
        self
    }

    /// What is over and under the sentence and the least room for it, and the
    /// least room of the whole, in points.
    fn rooms(&self) -> (f32, f32, f32, f32) {
        let kept = self.room == SaysRoom::Kept && !self.shape.narrow();
        let line = if kept || !self.parts.is_empty() {
            A_LINE
        } else {
            0.
        };
        if line > 0. || self.reaches.is_some() {
            (OVER_SAYS, UNDER_SAYS, line, 0.)
        } else {
            (0., 0., 0., NO_SAYS)
        }
    }
}

/// The sentence in pieces that may each stand in another line: words, and the
/// names of the fields, by their place among the parts.
#[derive(Debug, PartialEq)]
enum Piece {
    Word(String),
    /// A field, and what follows it without a space.
    Field(usize, String),
}

fn pieces(parts: &[Part]) -> Vec<Piece> {
    let mut all: Vec<Piece> = Vec::new();
    for (at, part) in parts.iter().enumerate() {
        let mut words = match part {
            Part::Field { .. } => {
                all.push(Piece::Field(at, String::new()));
                continue;
            }
            Part::Words(words) => &**words,
        };
        // A comma right behind a name belongs to it.
        if let Some(Piece::Field(_, tail)) = all.last_mut() {
            let end = words.find(char::is_whitespace).unwrap_or(words.len());
            tail.push_str(&words[..end]);
            words = &words[end..];
        }
        all.extend(
            words
                .split_whitespace()
                .map(|word| Piece::Word(word.into())),
        );
    }
    all
}

/// Between two words of a sentence that is set piece by piece, in points.
const SPACE: f32 = 3.5;

impl EditSays {
    /// The sentence with the names of fields in it, each name a button.
    fn with_names(&self, style: TextStyle, window: &mut Window, cx: &mut App) -> Div {
        let colors = cx.ds().colors;
        let line = u(style.line_height());
        let pieces: Vec<AnyElement> = pieces(&self.parts)
            .into_iter()
            .map(|piece| match piece {
                Piece::Word(word) => div()
                    .max_w_full()
                    .min_h(line)
                    .child(word)
                    .into_any_element(),
                Piece::Field(at, tail) => {
                    let Part::Field {
                        name,
                        says,
                        handler,
                    } = &self.parts[at]
                    else {
                        return div().into_any_element();
                    };
                    let press = Press::new((self.id.clone(), format!("field-{at}")), says.clone())
                        .handler(Some(handler.clone()));
                    let over = colors.bg_entry_hover.hsla;
                    let word = div()
                        .debug_selector(move || format!("fp-says-field-{at}"))
                        .relative()
                        .min_w(px(0.))
                        .min_h(line)
                        .rounded(px(dimension::RADIUS_XS))
                        .hover(move |style| style.bg(over))
                        .font_weight(MEDIUM)
                        .text_color(colors.text_primary.hsla)
                        .underline()
                        .text_decoration_color(colors.border_control.hsla)
                        .child(name.clone());
                    let (word, ringed) = press.make(word, window, cx);
                    let word =
                        spoken(word).children(ringed.then(|| {
                            outside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_XS))
                        }));
                    div()
                        .flex()
                        .max_w_full()
                        .items_end()
                        .child(word)
                        .child(tail)
                        .into_any_element()
                }
            })
            .collect();
        div().flex().flex_wrap().gap_x(u(SPACE)).children(pieces)
    }
}

impl RenderOnce for EditSays {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let shape = self.shape;
        let names = self
            .parts
            .iter()
            .any(|part| matches!(part, Part::Field { .. }));
        let says: String = self.parts.iter().map(Part::text).collect();
        let says = (!says.is_empty()).then(|| SharedString::from(says));
        let (over, below, line, least) = self.rooms();
        let tells = says.is_some();
        let (style, ink, sign) = match self.tone {
            Tone::Soft => (TextStyle::Callout, colors.text_secondary.hsla, None),
            Tone::Elsewhere => (
                TextStyle::Body,
                colors.text_primary.hsla,
                Some((FpIcon::StatusDecision, colors.text_secondary.hsla)),
            ),
            Tone::Failed => (
                TextStyle::Body,
                colors.text_primary.hsla,
                Some((FpIcon::StatusDanger, colors.status_danger_text.hsla)),
            ),
        };
        let sign = sign.filter(|_| tells).map(|(icon, color)| {
            div()
                .debug_selector(|| "fp-edit-says-sign".into())
                .flex_none()
                .pt(u(1.))
                .child(glyph(icon, IconSize::Standard16).text_color(color))
        });
        let shown = if names {
            Some(self.with_names(style, window, cx))
        } else {
            says.clone().map(|words| prose(words).min_w(px(0.)))
        };
        // The whole sentence is read out from behind its words, so that the
        // names in it are buttons beside it and not inside of a text.
        let live = if self.tone == Tone::Failed {
            Live::Assertive
        } else {
            Live::Polite
        };
        let read = says.map(|says| {
            announced(
                div().id(self.id).absolute().top_0().left_0().size_full(),
                says,
                live,
            )
        });
        let sentence = div()
            .debug_selector(|| "fp-edit-says".into())
            .relative()
            // A word may end at the edge of the fields below. GPUI counts the
            // space behind it in.
            .mr(u(-dimension::SPACE_4))
            .text_style(style)
            .font_features(tabular_figures())
            .text_color(ink)
            .children(read)
            .children(shown);
        let (sign, sentence) = if shape.stacked() {
            // Without a column for labels the glyph stands before the words.
            let both = div()
                .flex()
                .w_full()
                .gap(u(dimension::SPACE_8))
                .children(sign)
                .child(sentence.flex_1().min_w(px(0.)));
            (None, both)
        } else {
            (sign, sentence)
        };
        let row = tells.then(|| edit_line(shape, sign, 0., sentence, cx));
        let reaches = self.reaches.map(|words| {
            let said = div()
                .id("reaches")
                .debug_selector(|| "fp-edit-reaches".into())
                .role(Role::Label)
                .aria_value(words.clone())
                .mr(u(-dimension::SPACE_4))
                .text_style(TextStyle::Callout)
                .text_color(colors.text_secondary.hsla)
                .child(prose(words).min_w(px(0.)));
            edit_line(shape, None, 0., div().child(spoken(said)), cx)
        });
        div()
            .debug_selector(|| "fp-edit-says-room".into())
            .flex()
            .flex_col()
            .min_h(u(least))
            .pt(u(over))
            .pb(u(below))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .min_h(u(line))
                    .children(row),
            )
            .children(reaches)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::{Modifiers, Pixels, Role, TestAppContext};

    use super::super::super::probe;
    use super::super::EntryStep;
    use super::super::nodes::heard;
    use super::*;

    fn says(shape: EntryShape) -> EditSays {
        EditSays::new("says", shape, SaysRoom::Open)
    }

    type Pressed = Rc<RefCell<Vec<usize>>>;

    const MISSING: [&str; 7] = [
        "To sign in, you still need: ",
        "system number",
        ", ",
        "server",
        " and ",
        "password",
        ".",
    ];

    /// A sentence of `parts`; those at an odd place are names of fields.
    fn sentence(parts: &[&'static str], pressed: &Pressed) -> EditSays {
        let mut says = says(EntryShape::default());
        for (at, text) in parts.iter().copied().enumerate() {
            says = if at % 2 == 0 {
                says.words(text)
            } else {
                let pressed = pressed.clone();
                let label = format!("the {text}");
                says.field(text, label, move |_, _, _| pressed.borrow_mut().push(at))
            };
        }
        says
    }

    /// The sentence is one for VoiceOver, and every name in it is a button
    /// that leads to its field and says what the field is called.
    #[gpui::test]
    fn the_names_in_a_sentence_lead_to_their_fields(cx: &mut TestAppContext) {
        let pressed = Pressed::default();
        let kept = pressed.clone();
        let said = heard::of(cx, move |_, _| sentence(&MISSING, &kept).into_any_element());
        let whole = "To sign in, you still need: system number, server and password.";
        assert_eq!(heard::read_out(&said), [(whole, Live::Polite)]);
        let buttons: Vec<_> = said
            .iter()
            .filter(|node| node.role == Role::Button)
            .map(|node| node.name.clone())
            .collect();
        assert_eq!(
            buttons,
            [
                "Go to the system number",
                "Go to the server",
                "Go to the password"
            ]
        );

        let kept = pressed.clone();
        let cx = probe::window(cx, move |_, _| {
            let says = sentence(&MISSING, &kept);
            div().w(px(700.)).child(says).into_any_element()
        });
        for name in ["fp-says-field-1", "fp-says-field-3", "fp-says-field-5"] {
            let word = cx.debug_bounds(name).expect(name);
            cx.simulate_click(word.center(), Modifiers::default());
        }
        assert_eq!(*pressed.borrow(), [1, 3, 5]);
    }

    /// An own field may have a long name. It goes on in the next line, and the
    /// lines are as high as the text is set.
    #[gpui::test]
    fn a_long_name_goes_on_below(cx: &mut TestAppContext) {
        const LONG: &str = "Zugangsdaten für den Fernwartungszugang der Heizungsanlage";
        let cx = probe::window(cx, |window, _| {
            window.set_rem_size(px(15.));
            let says = says(EntryShape::of(EntryStep::Stacked))
                .elsewhere("Auch anderswo geändert: ")
                .field(LONG, LONG, |_, _, _| {})
                .words(", ")
                .field("Passwort", "Passwort", |_, _, _| {})
                .words(".");
            div()
                .debug_selector(|| "whole".into())
                .w(px(300.))
                .child(says)
                .into_any_element()
        });
        let whole = cx.debug_bounds("whole").expect("the room");
        let [long, next] =
            ["fp-says-field-1", "fp-says-field-3"].map(|name| cx.debug_bounds(name).expect(name));
        let line =
            cx.update(|window, _| u(TextStyle::Body.line_height()).to_pixels(window.rem_size()));
        assert!(long.right() <= whole.right(), "{long:?} in {whole:?}");
        assert!(long.size.height >= line * 2. - px(0.5), "{long:?}");
        assert!(next.size.height >= line - px(0.5), "{next:?}");
        assert!(!long.intersects(&next));
    }

    /// The pieces that are drawn and the sentence that is read say the same,
    /// and no comma stands alone, where it could begin a line.
    #[test]
    fn the_pieces_are_the_sentence() {
        let sentences: [&[&'static str]; 4] = [
            &MISSING,
            &[
                "Zum Anmelden fehlen noch ",
                "Server",
                " und ",
                "Passwort",
                ".",
            ],
            &["Nur ", "der Server", " fehlt noch zum Anmelden."],
            &["", "server", "", "password", ""],
        ];
        for parts in sentences {
            let pieces = pieces(&sentence(parts, &Pressed::default()).parts);
            let drawn: String = pieces
                .iter()
                .map(|piece| match piece {
                    Piece::Word(word) => word.clone(),
                    Piece::Field(at, tail) => format!("{}{tail}", parts[*at]),
                })
                .collect();
            let bare = |text: &str| text.replace(' ', "");
            assert_eq!(bare(&drawn), bare(&parts.concat()));
            let alone = |piece: &Piece| matches!(piece, Piece::Word(word) if !word.contains(char::is_alphanumeric));
            assert!(!pieces.iter().any(alone), "{pieces:?}");
        }
    }

    /// A save that failed is read out at once. Everything else waits, and an
    /// empty room says nothing.
    #[gpui::test]
    fn only_a_failure_interrupts(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            let says = |id: &'static str| EditSays::new(id, EntryShape::default(), SaysRoom::Open);
            div()
                .child(says("empty"))
                .child(says("note").note("Applies to all."))
                .child(says("elsewhere").elsewhere("Changed elsewhere, too."))
                .child(says("failed").failed("Not saved: no room."))
                .into_any_element()
        });
        assert_eq!(
            heard::read_out(&said),
            [
                ("Applies to all.", Live::Polite),
                ("Changed elsewhere, too.", Live::Polite),
                ("Not saved: no room.", Live::Assertive),
            ]
        );
        assert_eq!(said.len(), 3);
    }

    fn height(cx: &mut TestAppContext, says: impl Fn() -> EditSays + 'static) -> (Pixels, bool) {
        let cx = probe::window(cx, move |window, _| {
            window.set_rem_size(px(13.));
            div().w(px(540.)).child(says()).into_any_element()
        });
        let room = cx.debug_bounds("fp-edit-says-room").expect("the room");
        let sign = cx.debug_bounds("fp-edit-says-sign").is_some();
        (room.size.height, sign)
    }

    /// Without a sentence the fields begin right under the head, whatever kind
    /// of entry it is. With one there is as much over it as under it, with what
    /// the first field has over itself.
    #[gpui::test]
    fn a_sentence_has_room_only_while_it_says_something(cx: &mut TestAppContext) {
        for step in [EntryStep::Full, EntryStep::Narrow, EntryStep::Stacked] {
            let nothing = move || says(EntryShape::of(step));
            assert_eq!(height(cx, nothing), (px(18.), false), "{step:?}");
            let one = move || nothing().note("Applies to all.");
            assert_eq!(height(cx, one), (px(32.), false), "{step:?}");
        }
        let long = "Not saved: there is no room left on this Mac. Your changes are still here.";
        let two = move || says(EntryShape::default()).failed(long);
        let (height, sign) = height(cx, two);
        assert!(sign && height > px(32.), "{height:?}");
    }

    /// The sentence of an SAP system comes and goes with what somebody types.
    /// In a wide entry nothing under it moves by that.
    #[gpui::test]
    fn a_sentence_that_comes_and_goes_moves_nothing(cx: &mut TestAppContext) {
        let kept = |step| EditSays::new("says", EntryShape::of(step), SaysRoom::Kept);
        let nothing = move || kept(EntryStep::Full);
        let one = move || nothing().note("Everything is there.");
        assert_eq!(height(cx, nothing).0, height(cx, one).0);
        // A narrow one has no line to spare.
        assert_eq!(height(cx, move || kept(EntryStep::Narrow)).0, px(18.));
    }

    /// Whom the change reaches stands there all the time, in the same place
    /// whatever the sentence of an SAP system says, and VoiceOver finds it
    /// without being told about it again and again.
    #[gpui::test]
    fn whom_it_reaches_has_a_line_of_its_own(cx: &mut TestAppContext) {
        const REACHES: &str = "Once saved, this applies to everyone in “Team”.";
        let mut at = |room: SaysRoom, tells: bool| {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                let says = EditSays::new("says", EntryShape::default(), room).reaches(REACHES);
                let says = if tells {
                    says.note("Fill in the server.")
                } else {
                    says
                };
                div().w(px(540.)).child(says).into_any_element()
            });
            let line = cx.debug_bounds("fp-edit-reaches").expect("the line");
            let room = cx.debug_bounds("fp-edit-says-room").expect("the room");
            (line.top() - room.top(), room.size.height)
        };
        assert_eq!(at(SaysRoom::Kept, false), at(SaysRoom::Kept, true));
        assert_eq!(at(SaysRoom::Kept, true).1, px(48.));
        assert_eq!(at(SaysRoom::Open, false).1, px(32.), "one line");

        let said = heard::of(cx, |_, _| {
            let says = EditSays::new("says", EntryShape::default(), SaysRoom::Open);
            says.reaches(REACHES).into_any_element()
        });
        assert_eq!(heard::read_out(&said), []);
        assert_eq!(said.len(), 1);
        assert_eq!(said[0].value, REACHES);
    }
}
