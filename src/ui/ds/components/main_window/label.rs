//! The lines of a label.
//!
//! A label may be a word of somebody's own. It takes three lines at most and
//! ends with an ellipsis then, with a tooltip that has all of it; the row
//! around it says the whole label.
//!
//! It is set from the axis, and GPUI counts the space before a new line in
//! where it sets a text from the right: such a line would end a little before
//! the others. So the label finds its lines itself, and each is a text of its
//! own.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use gpui::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _,
};

use super::name::{starts, tip};
use crate::ui::ds::typography::{TextStyled as _, u};

/// The most lines of a label.
pub(super) const LINES: usize = 3;

/// So many characters are looked at. Three lines never have as many, and the
/// name of a field in a damaged vault can be as long as the file.
const READ: usize = 200;

/// A word that breaks inside takes so many characters along to the next line.
const TAKES: usize = 3;

/// The words of a label in lines that end at the same edge, each no wider
/// than `room`, in points.
#[derive(IntoElement)]
pub(super) struct LabelLines {
    pub words: SharedString,
    pub room: f32,
}

impl RenderOnce for LabelLines {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let style = window.text_style();
        let size = style.font_size.to_pixels(window.rem_size());
        let room = u(self.room).to_pixels(window.rem_size());
        let fits = |line: &str| {
            let line = SharedString::from(line.to_string());
            let run = style.to_run(line.len());
            let line = window.text_system().shape_line(line, size, &[run], None);
            // As wide as GPUI makes the text once it is laid out.
            line.width().ceil() <= room
        };
        let (lines, cut) = lines(&self.words, fits);
        let mut words = DefaultHasher::new();
        self.words.hash(&mut words);
        div()
            .id(ElementId::from(("label", words.finish())))
            .flex()
            .flex_col()
            .items_end()
            .ends_at_edge()
            .children(lines.into_iter().enumerate().map(|(at, line)| {
                div()
                    .debug_selector(move || format!("fp-label-line-{at}"))
                    .whitespace_nowrap()
                    .child(line)
            }))
            .when(cut, |this| this.tooltip(tip(self.words)))
    }
}

/// The lines of `words`, and whether something is missing in them. A line
/// ends after a word. Only a word that `fits` no line breaks inside, after a
/// hyphen where it has one.
fn lines(words: &str, fits: impl Fn(&str) -> bool) -> (Vec<String>, bool) {
    let read = starts(words).nth(READ).unwrap_or(words.len());
    // What a no-break space holds together stays together.
    let gap = |c: char| c.is_whitespace() && !matches!(c, '\u{A0}' | '\u{202F}');
    let each = words[..read].split(gap).filter(|word| !word.is_empty());
    let all = each.collect::<Vec<_>>().join(" ");
    let mut rest = all.as_str();
    let mut lines = Vec::new();
    while !rest.is_empty() {
        let is_all = read == words.len() && fits(rest);
        if !is_all && lines.len() + 1 == LINES {
            let cut = |at: usize| format!("{}\u{2026}", rest[..at].trim_end());
            let most = starts(rest).take_while(|&at| fits(&cut(at))).last();
            lines.push(cut(most.unwrap_or(0)));
            return (lines, true);
        }
        let at = if is_all { rest.len() } else { end(rest, &fits) };
        lines.push(rest[..at].to_string());
        rest = rest[at..].trim_start();
    }
    // More than was read, and all of that so narrow that it fits.
    let more = read < words.len();
    if let Some(last) = lines.last_mut().filter(|_| more) {
        last.push('\u{2026}');
    }
    (lines, more)
}

