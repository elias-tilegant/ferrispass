//! Words at a right edge end there to the letter.
//!
//! The bounds of an element do not show that: the box of a text is up to a
//! point wider than its letters. An underline is painted from the first letter
//! to the last, so every part here is drawn with one.

use gpui::{AnyElement, App, ScrollHandle, TestAppContext, Window, div, px};
use gpui::{IntoElement as _, ParentElement as _, Styled as _};
use gpui_component::IconName;
use gpui_component::input::InputState;

use super::about::VersionLine;
use super::main_window::{
    AxisLine, Doubt, EntryRow, EntryShape, EntryStep, EntryTile, Fact, Facts, MainAction, Notice,
    NoticeTone, OtherVersion, PlaceRow, QuietVerb, RowName, RowWord, SearchCapsule, StateLine,
    VersionRows, Voice, VoiceLine, WhyAsked,
};
use super::news::{NewsColumn, NewsRow, OlderVersion, OlderVersions, Picture};
use super::security::{ListEnd, MarkedRow, RowMark};
use super::settings::OptionRow;
use super::start::{StartPage, StartRow, Steps, VaultRow, VaultRows, WaitingLine, Way, Ways};
use super::{Row, RowParts, Tile, probe};
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::TEXT_SIZE_STANDARD;

/// How wide the parts are drawn, in pixels.
const WIDE: f32 = 640.;

const NAME: &str = "Name";

