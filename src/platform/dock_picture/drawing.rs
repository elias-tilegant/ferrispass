//! The lock screen as the small window that stands in the Dock: Ferris asleep on
//! the chest, the field with its button and the three buttons of a window. The
//! title and the icon of the app come on top of it as macOS draws them (`tile`).
//!
//! It is an SVG in the colors of the tokens, drawn once for each look and each
//! kind of display. Lengths are units: the tile is 512 wide and high, and four
//! of them are a point. They count from above.

use std::sync::OnceLock;

use tiny_skia::{Pixmap, Transform};

use crate::ui::ds::Mode;
use crate::ui::ds::components::Ferris;
use crate::ui::ds::tokens::Color;

/// How wide and how high a tile is. macOS says 128 points.
pub(super) const TILE: f32 = 512.0;

/// How many pixels wide the picture is on a display with one and on one with two
/// for each point.
pub(super) const SIDES: [u32; 2] = [128, 256];

/// Left, top, width and height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Area {
    pub(super) left: f32,
    pub(super) top: f32,
    pub(super) width: f32,
    pub(super) height: f32,
}

/// The window, as wide and as high as macOS puts one of another app there.
pub(super) const WINDOW: Area = Area {
    left: 16.0,
    top: 96.0,
    width: 480.0,
    height: 320.0,
};

/// The icon of the app over the corner of its window, where macOS has it in the
/// tiles it draws itself. The picture of an icon has a margin of its own.
pub(super) const ICON: Area = Area {
    left: 316.0,
    top: 314.4,
    width: 188.0,
    height: 188.0,
};

/// The middle of the title's line.
pub(super) const TITLE: (f32, f32) = (256.0, 275.5);
/// How large the title is if it has the room.
pub(super) const TITLE_SIZE: f32 = 31.0;
/// As wide as it may be: the window without a margin on both sides.
const TITLE_ROOM: f32 = WINDOW.width - 2.0 * 24.0;
/// Below that nobody can read it.
const SMALLEST_TITLE: f32 = 22.0;

/// How large a title is drawn that is `width` wide at [`TITLE_SIZE`]. `None`
/// where it does not fit at a size that can be read: then there is none, and
/// never half of one.
pub(super) fn title_size(width: f32) -> Option<f32> {
    let size = TITLE_SIZE * (TITLE_ROOM / width).min(1.0);
    (size >= SMALLEST_TITLE).then_some(size)
}

const RADIUS: f32 = 14.0;
const FERRIS_WIDTH: f32 = 153.5;
/// Where the canvas he is drawn on begins below the edge of the window.
const FERRIS_TOP: f32 = 26.7;

fn svg(mode: Mode) -> String {
    let colors = mode.colors();
    let hex = |color: Color| format!("#{:06X}", color.rgb);
    let (width, height) = (WINDOW.width, WINDOW.height);
    let light = hex(colors.border_keycap);
    let lights = [20, 37, 54]
        .map(|x| format!("<circle cx=\"{x}\" cy=\"20\" r=\"6\" fill=\"{light}\"/>"))
        .concat();
    let at = ((width - FERRIS_WIDTH) / 2.0, FERRIS_TOP);
    let ferris = Ferris::asleep_as_svg(at, FERRIS_WIDTH, colors);
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{TILE}\" height=\"{TILE}\">\
         <g transform=\"translate({} {})\">\
         <rect width=\"{width}\" height=\"{height}\" rx=\"{RADIUS}\" fill=\"{}\"/>{lights}{ferris}\
         <rect x=\"90\" y=\"214\" width=\"300\" height=\"46\" rx=\"23\" fill=\"{}\" \
         stroke=\"{}\" stroke-width=\"2\"/>\
         <rect x=\"282\" y=\"219\" width=\"103\" height=\"36\" rx=\"18\" fill=\"{}\"/></g></svg>",
        WINDOW.left,
        WINDOW.top,
        hex(colors.bg_window),
        hex(colors.field_bg),
        hex(colors.field_border),
        hex(colors.button_primary_bg),
    )
}