/// Where the first line of `rest` ends.
fn end(rest: &str, fits: impl Fn(&str) -> bool) -> usize {
    let words = rest.match_indices(' ').map(|(at, _)| at);
    let words = words.chain([rest.len()]);
    if let Some(at) = words.take_while(|&at| fits(&rest[..at])).last() {
        return at;
    }
    let word = rest.split(' ').next().unwrap_or(rest);
    let all: Vec<usize> = starts(word).skip(1).collect();
    let most = (all.len() + 1).saturating_sub(TAKES);
    let mut inside = all.iter().copied();
    // At least one character, or there would be no end of lines.
    let first = inside.next().unwrap_or(word.len());
    let inside = inside.take(most.saturating_sub(1));
    let at = inside.take_while(|&at| fits(&rest[..at])).last();
    let at = at.unwrap_or(first);
    let hyphen = rest[..at].rfind(['-', '/']);
    hyphen.map_or(at, |hyphen| hyphen + 1)
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, px};

    use super::super::EntryShape;
    use super::super::axis::label;
    use super::super::nodes::heard;
    use super::*;
    use crate::ui::ds::components::probe;
    use crate::ui::ds::typography::TextStyle;

    /// Ten characters fit in a line here.
    #[test]
    fn a_label_breaks_between_its_words() {
        let set = |words: &str| lines(words, |line| line.chars().count() <= 10);
        for (at, (words, shown, cut)) in [
            ("User", vec!["User"], false),
            ("One two three", vec!["One two", "three"], false),
            ("  One \n\n two  ", vec!["One two"], false),
            // To the character, and one more.
            ("ten of all", vec!["ten of all"], false),
            ("ten of allx", vec!["ten of", "allx"], false),
            // No-break spaces hold on to their words.
            ("One two\u{A0}three", vec!["One", "two\u{A0}three"], false),
            // A word that fits no line begins one and breaks inside.
            ("My abcdefghijklmn", vec!["My", "abcdefghij", "klmn"], false),
            ("abcde-fghijklm", vec!["abcde-", "fghijklm"], false),
            // No letter stands alone after it.
            ("abcdefghijk of", vec!["abcdefgh", "ijk of"], false),
            ("one/two/three", vec!["one/two/", "three"], false),
            // The fourth line is not there any more.
            (
                "One two three four five six seven",
                vec!["One two", "three four", "five six\u{2026}"],
                true,
            ),
            (
                "abcdefghijabcdefghijabcdefghijk",
                vec!["abcdefghij", "abcdefghij", "abcdefghi\u{2026}"],
                true,
            ),
            ("", vec![], false),
            (" \n ", vec![], false),
        ]
        .into_iter()
        .enumerate()
        {
            let (lines, is_cut) = set(words);
            assert!(lines == shown && is_cut == cut, "label {at}: {lines:?}");
        }
    }

    /// An accent stays with its letter and a family together, also where a
    /// single one is too wide.
    #[test]
    fn a_character_does_not_break() {
        let family = "\u{1F469}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        let words = format!("e\u{301}{family}e\u{301}");
        let (lines, cut) = lines(&words, |_| false);
        assert_eq!(lines, ["e\u{301}", family, "\u{2026}"]);
        assert!(cut);
    }

    /// Of a very long name only the start is measured, and nobody can take
    /// it for the whole.
    #[test]
    fn a_very_long_label_is_read_at_its_start() {
        let asked = std::cell::Cell::new(0);
        let fits = |line: &str| {
            asked.set(asked.get() + 1);
            assert!(line.len() <= READ + 3);
            line.chars().count() <= 34
        };
        let (shown, cut) = lines(&"abcdefghi ".repeat(1_000_000), fits);
        assert!(cut && shown.len() == LINES);
        assert!(asked.get() < 100, "measured {} times", asked.get());
        // Also where nothing of it takes any room.
        let (shown, cut) = lines(&"\u{200B}".repeat(READ + 1), |_| true);
        assert!(cut && shown.concat().ends_with('\u{2026}'));
    }

    /// Every line ends at the axis, to the pixel. Only a label that is cut
    /// has a tooltip.
    #[gpui::test]
    fn the_lines_end_at_one_edge(cx: &mut TestAppContext) {
        for (words, count, cut) in [
            ("User", 1, false),
            ("Kundennummer der Verwaltung", 2, false),
            (
                "Vertragsnummer der Hausratversicherungsgesellschaft",
                3,
                true,
            ),
            (
                "Vertragsnummer der Hausratversicherung mit Fahrradschutz und Glasbruch",
                3,
                true,
            ),
            ("رقم العميل للفاتورة الرئيسية", 3, false),
        ] {
            for points in [13., 15.] {
                let shape = EntryShape::for_width(px(601.), px(points));
                let cx = probe::window(cx, move |window, _| {
                    window.set_rem_size(px(points));
                    div()
                        .flex()
                        .debug_selector(|| "place".into())
                        .child(label(shape, words))
                        .into_any_element()
                });
                let at = format!("{words} at {points}");
                let place = cx.debug_bounds("place").expect("the label");
                let height = TextStyle::Callout.line_height() * count as f32;
                let height = cx.update(|window, _| u(height).to_pixels(window.rem_size()));
                let off = (place.size.height - height).abs();
                assert!(off < px(0.5), "{at}: {place:?}");
                let label = format!("fp-label {words}").leak();
                let label = cx.debug_bounds(label).expect("the label");
                for line in ["fp-label-line-0", "fp-label-line-1", "fp-label-line-2"]
                    .into_iter()
                    .take(count)
                {
                    let line = cx.debug_bounds(line).expect("a line").right();
                    assert_eq!(line, label.right(), "{at}");
                }
                let tip = heard::tooltip_at(cx, label.center());
                assert_eq!(tip.is_some(), cut, "{at}");
            }
        }
    }
}
