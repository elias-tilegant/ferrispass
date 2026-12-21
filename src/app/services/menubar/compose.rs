//! Template images for the menu bar. AppKit supplies the color.

#![forbid(unsafe_code)]

use std::sync::OnceLock;
use tiny_skia::{Pixmap, Transform};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenubarState {
    pub locked: bool,
    pub fill: u8,
    pub eye: bool,
    pub dot: bool,
}

impl MenubarState {
    pub fn normalized(self) -> Self {
        let state = Self {
            fill: if self.locked { 0 } else { self.fill.min(8) },
            eye: !self.locked && self.eye,
            ..self
        };
        debug_assert!(state.fill <= 8 && (!state.locked || (state.fill == 0 && !state.eye)));
        state
    }
}

pub struct TemplateImage {
    pub rgba_1x: Vec<u8>,
    pub rgba_2x: Vec<u8>,
    pub png_1x: Vec<u8>,
    pub png_2x: Vec<u8>,
}

/// Both scales belong to the same 18 point image. There are only two
/// silhouettes for now, so keep one copy of each for the life of the app.
pub fn compose(state: MenubarState) -> &'static TemplateImage {
    static IMAGES: OnceLock<[TemplateImage; 2]> = OnceLock::new();
    let images = IMAGES.get_or_init(|| {
        let [open, closed] = draw(1);
        let [open_retina, closed_retina] = draw(2);
        [encode(open, open_retina), encode(closed, closed_retina)]
    });
    &images[usize::from(state.normalized().locked)]
}

fn encode(small: Pixmap, large: Pixmap) -> TemplateImage {
    TemplateImage {
        png_1x: small.encode_png().expect("18 px menu bar image"),
        png_2x: large.encode_png().expect("36 px menu bar image"),
        rgba_1x: small.take(),
        rgba_2x: large.take(),
    }
}

fn draw(scale: u32) -> [Pixmap; 2] {
    let size = 18 * scale;
    let scale = scale as f32;
    let mut base = Pixmap::new(size, size).expect("fixed menu bar image size");
    let paint = |target: &mut Pixmap, svg: &str, transform: Transform| {
        let tree =
            usvg::Tree::from_str(svg, &usvg::Options::default()).expect("bundled menu bar SVG");
        resvg::render(
            &tree,
            transform.post_scale(scale, scale),
            &mut target.as_mut(),
        );
    };
    let flat = Transform::identity();
    paint(
        &mut base,
        include_str!("../../../../assets/brand/menubar/base.svg"),
        flat,
    );
    let mut open = base.clone();
    let mut closed = base;
    paint(
        &mut closed,
        include_str!("../../../../assets/brand/menubar/shell-closed.svg"),
        flat,
    );
    paint(
        &mut open,
        include_str!("../../../../assets/brand/menubar/shell-open.svg"),
        flat,
    );

    // Keep the keyhole on the shell as it turns about the left hinge.
    let keyhole = include_str!("../../../../assets/brand/menubar/keyhole.svg");
    paint(&mut closed, keyhole, flat);
    paint(
        &mut open,
        keyhole,
        Transform::from_rotate_at(-14., 3.25, 12.75),
    );
    [open, closed]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(locked: bool) -> &'static TemplateImage {
        compose(MenubarState {
            locked,
            ..Default::default()
        })
    }

    fn rasters() -> impl Iterator<Item = (usize, &'static [u8])> {
        [false, true].into_iter().flat_map(|locked| {
            let item = image(locked);
            [(18, item.rgba_1x.as_slice()), (36, item.rgba_2x.as_slice())]
        })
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
        for (_, pixels) in rasters() {
            assert!(pixels.as_chunks::<4>().0.iter().all(|p| p[..3] == [0; 3]));
        }
    }

    #[test]
    fn the_images_are_18_and_36_pixels_square() {
        for (size, pixels) in rasters() {
            assert_eq!(pixels.len(), size * size * 4);
        }
    }

    #[test]
    fn the_outer_point_stays_clear() {
        for (size, pixels) in rasters() {
            let edge = size / 18;
            let inside = edge..size - edge;
            for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
                if !inside.contains(&(i % size)) || !inside.contains(&(i / size)) {
                    assert_eq!(p[3], 0, "pixel {i} at {size}px");
                }
            }
        }
    }

    #[test]
    fn both_images_have_something_to_show() {
        for (size, pixels) in rasters() {
            let ink: usize = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| usize::from(p[3]))
                .sum();
            assert!(ink > 60 * 255 * (size / 18).pow(2), "{ink} at {size}px");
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
            8
        );
    }

    // Replace this assertion when the clipboard level is drawn.
    #[test]
    fn fill_eye_and_dot_are_not_drawn_yet() {
        for locked in [true, false] {
            for fill in 0..=8 {
                for eye in [true, false] {
                    for dot in [true, false] {
                        let state = MenubarState {
                            locked,
                            fill,
                            eye,
                            dot,
                        };
                        assert!(std::ptr::eq(compose(state), image(locked)));
                    }
                }
            }
        }
    }

    #[test]
    fn composing_twice_gives_the_same_bytes() {
        for locked in [true, false] {
            assert!(std::ptr::eq(image(locked), image(locked)));
            for scale in [1, 2] {
                let fresh = draw(scale);
                let cached = image(locked);
                let bytes = if scale == 1 {
                    &cached.rgba_1x
                } else {
                    &cached.rgba_2x
                };
                assert_eq!(fresh[usize::from(locked)].data(), bytes);
            }
        }
    }

    #[test]
    fn the_png_decodes_to_the_same_pixels() {
        for locked in [true, false] {
            let item = image(locked);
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
