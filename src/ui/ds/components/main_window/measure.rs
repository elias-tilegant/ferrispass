//! The widths of the main window: how wide the list is, and what the entry
//! gives up as it gets narrower.
//!
//! Both are plain functions of a width and know no window, so a test holds
//! every border. The parts of the entry take an [`EntryShape`] and read their
//! own measures off it; none of them looks at a width itself.

use gpui::{Pixels, px};

use crate::ui::ds::tokens::{TEXT_SIZE_STANDARD, dimension};
use crate::ui::ds::typography::TextStyle;

/// The narrowest and the widest list, in pixels. Someone who drags the edge
/// of the list stays between the two as well.
pub const LIST_MIN: f32 = 300.;
pub const LIST_MAX: f32 = 400.;

/// What the list leaves for the sidebar, the frame and the entry.
const REST_MIN: f32 = 592.;

/// From this window width on the list takes a quarter of what is added.
const LIST_GROWS_FROM: f32 = 1280.;

/// The content column of an entry, without its two side margins, in points.
const COLUMN: f32 = 580.;

/// How far the content column may stand from the left edge of the entry when
/// there is more room than it needs, in pixels.
const COLUMN_LEFT_MAX: f32 = 168.;

/// How wide the list is in a window `window` pixels wide: 308 at 900, 320
/// from 912 to 1280, 400 from 1600 on.
pub fn list_width(window: Pixels) -> Pixels {
    let window = f32::from(window);
    let grown = dimension::WIDTH_LIST + (window - LIST_GROWS_FROM).max(0.) / 4.;
    px(grown.min(window - REST_MIN).clamp(LIST_MIN, LIST_MAX))
}

/// How wide the entry is next to a list `list` pixels wide, with or without
/// the sidebar.
pub fn entry_width(window: Pixels, list: Pixels, sidebar: bool) -> Pixels {
    let left = if sidebar {
        dimension::WIDTH_SIDEBAR
    } else {
        dimension::SPACE_8
    };
    window - list - px(left + dimension::SPACE_8)
}

/// What the entry has given up at its width, from nothing to the most. Each
/// step keeps what the ones before it gave up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntryStep {
    /// Everything has its place. Above 644 the column stands in the middle.
    #[default]
    Full,
    /// Up to 600: in a copied line the dots give way to the words.
    NoCopiedDots,
    /// Up to 520: labels, gaps, title and tile are smaller, the second action
    /// stands below the button, and short words take the place of long ones.
    Narrow,
    /// Up to 340, which only large text reaches: the label stands above its
    /// value.
    Stacked,
}

impl EntryStep {
    /// Every step with the widest entry it holds for, in points at text size
    /// 13. The first has no limit.
    pub const BORDERS: [(EntryStep, f32); 3] = [
        (Self::NoCopiedDots, 600.),
        (Self::Narrow, 520.),
        (Self::Stacked, 340.),
    ];
}

/// How an entry is laid out at its width: the step it is on, and where its
/// column starts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EntryShape {
    step: EntryStep,
    left: Pixels,
    /// How wide the entry is, in points, where somebody measured it.
    width: Option<f32>,
}

impl EntryShape {
    /// The shape of an entry `width` pixels wide while text is set at
    /// `text_size`. Larger text needs more room, so the steps count in points
    /// at text size 13: an entry of 600 pixels at text size 15 is one of 520.
    pub fn for_width(width: Pixels, text_size: Pixels) -> Self {
        let scale = f32::from(text_size) / TEXT_SIZE_STANDARD;
        let width = f32::from(width);
        let points = width / scale;
        let step = EntryStep::BORDERS
            .into_iter()
            .rev()
            .find(|(_, widest)| points <= *widest)
            .map_or(EntryStep::Full, |(step, _)| step);
        let spare = (width - COLUMN * scale - 2. * dimension::SPACE_32) / 2.;
        Self {
            step,
            left: px(spare.clamp(0., COLUMN_LEFT_MAX)),
            width: Some(points),
        }
    }

