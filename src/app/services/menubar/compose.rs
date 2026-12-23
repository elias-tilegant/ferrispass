//! Template images for the menu bar. AppKit supplies the color.

#![forbid(unsafe_code)]

use std::sync::OnceLock;
use tiny_skia::{FillRule, Mask, PathBuilder, Pixmap, Rect, Transform};

/// The steps the shell empties in while a copy runs out.
pub const LEVELS: u8 = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenubarState {
    pub locked: bool,
    /// How full the shell is, from 0 for no copy to [`LEVELS`].
    pub fill: u8,
    pub eye: bool,
    pub dot: bool,
}

impl MenubarState {
    pub fn normalized(self) -> Self {
        let state = Self {
            fill: if self.locked {
                0
            } else {
                self.fill.min(LEVELS)
            },
            eye: !self.locked && self.eye,
            ..self
        };
        debug_assert!(state.fill <= LEVELS && (!state.locked || (state.fill == 0 && !state.eye)));
        state
    }
}

pub struct TemplateImage {
    pub rgba_1x: Vec<u8>,
    pub rgba_2x: Vec<u8>,
    pub png_1x: Vec<u8>,
    pub png_2x: Vec<u8>,
}

/// Locked, unlocked, and unlocked with each step of the level.
const IMAGES: usize = 2 + LEVELS as usize;

/// Both scales belong to the same 18 point image. An image is drawn the
/// first time it is asked for and kept for the life of the app. The eye and
/// the dot are not drawn yet.
pub fn compose(state: MenubarState) -> &'static TemplateImage {
    static DRAWN: [OnceLock<TemplateImage>; IMAGES] = [const { OnceLock::new() }; IMAGES];
    let state = state.normalized();
    let slot = if state.locked {
        0
    } else {
        1 + usize::from(state.fill)
    };
    DRAWN[slot].get_or_init(|| encode(draw(state, 1), draw(state, 2)))
}

fn encode(small: Pixmap, large: Pixmap) -> TemplateImage {
    TemplateImage {
        png_1x: small.encode_png().expect("18 px menu bar image"),
        png_2x: large.encode_png().expect("36 px menu bar image"),
        rgba_1x: small.take(),
        rgba_2x: large.take(),
    }
}

/// The hinge the open shell turns about, and how far, as in shell-open.svg.
const HINGE: (f32, f32) = (3.25, 12.75);
const OPEN: f32 = -14.;

/// The upper edge of the shell's base line, where the level stands, before
/// the shell turns.
const FLOOR: f32 = 12.;

/// How high each step but the full one stands above [`FLOOR`]. The arch gets
/// narrower toward its top, so steps of one height would add less and less,
/// and the last one next to nothing. These divide what is left above the
/// lowest step by area. That one is thin and still 1.5 pixels at 2x.
const HEIGHTS: [f32; LEVELS as usize - 1] = [0.75, 1.33, 1.91, 2.52, 3.17, 3.87, 4.68];