/// A part with this word at the edge.
type Draw = fn(&'static str, &mut Window, &mut App) -> AnyElement;

fn shape() -> EntryShape {
    EntryShape::for_width(px(WIDE), px(TEXT_SIZE_STANDARD))
}

fn verb(word: &'static str) -> QuietVerb {
    QuietVerb::new("verb", word)
}

fn entry() -> EntryRow {
    let named = RowName::new(RowParts::new(NAME, NAME));
    EntryRow::new("row", EntryTile::new(FpIcon::Key), NAME, named)
}

fn found() -> Row {
    let parts = RowParts::new(NAME, NAME);
    Row::new("row", 0, 1, parts, Tile::new(IconName::Globe), None)
}

/// A number with a digit more than `word` has letters.
fn number(word: &str) -> usize {
    10_usize.pow(word.len() as u32)
}

/// Where the letters of each text begin and end, in pixels from the left edge
/// of the part.
fn letters(cx: &mut TestAppContext, word: &'static str, draw: Draw) -> Vec<(f32, f32)> {
    let cx = probe::window(cx, move |window, cx| {
        window.set_rem_size(px(TEXT_SIZE_STANDARD));
        let part = draw(word, window, cx);
        div().w(px(WIDE)).underline().child(part).into_any_element()
    });
    let lines = probe::painted_lines(cx).into_iter();
    lines
        .map(|(line, _)| (line.left().into(), line.right().into()))
        .collect()
}

/// The word of a verb, a date or a number that ends a line ends where the
/// line does. Without a word for it, a part says what it shows by itself.
#[gpui::test]
fn the_last_word_ends_at_the_edge(cx: &mut TestAppContext) {
    // With how far the edge is from the end of the part.
    let parts: [(&str, f32, Draw); 31] = [
        ("setting", 0., |word, _, _| {
            let row = OptionRow::new("row", "Name").quieter(QuietVerb::new("other", "Other"));
            row.verb(verb(word)).into_any_element()
        }),
        ("setting that runs", 0., |word, _, _| {
            OptionRow::new("row", "Name").doing(word).into_any_element()
        }),
        ("fact", 0., |word, _, _| {
            let fact = Fact::new("Saved", "today").verb(verb(word));
            Facts::new("facts", shape(), [fact]).into_any_element()
        }),
        ("voice of the list", 0., |word, _, _| {
            let words = ["3 new".into(), "3".into()];
            VoiceLine::new("voice", Voice::Leads(words, Box::new(verb(word)))).into_any_element()
        }),
        ("news", 0., |word, _, _| {
            NewsRow::new("row", shape(), "New", "Text")
                .verb(verb(word), &ScrollHandle::new())
                .into_any_element()
        }),
        ("way back from the news", 32., |word, _, _| {
            NewsColumn::new("news", "News", shape(), &ScrollHandle::new())
                .back(verb(word))
                .into_any_element()
        }),
        ("why it is asked", 0., |word, _, _| {
            WhyAsked::new("why", shape(), "What", ["Why".into()])
                .verb(verb(word))
                .into_any_element()
        }),
        ("doubt", 0., |word, _, _| {
            Doubt::new("doubt", shape(), "Unsure?", ["Look".into()])
                .verb(verb(word))
                .into_any_element()
        }),
        ("way out of a question", 0., |word, _, _| {
            let asks = StateLine::confirms("asks", "Production:", "again?", "NHP", "Again?");
            MainAction::new("sign-in", EntryShape::of(EntryStep::Narrow), "Sign in")
                .state(asks)
                .second(verb(word))
                .into_any_element()
        }),
        ("row of the start", 0., |word, _, _| {
            StartRow::verb(FpIcon::File, "Title", "Text", verb(word)).into_any_element()
        }),
        ("step of the start", 32., |word, _, _| {
            let steps = Steps::new().step("Open it").verb(verb(word));
            StartPage::new("Title").steps(steps).into_any_element()
        }),
        ("row of the security page", 0., |word, _, _| {
            MarkedRow::new("row", shape(), RowMark::Done, "Title", "Why")
                .verb(verb(word))
                .into_any_element()
        }),
        ("text on the axis", 0., |word, _, _| {
            AxisLine::new(shape(), "Label")
                .text("Text", Some(verb(word)))
                .into_any_element()
        }),
        ("notice", 0., |word, _, _| {
            Notice::new("notice", shape(), NoticeTone::News, FpIcon::File, "Text")
                .verb(verb(word))
                .into_any_element()
        }),
        ("older versions", 0., |word, _, _| {
            VersionRows::new("rows", shape(), "Versions", ["As of".into(), "What".into()])
                .left_out("3 older", verb(word))
                .into_any_element()
        }),
        ("version of the app", 0., |word, _, _| {
            VersionLine::new("line", "1.0", "Text", word).into_any_element()
        }),
        ("other version", 6., |word, _, _| {
            OtherVersion::new("other", shape(), "From 10:41", "User", verb(word))
                .open("nora")
                .into_any_element()
        }),
        ("vault that was found", 0., |word, _, _| {
            let row = VaultRow {
                name: "Family".into(),
                place: "SharePoint".into(),
                saved: Some(word.into()),
            };
            VaultRows::new(
                "rows",
                "Vaults",
                vec![row],
                0,
                &ScrollHandle::new(),
                |_, _, _| {},
            )
            .into_any_element()
        }),
        ("way in", 0., |word, _, _| {
            Ways::new([Way::new(word.len() as u8, "Title", |_, _, _| {})]).into_any_element()
        }),
        ("wait for the sign-in", 0., |word, _, _| {
            WaitingLine::new("Waiting", word).into_any_element()
        }),
        ("older news", 24., |word, _, _| {
            let version = OlderVersion::new("one", "1.0", "Text").date(Some(word.into()));
            OlderVersions::new(shape(), "Before", &ScrollHandle::new())
                .versions([version])
                .into_any_element()
        }),
        ("picture of entries", 30., |_, _, _| {
            Picture::Entries.into_any_element()
        }),
        ("role of an entry", 8., |word, _, _| {
            entry().role(word, false).into_any_element()
        }),
        ("way into an entry", 8., |word, _, _| {
            entry().opens(word).into_any_element()
        }),
        ("news of an entry", 8., |word, _, _| {
            let row = entry().second("nora");
            row.word(RowWord::News(word.into())).into_any_element()
        }),
        ("role of a match", 8., |word, _, _| {
            found().role_mark(word, false).into_any_element()
        }),
        ("keys of a match", 8., |word, _, _| {
            found().shortcut_index(word.len() as u8).into_any_element()
        }),
        ("end of the list", 8., |word, _, _| {
            ListEnd::new("end", "3 more").verb(word).into_any_element()
        }),
        ("place", 10., |word, _, _| {
            PlaceRow::new("place", "Security")
                .words(word)
                .into_any_element()
        }),
        ("number of a place", 10., |word, _, _| {
            // The words have no room.
            let row = PlaceRow::new("place", "Security").words("a".repeat(200));
            row.or_count(number(word)).into_any_element()
        }),
        ("search", 12., |_, window, cx| {
            let state = window.use_keyed_state("search", cx, InputState::new);
            SearchCapsule::new("field", "Search", &state)
                .keys("cmd-f")
                .into_any_element()
        }),
    ];
    let mut off = Vec::new();
    for (part, before, draw) in parts {
        for word in ["a", "ab", "abc", "abcd"] {
            let ends = letters(cx, word, draw).into_iter().map(|(_, end)| end);
            let last = ends.fold(0., f32::max);
            if last != WIDE - before {
                off.push((part, word, last - (WIDE - before)));
            }
        }
    }
    assert!(off.is_empty(), "{off:#?}");
}

/// What stands in the column for labels ends at the axis, whatever it is.
#[gpui::test]
fn labels_end_at_the_axis(cx: &mut TestAppContext) {
    let parts: [(&str, Draw); 5] = [
        ("label", |word, _, _| {
            Facts::new("facts", shape(), [Fact::new(word, "today")]).into_any_element()
        }),
        ("label of a line", |word, _, _| {
            AxisLine::new(shape(), word)
                .text("Text", None)
                .into_any_element()
        }),
        ("head of the days", |word, _, _| {
            VersionRows::new("rows", shape(), "Versions", [word.into(), "What".into()])
                .into_any_element()
        }),
        ("turn of a step", |word, _, _| {
            let turn = RowMark::Number(number(word));
            MarkedRow::new("row", shape(), turn, "Title", "Why").into_any_element()
        }),
        ("system in question", |word, _, _| {
            let asks = StateLine::confirms("asks", word, "again?", "NHP 100", "Again?");
            MainAction::new("sign-in", shape(), "Sign in")
                .state(asks)
                .into_any_element()
        }),
    ];
    let axis = shape().label();
    let mut off = Vec::new();
    for (part, draw) in parts {
        for word in ["a", "ab", "abc", "abcd"] {
            let ends = letters(cx, word, draw).into_iter().map(|(_, end)| end);
            let first = ends.fold(WIDE, f32::min);
            if first != axis {
                off.push((part, word, first - axis));
            }
        }
    }
    assert!(off.is_empty(), "{off:#?}");
}

/// What a verb ends with stands at its end, and the word before it stays.
#[gpui::test]
fn only_the_end_of_a_verb_moves(cx: &mut TestAppContext) {
    let keys: Draw = |word, _, _| {
        let verb = verb(word).keys("cmd-n").ends_at_edge();
        div().flex().justify_end().child(verb).into_any_element()
    };
    let chevron: Draw = |word, _, _| {
        let verb = verb(word).opens(false).ends_at_edge();
        div().flex().child(verb).into_any_element()
    };
    for word in ["ab", "abc", "abcd"] {
        let lines = letters(cx, word, keys);
        assert_eq!(lines[1].1, WIDE - QuietVerb::PADDING, "the keys of {word}");
        let whole = |(start, _): (f32, f32)| start.fract() == 0.;
        assert!(whole(lines[0]), "{word} before the keys");
        let lines = letters(cx, word, chevron);
        assert_eq!(lines[0].0, QuietVerb::PADDING, "{word} before a chevron");
    }
}