    /// The shape on `step`, with the column at the left edge.
    pub fn of(step: EntryStep) -> Self {
        Self {
            step,
            ..Self::default()
        }
    }

    pub fn step(self) -> EntryStep {
        self.step
    }

    /// How far the column stands from the left edge of the entry.
    pub fn left(self) -> Pixels {
        self.left
    }

    /// Labels, gaps and wording of the narrow entry.
    pub fn narrow(self) -> bool {
        self.step >= EntryStep::Narrow
    }

    /// The label stands above its value.
    pub fn stacked(self) -> bool {
        self.step == EntryStep::Stacked
    }

    /// Whether a copied line still shows its dots beside the words.
    pub fn copied_dots(self) -> bool {
        self.step < EntryStep::NoCopiedDots
    }

    /// The side margin of the column, in pixels.
    pub fn margin(self) -> f32 {
        if self.narrow() {
            dimension::SPACE_20
        } else {
            dimension::SPACE_32
        }
    }

    /// The widest the column gets, both side margins included, in points and
    /// pixels: the points grow with the text, the pixels do not.
    pub(super) fn column_max(self) -> (f32, f32) {
        (COLUMN, 2. * dimension::SPACE_32)
    }

    /// Where labels end, in points from the start of the column.
    pub(super) fn label(self) -> f32 {
        if self.narrow() { 88. } else { 100. }
    }

    /// Between a label and its value, in points.
    pub(super) fn gap(self) -> f32 {
        if self.narrow() { 12. } else { 20. }
    }

    /// The room a value has at least, in points, for a line that is set in
    /// another way where it does not fit.
    pub(super) fn value_room(self) -> f32 {
        // Without a width it is the narrowest entry of the step.
        let width = self.width.unwrap_or_else(|| {
            let mut borders = EntryStep::BORDERS.into_iter();
            borders
                .find(|(step, _)| *step > self.step)
                .map_or(0., |(_, widest)| widest)
        });
        // The margins are pixels, so with large text there is a little more.
        let column = (width - 2. * self.margin()).clamp(0., COLUMN);
        (column - self.label() - self.gap()).max(0.)
    }

    /// The side of the large tile, in points, and its radius in pixels.
    pub(super) fn tile(self) -> (f32, f32) {
        if self.narrow() {
            (56., 13.)
        } else {
            (dimension::HEIGHT_TILE_LG, dimension::RADIUS_TILE_LG)
        }
    }

    /// The style of a short title.
    pub(super) fn title(self) -> TextStyle {
        if self.narrow() {
            TextStyle::Title1
        } else {
            TextStyle::Display
        }
    }

