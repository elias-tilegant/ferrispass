//! Which rows of a long list to draw.
//!
//! The places at the side and the menus draw all their rows while they are
//! few, so that VoiceOver finds each of them. A vault can have hundreds of
//! folders and tags, and a file made by a program a hundred thousand. Of so
//! many the rows are drawn that can show in the next frame, a few around them
//! and those the caller cannot do without. The others leave their room, so
//! that the list is as high as with all of them.

use std::ops::Range;

use gpui::{Pixels, px};

/// A list with no more rows than this is drawn whole.
pub const DRAWN_WHOLE: usize = 100;

/// How many rows are drawn before and after those that show.
const AROUND: usize = 8;

/// The rows to draw of `count`, as pieces in their order. `top` says where a
/// row begins, from the first line of the list, and never goes back. `shows`
/// are the parts of the list that can be in view, and `also` the rows that are
/// drawn wherever they are.
pub fn rows_to_draw(
    count: usize,
    top: impl Fn(usize) -> Pixels,
    shows: impl IntoIterator<Item = Range<Pixels>>,
    also: impl IntoIterator<Item = usize>,
) -> Vec<Range<usize>> {
    if count <= DRAWN_WHOLE {
        return Vec::from_iter((count > 0).then_some(0..count));
    }
    // The row a line of the list is in.
    let row_at = |line: Pixels| {
        let (mut from, mut to) = (0, count);
        while to - from > 1 {
            let middle = from + (to - from) / 2;
            if top(middle) <= line {
                from = middle;
            } else {
                to = middle;
            }
        }
        from
    };
    let in_view = shows.into_iter().map(|part| {
        let last = row_at(part.end.max(part.start));
        row_at(part.start).saturating_sub(AROUND)..(last + 1 + AROUND).min(count)
    });
    let also = also.into_iter().filter(|row| *row < count);
    let mut pieces: Vec<Range<usize>> = in_view.chain(also.map(|row| row..row + 1)).collect();
    pieces.sort_by_key(|piece| piece.start);
    let mut apart: Vec<Range<usize>> = Vec::new();
    for piece in pieces {
        match apart.last_mut() {
            Some(last) if piece.start <= last.end => last.end = last.end.max(piece.end),
            _ => apart.push(piece),
        }
    }
    apart
}

/// How far a list of `height` has to be scrolled down so that a row from
/// `top` to `bottom` stands free of both edges by `clear`, or in the middle
/// if there is not that much room. It stays at `scrolled` when the row does
/// already. Of a row higher than the list the start shows.
pub fn brought_into_view(
    scrolled: Pixels,
    height: Pixels,
    (top, bottom): (Pixels, Pixels),
    clear: Pixels,
) -> Pixels {
    let clear = clear.min((height - (bottom - top)) / 2.).max(px(0.));
    scrolled
        .max(bottom + clear - height)
        .min(top - clear)
        .max(px(0.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const ROW: f32 = 28.;

    fn top(row: usize) -> Pixels {
        px(ROW * row as f32)
    }

    fn drawn(count: usize, scrolled: f32, also: &[usize]) -> Vec<Range<usize>> {
        let shows = px(scrolled)..px(scrolled + 280.);
        rows_to_draw(count, top, [shows], also.iter().copied())
    }

    fn one(from: usize, to: usize) -> Vec<Range<usize>> {
        vec![from..to; 1]
    }

    #[test]
    fn few_rows_are_all_drawn() {
        assert!(drawn(0, 0., &[]).is_empty());
        assert_eq!(drawn(100, 2_000., &[]), one(0, 100));
        assert_eq!(drawn(101, 0., &[]), one(0, 19));
    }

    #[test]
    fn of_many_those_in_view_and_the_ones_somebody_needs_are_drawn() {
        assert_eq!(drawn(1_000, 14_000., &[]), one(492, 519));
        assert_eq!(drawn(1_000, 14_000., &[3, 1_000]), [3..4, 492..519]);
        assert_eq!(drawn(1_000, 14_000., &[519, 500]), one(492, 520));
        // A list that was longer in the last frame.
        assert_eq!(drawn(1_000, 99_000., &[]), one(991, 1_000));
    }

    proptest! {
        /// Whatever shows is drawn, no row twice, and a list of a hundred
        /// thousand takes no more than what fits.
        #[test]
        fn what_shows_is_drawn(
            count in 0_usize..100_000,
            scrolled in 0_f32..3_000_000.,
            also in proptest::collection::vec(0_usize..100_000, 0..4),
        ) {
            let pieces = drawn(count, scrolled, &also);
            for pair in pieces.windows(2) {
                prop_assert!(pair[0].end < pair[1].start);
            }
            let is_drawn = |row: usize| pieces.iter().any(|piece| piece.contains(&row));
            let first = (scrolled / ROW) as usize;
            for row in (first..first + 10).chain(also.clone()).filter(|row| *row < count) {
                prop_assert!(is_drawn(row), "{row} of {count} in {pieces:?}");
            }
            prop_assert!(pieces.iter().all(|piece| piece.end <= count));
            let rows: usize = pieces.iter().map(ExactSizeIterator::len).sum();
            prop_assert!(rows <= DRAWN_WHOLE);
        }
    }
}
