//! For the tests of the windows: whether somebody can see that a page goes on
//! below its room.

use gpui::{Bounds, Pixels, VisualTestContext};

use super::super::main_window::FOLD;
use crate::ui::ds::typography::u;

/// A page has no more of one kind than this.
const MANY: usize = 40;

/// What has lines on a page, with the air above the first one and the height of
/// a line, in points. The parts of a page come last, for those with nothing in
/// them that is named here.
const WITH_LINES: [(&str, f32, f32); 6] = [
    ("fp-start-fact-", 0., 18.),
    ("fp-step-", 0., 18.),
    ("fp-choice-", 9., 17.),
    ("fp-vault-", 9., 17.),
    ("fp-way-", 8., 17.),
    ("fp-start-part-", 0., 16.),
];

/// The letters of a line stand this far below its upper edge, in shares of its
/// height, and end here.
const LETTERS: (f32, f32) = (0.18, 0.82);

/// How much of a line somebody sees above `low`, where a fade of `high` ends.
fn seen(line: (f32, f32), low: f32, high: f32) -> f32 {
    const PIECES: usize = 20;
    let one = |n: usize| {
        let at = line.0 + (line.1 - line.0) * (n as f32 + 0.5) / PIECES as f32;
        ((low - at) / high).clamp(0., 1.)
    };
    (0..PIECES).map(one).sum::<f32>() / PIECES as f32
}

/// Whether something follows below and no line is cut by the fade: what is
/// above it is there as a whole, and of what follows there is a trace at most.
/// That looks like the end of the page.
pub(crate) fn is_not_to_be_seen(cx: &mut VisualTestContext) -> bool {
    let unit = cx.update(|window, _| f32::from(u(1.).to_pixels(window.rem_size())));
    let mut bounds = |part: String| -> Option<Bounds<Pixels>> { cx.debug_bounds(part.leak()) };
    let middle = bounds("fp-start-middle".into()).expect("the middle");
    let end = bounds("fp-start-end".into()).expect("the end");
    let low = f32::from(middle.bottom());
    if f32::from(end.bottom()) <= low + 1. {
        return false;
    }
    let mut found: Vec<Bounds<Pixels>> = Vec::new();
    let mut lines = Vec::new();
    for (kind, air, line) in WITH_LINES {
        for n in 0..MANY {
            let Some(part) = bounds(format!("{kind}{n}")) else {
                continue;
            };
            if found.iter().any(|inner| part.contains(&inner.center())) {
                continue;
            }
            found.push(part);
            let (line, mut at) = (line * unit, f32::from(part.top()) + air * unit);
            while at + line <= f32::from(part.bottom()) + 1. {
                lines.push((at + LETTERS.0 * line, at + LETTERS.1 * line));
                at += line;
            }
        }
    }
    let high = FOLD * unit;
    let seen: Vec<f32> = lines.iter().map(|line| seen(*line, low, high)).collect();
    let is_hidden = seen.iter().any(|seen| *seen < 0.3);
    let is_cut = seen.iter().any(|seen| (0.3..0.95).contains(seen));
    is_hidden && !is_cut
}

#[cfg(test)]
mod tests {
    use super::seen;

    #[test]
    fn a_line_in_the_fade_is_seen_in_part() {
        assert_eq!(seen((0., 10.), 100., 28.), 1.);
        assert_eq!(seen((100., 110.), 100., 28.), 0.);
        // Right below the middle of the fade.
        let half = seen((81., 91.), 100., 28.);
        assert!((0.45..0.55).contains(&half), "{half}");
    }
}