    /// The height of a field line, in points.
    pub(super) fn field_line(self) -> f32 {
        if self.stacked() {
            32.
        } else if self.narrow() {
            44.
        } else {
            dimension::HEIGHT_FIELD_ROW
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The formula of the list at every place it bends, and one pixel to
    /// either side.
    #[test]
    fn the_list_has_its_width_at_every_border() {
        for (window, list) in [
            (700., 300.),
            (891., 300.),
            (892., 300.),
            (893., 301.),
            (900., 308.),
            (911., 319.),
            (912., 320.),
            (913., 320.),
            (1180., 320.),
            (1280., 320.),
            (1284., 321.),
            (1440., 360.),
            (1596., 399.),
            (1600., 400.),
            (1604., 400.),
            (2560., 400.),
        ] {
            assert_eq!(list_width(px(window)), px(list), "at {window}");
        }
    }

    /// Each step begins exactly at its border: the border itself still
    /// belongs to the narrower step, half a point more to the wider one.
    #[test]
    fn each_step_begins_at_its_border() {
        let at = |width: f32| EntryShape::for_width(px(width), px(13.)).step();
        for (width, step) in [
            (900., EntryStep::Full),
            (600.5, EntryStep::Full),
            (600., EntryStep::NoCopiedDots),
            (520.5, EntryStep::NoCopiedDots),
            (520., EntryStep::Narrow),
            (340.5, EntryStep::Narrow),
            (340., EntryStep::Stacked),
            (200., EntryStep::Stacked),
        ] {
            assert_eq!(at(width), step, "at {width}");
        }
    }

    /// Larger text needs more room: the same borders, in points.
    #[test]
    fn the_steps_count_in_points_of_the_text() {
        for (step, border) in EntryStep::BORDERS {
            let width = px(border * 15. / 13.);
            let shape = EntryShape::for_width(width - px(0.01), px(15.));
            assert_eq!(shape.step(), step, "at {border} points");
            let wider = EntryShape::for_width(width + px(0.5), px(15.));
            assert!(wider.step() < step, "just above {border} points");
        }
    }

    /// The column fills the entry up to 644, stands in the middle above, and
    /// ends up at most 168 from the left.
    #[test]
    fn the_column_moves_to_the_middle_and_stops() {
        let left = |width: f32| f32::from(EntryShape::for_width(px(width), px(13.)).left());
        for (width, expected) in [
            (400., 0.),
            (644., 0.),
            (646., 1.),
            (700., 28.),
            (980., 168.),
            (982., 168.),
            (1400., 168.),
        ] {
            assert_eq!(left(width), expected, "at {width}");
        }
    }

    /// What each step gives up, and that a narrower one never takes anything
    /// back.
    #[test]
    fn a_narrower_entry_never_has_more() {
        let shapes = [
            EntryStep::Full,
            EntryStep::NoCopiedDots,
            EntryStep::Narrow,
            EntryStep::Stacked,
        ]
        .map(EntryShape::of);
        let read = shapes.map(|shape| (shape.copied_dots(), shape.narrow(), shape.stacked()));
        assert_eq!(
            read,
            [
                (true, false, false),
                (false, false, false),
                (false, true, false),
                (false, true, true),
            ]
        );
        for pair in shapes.windows(2) {
            assert!(pair[1].label() <= pair[0].label());
            assert!(pair[1].margin() <= pair[0].margin());
            assert!(pair[1].field_line() <= pair[0].field_line());
            assert!(pair[1].tile().0 <= pair[0].tile().0);
        }
    }

    /// The room of a value ends at the margin, and with the column.
    #[test]
    fn a_value_has_the_room_up_to_the_margin() {
        let room = |width: f32, text| EntryShape::for_width(px(width), px(text)).value_room();
        assert_eq!(room(628., 13.), 444.);
        assert_eq!(room(900., 13.), COLUMN - 120.);
        assert_eq!(room(521., 13.), 337.);
        assert_eq!(room(360., 13.), 220.);
        // Large text: a wide window is an entry of 544 points.
        assert!((room(628., 15.) - 360.).abs() < 1.);
        assert_eq!(EntryShape::of(EntryStep::Full).value_room(), 416.);
        assert_eq!(EntryShape::of(EntryStep::NoCopiedDots).value_room(), 336.);
    }

    /// The windows of the design, from the smallest the app allows.
    #[test]
    fn the_windows_of_the_design_have_their_shapes() {
        for (window, sidebar, entry, step) in [
            (900., true, 360., EntryStep::Narrow),
            (1180., true, 628., EntryStep::Full),
            (1180., false, 844., EntryStep::Full),
            (1072., true, 520., EntryStep::Narrow),
            (1152., true, 600., EntryStep::NoCopiedDots),
        ] {
            let window = px(window);
            let width = entry_width(window, list_width(window), sidebar);
            assert_eq!(width, px(entry), "in {window:?}");
            assert_eq!(EntryShape::for_width(width, px(13.)).step(), step);
        }
        let large = EntryShape::for_width(px(360.), px(15.));
        assert!(large.stacked(), "large text at 900");
    }
}