fn draw(state: MenubarState, scale: u32) -> Pixmap {
    let size = 18 * scale;
    let mut image = Pixmap::new(size, size).expect("fixed menu bar image size");
    let to_pixels = |turn: Transform| turn.post_scale(scale as f32, scale as f32);
    let paint = |target: &mut Pixmap, svg: &str, turn: Transform| {
        let tree =
            usvg::Tree::from_str(svg, &usvg::Options::default()).expect("bundled menu bar SVG");
        resvg::render(&tree, to_pixels(turn), &mut target.as_mut());
    };
    let flat = Transform::identity();
    let turn = if state.locked {
        flat
    } else {
        Transform::from_rotate_at(OPEN, HINGE.0, HINGE.1)
    };
    paint(
        &mut image,
        include_str!("../../../../assets/brand/menubar/base.svg"),
        flat,
    );
    paint(
        &mut image,
        if state.locked {
            include_str!("../../../../assets/brand/menubar/shell-closed.svg")
        } else {
            include_str!("../../../../assets/brand/menubar/shell-open.svg")
        },
        flat,
    );
    if state.fill == 0 {
        // The keyhole stays on the shell as it turns.
        paint(
            &mut image,
            include_str!("../../../../assets/brand/menubar/keyhole.svg"),
            turn,
        );
        return image;
    }

    // The level takes the place of the keyhole, so even its last step does
    // not look like an unlocked app without a copy. It turns with the shell.
    let mut level = Pixmap::new(size, size).expect("fixed menu bar image size");
    paint(
        &mut level,
        include_str!("../../../../assets/brand/menubar/level.svg"),
        turn,
    );
    // The full level reaches past the arch, which covers its upper edge.
    let top = HEIGHTS
        .get(usize::from(state.fill) - 1)
        .map_or(0., |height| FLOOR - height);
    let below = Rect::from_ltrb(0., top, 18., 18.).expect("the part below the level");
    let mut cut = Mask::new(size, size).expect("fixed menu bar image size");
    cut.fill_path(
        &PathBuilder::from_rect(below),
        FillRule::Winding,
        true,
        to_pixels(turn),
    );
    level.apply_mask(&cut);
    image.draw_pixmap(
        0,
        0,
        level.as_ref(),
        &tiny_skia::PixmapPaint::default(),
        flat,
        None,
    );
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(locked: bool, fill: u8) -> MenubarState {
        MenubarState {
            locked,
            fill,
            ..Default::default()
        }
    }

    fn image(locked: bool) -> &'static TemplateImage {
        compose(state(locked, 0))
    }

    /// Every image the item can show.
    fn states() -> impl Iterator<Item = MenubarState> {
        std::iter::once(state(true, 0)).chain((0..=LEVELS).map(|fill| state(false, fill)))
    }

    fn rasters() -> impl Iterator<Item = (MenubarState, usize, &'static [u8])> {
        states().flat_map(|state| {
            let item = compose(state);
            [
                (state, 18, item.rgba_1x.as_slice()),
                (state, 36, item.rgba_2x.as_slice()),
            ]
        })
    }

    fn alpha(pixels: &[u8]) -> Vec<u8> {
        pixels.as_chunks::<4>().0.iter().map(|p| p[3]).collect()
    }

    fn ink(pixels: &[u8]) -> usize {
        alpha(pixels).into_iter().map(usize::from).sum()
    }

    #[test]
    fn locked_and_unlocked_give_different_images() {
        let (open, closed) = (image(false), image(true));
        assert_ne!(open.rgba_1x, closed.rgba_1x);
        assert_ne!(open.rgba_2x, closed.rgba_2x);
        // Just above the baseline the right edge lifts away when open.
        for (size, up, down) in [
            (18, &open.rgba_1x, &closed.rgba_1x),
            (36, &open.rgba_2x, &closed.rgba_2x),
        ] {
            let scale = size / 18;
            let at = (11 * scale * size + 14 * scale) * 4 + 3;
            assert!(up[at] < 20 && down[at] > 80);
        }
    }

    #[test]
    fn every_pixel_is_black_with_alpha_only() {
        for (state, _, pixels) in rasters() {
            assert!(
                pixels.as_chunks::<4>().0.iter().all(|p| p[..3] == [0; 3]),
                "{state:?}"
            );
        }
    }

    #[test]
    fn the_images_are_18_and_36_pixels_square() {
        for (state, size, pixels) in rasters() {
            assert_eq!(pixels.len(), size * size * 4, "{state:?}");
        }
    }

    #[test]
    fn the_outer_point_stays_clear() {
        for (state, size, pixels) in rasters() {
            let edge = size / 18;
            let inside = edge..size - edge;
            for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
                if !inside.contains(&(i % size)) || !inside.contains(&(i / size)) {
                    assert_eq!(p[3], 0, "pixel {i} at {size}px, {state:?}");
                }
            }
        }
    }

    #[test]
    fn every_image_has_something_to_show() {
        for (state, size, pixels) in rasters() {
            let ink = ink(pixels);
            assert!(
                ink > 60 * 255 * (size / 18).pow(2),
                "{ink} at {size}px, {state:?}"
            );
        }
    }

    #[test]
    fn a_locked_state_drops_fill_and_eye() {
        let state = MenubarState {
            locked: true,
            fill: 10,
            eye: true,
            dot: true,
        };
        assert_eq!(
            state.normalized(),
            MenubarState {
                fill: 0,
                eye: false,
                ..state
            }
        );
        assert_eq!(
            MenubarState {
                locked: false,
                ..state
            }
            .normalized()
            .fill,
            LEVELS
        );
        assert!(std::ptr::eq(compose(state), image(true)));
    }

    /// Each step covers the one below it and adds about as much ink as every
    /// other, at either size, so no change is harder to see than the rest.
    #[test]
    fn every_step_of_the_level_fills_the_shell_further() {
        for size in [18_usize, 36] {
            let pixels = |fill| {
                let item = compose(state(false, fill));
                let pixels = if size == 18 {
                    &item.rgba_1x
                } else {
                    &item.rgba_2x
                };
                alpha(pixels)
            };
            let sum = |pixels: &[u8]| pixels.iter().map(|a| usize::from(*a)).sum::<usize>();
            let whole = sum(&pixels(LEVELS)) - sum(&pixels(1));
            for fill in 1..LEVELS {
                let (lower, upper) = (pixels(fill), pixels(fill + 1));
                assert!(
                    lower.iter().zip(&upper).all(|(l, u)| l <= u),
                    "step {} leaves a gap in step {fill} at {size}px",
                    fill + 1
                );
                let added = (sum(&upper) - sum(&lower)) as f32 / whole as f32;
                let share = added * f32::from(LEVELS - 1);
                assert!(
                    (0.75..1.25).contains(&share),
                    "step {} adds {share} of an equal share at {size}px",
                    fill + 1
                );
            }
        }
    }

    /// The last step is not the image of an unlocked app without a copy, and
    /// the full level leaves nothing of the inside clear.
    #[test]
    fn the_level_replaces_the_keyhole() {
        // How dark the shell is at a point given before it turns.
        let at = |fill, x, y| {
            let mut point = tiny_skia::Point::from_xy(x, y);
            Transform::from_rotate_at(OPEN, HINGE.0, HINGE.1).map_point(&mut point);
            let (x, y) = ((point.x * 2.) as usize, (point.y * 2.) as usize);
            compose(state(false, fill)).rgba_2x[(y * 36 + x) * 4 + 3]
        };
        // The upper edge of the ring around the keyhole.
        assert!(at(0, 9., 8.15) > 200);
        assert_eq!(at(1, 9., 8.15), 0);
        assert_ne!(
            compose(state(false, 0)).rgba_1x,
            compose(state(false, 1)).rgba_1x
        );
        // Along the middle of the full shell, from the arch to the base.
        for y in 6..=12 {
            assert_eq!(at(LEVELS, 9., y as f32), 255, "{y}");
        }
    }

    // Replace this assertion when the eye and the dot are drawn.
    #[test]
    fn eye_and_dot_are_not_drawn_yet() {
        for plain in states() {
            for eye in [true, false] {
                for dot in [true, false] {
                    let state = MenubarState { eye, dot, ..plain };
                    assert!(std::ptr::eq(compose(state), compose(plain)));
                }
            }
        }
    }

    #[test]
    fn composing_twice_gives_the_same_bytes() {
        for state in states() {
            let cached = compose(state);
            assert!(std::ptr::eq(cached, compose(state)));
            assert_eq!(draw(state, 1).data(), cached.rgba_1x);
            assert_eq!(draw(state, 2).data(), cached.rgba_2x);
        }
    }

    #[test]
    fn the_png_decodes_to_the_same_pixels() {
        for state in states() {
            let item = compose(state);
            for (side, png, pixels) in [
                (18, &item.png_1x, &item.rgba_1x),
                (36, &item.png_2x, &item.rgba_2x),
            ] {
                let decoded = Pixmap::decode_png(png).expect("template PNG");
                assert_eq!((decoded.width(), decoded.height()), (side, side));
                assert_eq!(decoded.data(), pixels);
            }
        }
    }
}