/// The picture in the colors of `mode`, `side` pixels wide and high. It is drawn
/// the first time somebody asks for it.
pub(super) fn png(mode: Mode, side: u32) -> &'static [u8] {
    static DRAWN: [[OnceLock<Vec<u8>>; SIDES.len()]; Mode::ALL.len()] =
        [const { [const { OnceLock::new() }; SIDES.len()] }; Mode::ALL.len()];
    let at = SIDES.iter().position(|it| *it == side);
    DRAWN[mode as usize][at.expect("one of the two")].get_or_init(|| draw(mode, side))
}

/// Draws all of them, so that a lock has nothing left to draw.
#[cfg(all(target_os = "macos", not(test)))]
pub(super) fn draw_all() {
    for (mode, side) in Mode::ALL
        .iter()
        .flat_map(|mode| SIDES.map(|it| (*mode, it)))
    {
        png(mode, side);
    }
}

fn draw(mode: Mode, side: u32) -> Vec<u8> {
    let mut picture = Pixmap::new(side, side).expect("a fixed size");
    let tree = usvg::Tree::from_str(&svg(mode), &usvg::Options::default());
    let scale = side as f32 / TILE;
    resvg::render(
        &tree.expect("our own SVG"),
        Transform::from_scale(scale, scale),
        &mut picture.as_mut(),
    );
    picture.encode_png().expect("a small picture")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::ds::ColorSet;

    struct Picture(Pixmap);

    impl Picture {
        fn of(mode: Mode) -> Self {
            Self(Pixmap::decode_png(png(mode, SIDES[1])).expect("a PNG"))
        }

        /// The color at this place in units, if nothing shines through.
        fn at(&self, x: f32, y: f32) -> Option<u32> {
            let pixel = |it: f32| (it * SIDES[1] as f32 / TILE) as u32;
            let color = self.0.pixel(pixel(x), pixel(y)).expect("inside");
            let color = color.demultiply();
            let [r, g, b] = [color.red(), color.green(), color.blue()].map(u32::from);
            (color.alpha() == 255).then_some(r << 16 | g << 8 | b)
        }

        /// How much of the area of `within` has this color and no other mixed in.
        fn share(&self, color: Color, within: Area) -> f32 {
            let steps = |from: f32, length: f32| {
                (0..(length / 2.0) as u32).map(move |step| from + step as f32 * 2.0 + 1.0)
            };
            let all: Vec<_> = steps(within.top, within.height)
                .flat_map(|y| steps(within.left, within.width).map(move |x| (x, y)))
                .collect();
            let there = all
                .iter()
                .filter(|(x, y)| self.at(*x, *y) == Some(color.rgb));
            there.count() as f32 / all.len() as f32
        }
    }

    /// In the units of the tile.
    fn in_the_window(left: f32, top: f32, width: f32, height: f32) -> Area {
        Area {
            left: WINDOW.left + left,
            top: WINDOW.top + top,
            width,
            height,
        }
    }

    /// A window with round corners and nothing around it, on the ground the lock
    /// screen has in this look, with its field and its button.
    #[test]
    fn it_is_a_small_window_in_the_colors_of_the_look() {
        for mode in Mode::ALL {
            let picture = Picture::of(mode);
            let colors: &ColorSet = mode.colors();
            let right = WINDOW.left + WINDOW.width;
            let bottom = WINDOW.top + WINDOW.height;
            for outside in [
                (1.0, 1.0),
                (256.0, WINDOW.top - 3.0),
                (256.0, bottom + 3.0),
                (WINDOW.left - 3.0, 256.0),
                (right + 3.0, 256.0),
                (WINDOW.left + 1.0, WINDOW.top + 1.0),
                (right - 1.0, bottom - 1.0),
            ] {
                assert_eq!(
                    picture.at(outside.0, outside.1),
                    None,
                    "{mode:?} {outside:?}"
                );
            }
            for inside in [
                (WINDOW.left + 1.0, 256.0),
                (right - 1.0, 256.0),
                (256.0, WINDOW.top + 1.0),
                (256.0, bottom - 1.0),
                TITLE,
            ] {
                let ground = Some(colors.bg_window.rgb);
                assert_eq!(
                    picture.at(inside.0, inside.1),
                    ground,
                    "{mode:?} {inside:?}"
                );
            }
            let field = in_the_window(120.0, 224.0, 140.0, 26.0);
            assert_eq!(picture.share(colors.field_bg, field), 1.0, "{mode:?}");
            let button = in_the_window(300.0, 224.0, 66.0, 26.0);
            assert_eq!(picture.share(colors.button_primary_bg, button), 1.0);
            let lights = in_the_window(14.0, 14.0, 46.0, 12.0);
            assert!(
                picture.share(colors.border_keycap, lights) > 0.3,
                "{mode:?}"
            );
        }
    }

    /// He sleeps on the closed chest: his eyes are shut, so nothing in them
    /// glints, and the chest is not hollow. Below him is the title's line, which
    /// he leaves free, and he stands in the middle.
    #[test]
    fn ferris_sleeps_on_the_chest_above_the_title() {
        for mode in Mode::ALL {
            let picture = Picture::of(mode);
            let colors = mode.colors();
            let him = in_the_window(150.0, 26.0, 180.0, 126.0);
            for (color, least) in [
                (colors.brand_ferris_shell, 0.16),
                (colors.brand_ferris_chest, 0.10),
                (colors.brand_ferris_metal, 0.03),
                (colors.brand_ferris_claw, 0.02),
                (colors.brand_ferris_eye, 0.002),
            ] {
                let share = picture.share(color, him);
                assert!(share > least, "{mode:?} {:06X}: {share}", color.rgb);
            }
            for none in [colors.brand_ferris_glint, colors.brand_ferris_hollow] {
                // Another part can have the same color.
                if [colors.bg_window, colors.brand_ferris_eye]
                    .map(|it| it.rgb)
                    .contains(&none.rgb)
                {
                    continue;
                }
                assert_eq!(picture.share(none, him), 0.0, "{mode:?} {:06X}", none.rgb);
            }
            let line = in_the_window(1.0, 154.0, WINDOW.width - 2.0, 52.0);
            assert_eq!(picture.share(colors.bg_window, line), 1.0, "{mode:?}");
            let left = picture.share(
                colors.brand_ferris_chest,
                in_the_window(140.0, 90.0, 100.0, 60.0),
            );
            let right = picture.share(
                colors.brand_ferris_chest,
                in_the_window(240.0, 90.0, 100.0, 60.0),
            );
            assert!((left - right).abs() < 0.01, "{left} and {right}");
        }
    }

    /// No text stands in the drawing, so nothing about a vault can.
    #[test]
    fn nothing_is_written_in_the_drawing() {
        for mode in Mode::ALL {
            assert!(!svg(mode).contains("<text"));
        }
    }

    #[test]
    fn a_title_shrinks_and_goes_before_it_is_cut() {
        assert_eq!(title_size(200.0), Some(TITLE_SIZE));
        assert_eq!(title_size(TITLE_ROOM), Some(TITLE_SIZE));
        let smaller = title_size(TITLE_ROOM * 1.25).expect("it can be read");
        assert!((smaller - TITLE_SIZE * 0.8).abs() < 0.01, "{smaller}");
        assert_eq!(title_size(TITLE_ROOM * 2.0), None);
    }

    /// The line of the title ends above the icon, whatever the title is.
    #[test]
    fn the_icon_begins_below_the_title() {
        assert!(TITLE.1 + TITLE_SIZE * 0.65 < ICON.top);
    }
}
