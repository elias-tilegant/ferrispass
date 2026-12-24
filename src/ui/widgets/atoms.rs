use gpui::{AnyElement, Hsla, IntoElement as _, ParentElement as _, Styled as _, div, px};

use crate::ui::palette;

/// `"1 entry"` / `"4 entries"`. Three call sites open-coded this and two more
/// printed "1 entries", so the count strings disagreed across the app.
pub fn plural(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("{count} {singular}")
    } else {
        format!("{count} {plural}")
    }
}

/// What the screen shows of a text from a vault that stands in one line.
///
/// A text is laid out to its end, also where only the start of it has room,
/// and a small file can hold one with a hundred million letters. That would
/// stop the window whenever the entry comes into view.
pub fn line(text: &str) -> String {
    excerpt(text, LINE)
}

const LINE: usize = 1_000;

/// The same for a list of texts, without putting all of it together first.
pub fn joined(texts: &[&str], between: &str) -> String {
    let mut joined = String::new();
    for (place, text) in texts.iter().enumerate() {
        if place > 0 {
            joined.push_str(between);
        }
        // More than has room, so that it shows that something is left out.
        joined.push_str(&text[..text.floor_char_boundary(2 * LINE)]);
        if joined.len() > LINE {
            break;
        }
    }
    line(&joined)
}

/// The same for a text that can be scrolled.
pub fn paragraphs(text: &str) -> String {
    excerpt(text, 100_000)
}

fn excerpt(text: &str, longest: usize) -> String {
    if text.len() <= longest {
        return text.to_string();
    }
    format!("{}…", &text[..text.floor_char_boundary(longest)])
}

/// How many rows a list shows that puts all of them into the window.
pub const MOST_ROWS: usize = 5_000;

/// The last row of a list that has more than [`MOST_ROWS`].
pub fn rows_left_out(rows: usize, what: &str) -> Option<AnyElement> {
    let left_out = rows.checked_sub(MOST_ROWS).filter(|rows| *rows > 0)?;
    let text = format!("{left_out} more {what} not shown");
    Some(
        div()
            .px_3p5()
            .text_xs()
            .text_color(palette::text_faint())
            .child(text)
            .into_any_element(),
    )
}

/// Small uppercase muted label used above form fields and in section headers.
pub fn label(text: impl Into<String>) -> AnyElement {
    div()
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(palette::text_muted())
        .child(text.into())
        .into_any_element()
}

/// Section heading used inside sidebar / settings panels.
pub fn section_heading(text: impl Into<String>) -> AnyElement {
    div()
        .text_xs()
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(palette::text_faint())
        .child(text.into())
        .into_any_element()
}

#[derive(Clone, Copy)]
pub enum ChipTone {
    Blue,
    Orange,
    Green,
    Gray,
}

impl ChipTone {
    fn colors(self) -> (Hsla, Hsla, Hsla) {
        match self {
            ChipTone::Blue => (
                palette::blue_soft(),
                palette::blue(),
                palette::blue_border(),
            ),
            ChipTone::Orange => (
                palette::orange_soft(),
                palette::orange_deep(),
                palette::orange_border(),
            ),
            ChipTone::Green => (
                palette::green_soft(),
                palette::green(),
                palette::green_border(),
            ),
            ChipTone::Gray => (palette::sidebar(), palette::text_muted(), palette::border()),
        }
    }
}

/// Small pill chip ("Personal", "Work", "2FA", "Connected", …).
pub fn chip(text: impl Into<String>, tone: ChipTone) -> AnyElement {
    let (bg, fg, bd) = tone.colors();
    div()
        .h(px(18.))
        .px(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .bg(bg)
        .text_color(fg)
        .border_1()
        .border_color(bd)
        .child(text.into())
        .into_any_element()
}

/// Round status dot.
pub fn dot(color: Hsla, size: f32) -> AnyElement {
    div()
        .size(px(size))
        .rounded_full()
        .bg(color)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_is_cut_between_two_letters() {
        assert_eq!(line("Mail"), "Mail");
        let long = line(&"ä".repeat(1_000_000));
        assert_eq!(long, format!("{}…", "ä".repeat(500)));
        assert_eq!(line(&format!("a{long}")).chars().count(), 501);
        assert_eq!(paragraphs(&long), long);
    }

    #[test]
    fn a_long_list_reads_like_one_long_text() {
        let short = ["Work", "Mail", "Old"];
        assert_eq!(joined(&short, " / "), "Work / Mail / Old");
        assert_eq!(joined(&[], " / "), "");
        let long = "ä".repeat(700);
        for list in [vec![&long[..]; 3], vec!["Work", &long], vec!["Work"; 300]] {
            assert_eq!(joined(&list, " / "), line(&list.join(" / ")));
        }
    }
}
