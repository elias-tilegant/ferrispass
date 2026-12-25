//! A sentence that says where a file is.
//!
//! Somebody has to find that file, so the sentence can be selected and copied,
//! and its lines end where a path can be read on: after a slash. GPUI ends a
//! line before one, and the next then begins with "/.FerrisPass".
//!
//! Each line is a text of its own. Together they are one selection, so what is
//! copied is the sentence without a break in it.

use std::ops::Range;

use gpui::{
    App, Bounds, ElementId, HitboxBehavior, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, Styled as _, StyledText, Window, canvas, div,
    fill, point,
};
use gpui_base::{TextSelection, TextSelectionHandle, TextSelectionRegistration, TextSelectionRun};

use super::super::main_window::name::starts;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::typography::u;

/// `text` with `path` in it, in lines no wider than `room`, in points.
#[derive(IntoElement)]
pub(super) struct WithPath {
    pub id: ElementId,
    pub text: SharedString,
    pub path: SharedString,
    pub room: f32,
}

impl RenderOnce for WithPath {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = window.text_style();
        let size = style.font_size.to_pixels(window.rem_size());
        let room = u(self.room).to_pixels(window.rem_size());
        let fits = |line: &str| {
            let line = SharedString::from(line.to_owned());
            let run = style.to_run(line.len());
            let line = window.text_system().shape_line(line, size, &[run], None);
            line.width().ceil() <= room
        };
        let lines: Vec<_> = lines(&self.text, &self.path, fits)
            .into_iter()
            .map(|line| SharedString::from(self.text[line].to_owned()))
            .map(|line| (StyledText::new(line.clone()), line))
            .collect();
        let laid_out: Vec<_> = lines
            .iter()
            .map(|(text, line)| (text.layout().clone(), line.clone()))
            .collect();
        let text = self.text.clone();
        let selection =
            window.use_keyed_state(self.id, cx, move |_, cx| TextSelectionHandle::new(text, cx));
        let selection = selection.read(cx).clone();
        let marked = cx.ds().colors.bg_selected.hsla;
        // It comes before the lines, so it is drawn behind them and still
        // knows where they are.
        let marks = canvas(
            {
                let selection = selection.clone();
                move |bounds, window, cx| {
                    let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                    let place = TextSelectionRegistration::new(hitbox, bounds)
                        .with_text_bounds(vec![bounds])
                        .with_rendered_element(&selection, window, cx);
                    selection.register(place, window, cx);
                }
            },
            move |_, (), window, cx| {
                let runs: Vec<_> = laid_out
                    .iter()
                    .map(|(layout, line)| {
                        TextSelectionRun::new(line.clone(), layout.clone(), layout.bounds())
                    })
                    .collect();
                let before = TextSelection::selected_text(window, cx);
                let selected = selection.update_runs(&runs, cx);
                if before != TextSelection::selected_text(window, cx) {
                    window.refresh();
                }
                for ((layout, _), range) in laid_out.iter().zip(selected.ranges()) {
                    let Some(range) = range else { continue };
                    let ends = [range.start, range.end].map(|at| layout.position_for_index(at));
                    if let [Some(start), Some(end)] = ends {
                        let end = point(end.x, start.y + layout.line_height());
                        window.paint_quad(fill(Bounds::from_corners(start, end), marked));
                    }
                }
            },
        );
        div()
            .relative()
            .cursor_text()
            .child(marks.absolute().size_full())
            .children(lines.into_iter().enumerate().map(|(at, (text, _))| {
                div()
                    .debug_selector(move || format!("fp-path-line-{at}"))
                    .whitespace_nowrap()
                    .child(text)
            }))
    }
}

/// The lines of `text`, each as long as `fits` lets it be. One ends after a
/// word, and in `path` after a slash that is not its first one. Only what fits
/// no line breaks anywhere else.
fn lines(text: &str, path: &str, fits: impl Fn(&str) -> bool) -> Vec<Range<usize>> {
    let path = text.find(path).map_or(0..0, |at| at..at + path.len());
    let ends: Vec<usize> = text
        .char_indices()
        .filter(|(at, c)| match c {
            ' ' => !path.contains(at),
            '/' => path.contains(at) && *at != path.start,
            _ => false,
        })
        .map(|(at, c)| at + c.len_utf8())
        .chain([text.len()])
        .collect();
    let mut lines = Vec::new();
    let mut from = 0;
    while from < text.len() {
        let fits = |to: &usize| fits(text[from..*to].trim_end());
        let ends = ends.iter().copied().filter(|to| *to > from);
        let to = ends.take_while(fits).last().unwrap_or_else(|| {
            let mut inside = starts(&text[from..]).skip(1).map(|at| from + at);
            // At least one character, or there would be no end of lines.
            let first = inside.next().unwrap_or(text.len());
            inside.take_while(fits).last().unwrap_or(first)
        });
        lines.push(from..to);
        from = to;
    }
    lines
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, MouseButton, TestAppContext, px};

    use super::*;
    use crate::ui::ds::components::probe;

    /// Twenty characters fit in a line here.
    #[test]
    fn a_path_breaks_only_after_a_slash() {
        for (case, (path, shown)) in [
            (
                "/Applications/.old/FerrisPass.app",
                vec!["A copy is at ", "/Applications/.old/", "FerrisPass.app."],
            ),
            // The first slash does not stay behind alone.
            (
                "/A/FerrisPass.app",
                vec!["A copy is at /A/", "FerrisPass.app."],
            ),
            (
                "/FerrisPassFerris/a",
                vec!["A copy is at ", "/FerrisPassFerris/a."],
            ),
            // A folder with a space in its name stays whole.
            (
                "/Users/My own apps/a.app",
                vec!["A copy is at /Users/", "My own apps/a.app."],
            ),
            // A name that fits no line breaks inside, and nothing is missing.
            (
                "/abcdefghijklmnopqrstuvwxyz/a",
                vec!["A copy is at ", "/abcdefghijklmnopqrs", "tuvwxyz/a."],
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let text = format!("A copy is at {path}.");
            let lines = lines(&text, path, |line| line.chars().count() <= 20);
            let lines: Vec<_> = lines.into_iter().map(|line| &text[line]).collect();
            assert_eq!(lines, shown, "case {case}");
        }
        assert!(lines("", "/a", |_| true).is_empty());
        assert_eq!(lines("ab", "/a", |_| false), [0..1, 1..2], "it ends");
    }

    /// The lines are one text for whoever selects it.
    #[gpui::test]
    fn what_is_copied_has_no_breaks(cx: &mut TestAppContext) {
        let path = "/Applications/.ferrispass-update-Ab12Cd/FerrisPass.app";
        let text = format!("A copy of the app as it was is at {path}.");
        let shown = SharedString::from(text.clone());
        let cx = probe::window(cx, move |_, _| {
            let sentence = WithPath {
                id: "sentence".into(),
                text: shown.clone(),
                path: path.into(),
                room: 200.,
            };
            div().child(sentence).into_any_element()
        });
        let first = cx.debug_bounds("fp-path-line-0").expect("a line");
        let last = cx.debug_bounds("fp-path-line-2").expect("the third line");
        let to = last.bottom_right() - point(px(1.), px(4.));
        cx.simulate_mouse_down(
            first.origin + point(px(0.), px(4.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        let selected = cx.update(|window, cx| TextSelection::selected_text(window, cx));
        assert_eq!(selected, text);
    }
}
