//! The sprites Ferris and his things are made of, and how a picture of them
//! gets onto the screen.
//!
//! A picture is a list of sprites with a [`Place`] each, drawn in the order
//! of the list, bottom to top. All of them stand on one canvas, 1000 units
//! wide and 800 high; a [`View`] says which part of it a figure shows.

use gpui::{
    App, AssetSource as _, Bounds, Hsla, Pixels, SharedString, TransformationMatrix, Window, point,
    px, radians, size,
};

use crate::app::assets::AppAssets;
use crate::ui::ds::tokens::{Color, ColorSet};

/// The canvas the sprites are drawn on, in units.
pub(super) const CANVAS: (f32, f32) = (1000.0, 800.0);

/// The token a sprite is filled with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Paint {
    Chest,
    Hollow,
    Metal,
    Claw,
    Shell,
    Cheek,
    Eye,
    Glint,
    Key,
    Quiet,
}

/// What a figure stands before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Before {
    /// The sheet, a page or the lock screen.
    #[default]
    Page,
    /// The ground of the first start's window. His key is as green as the
    /// ground there, so it takes the color of the fittings, and the Zzz that
    /// of the quiet text on the ground.
    Ground,
}

impl Paint {
    pub(super) fn color(self, before: Before, colors: &ColorSet) -> Hsla {
        self.token(before, colors).hsla
    }

    fn token(self, before: Before, colors: &ColorSet) -> Color {
        match (before, self) {
            (Before::Ground, Self::Key) => return colors.brand_ferris_metal,
            (Before::Ground, Self::Quiet) => return colors.ground_text_secondary,
            _ => {}
        }
        match self {
            Self::Chest => colors.brand_ferris_chest,
            Self::Hollow => colors.brand_ferris_hollow,
            Self::Metal => colors.brand_ferris_metal,
            Self::Claw => colors.brand_ferris_claw,
            Self::Shell => colors.brand_ferris_shell,
            Self::Cheek => colors.brand_ferris_cheek,
            Self::Eye => colors.brand_ferris_eye,
            Self::Glint => colors.brand_ferris_glint,
            Self::Key => colors.brand_ferris_key,
            // The Zzz, the moth and the stick of the broom stand before the page
            // itself. Their lines are a point or two wide, so they need more
            // contrast than a word in the same place.
            Self::Quiet => colors.brand_ferris_quiet,
        }
    }
}

macro_rules! sprites {
    ($($variant:ident => $name:literal, $paint:ident, $square:expr;)*) => {
        /// Every sprite there is.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub(super) enum Sprite {
            $($variant,)*
        }

        impl Sprite {
            #[cfg(test)]
            pub(super) const ALL: &'static [Sprite] = &[$(Sprite::$variant,)*];

            pub(super) fn asset(self) -> SharedString {
                SharedString::new_static(match self {
                    $(Self::$variant => concat!("brand/ferris/", $name, ".svg"),)*
                })
            }

            pub(super) fn paint(self) -> Paint {
                match self {
                    $(Self::$variant => Paint::$paint,)*
                }
            }

            /// Left, top and side of the sprite's square, in units, or
            /// `None` for one that covers the whole canvas.
            fn square(self) -> Option<(f32, f32, f32)> {
                match self {
                    $(Self::$variant => $square,)*
                }
            }
        }
    };
}

sprites! {
    // The chest, cut where its lid opens.
    ChestLid => "chest-lid", Chest, None;
    ChestBase => "chest-base", Chest, None;
    MetalLid => "metal-lid", Metal, None;
    MetalBase => "metal-base", Metal, None;
    // The straps of the lid without its corners, for a lid that stands open.
    BandsLid => "bands-lid", Metal, None;
    LidHollow => "lid-hollow", Hollow, None;
    // The dark wedge under a lid that comes down.
    Gap => "gap", Hollow, None;
    // Ferris.
    Legs => "lock-legs", Claw, None;
    LegLeft => "lock-leg-left", Claw, Some((179.2, 210.58, 358.0));
    LegRight => "lock-leg-right", Claw, Some((462.8, 210.58, 358.0));
    ArmLeft => "lock-arm-left", Claw, Some((59.42, 193.49, 428.0));
    ArmRight => "lock-arm-right", Claw, Some((512.58, 193.49, 428.0));
    Shell => "lock-shell", Shell, None;
    Cheeks => "lock-cheeks", Cheek, None;
    Mouth => "lock-mouth", Eye, None;
    EyeClosedLeft => "lock-eye-closed-left", Eye, Some((296.58, 230.13, 148.0));
    EyeClosedRight => "lock-eye-closed-right", Eye, Some((551.4, 216.79, 148.0));
    EyeOpenLeft => "lock-eye-open-left", Eye, Some((296.58, 230.13, 148.0));
    EyeOpenRight => "lock-eye-open-right", Eye, Some((551.4, 216.79, 148.0));
    GlintLeft => "lock-glint-left", Glint, Some((296.58, 230.13, 148.0));
    GlintRight => "lock-glint-right", Glint, Some((551.4, 216.79, 148.0));
    FirstZ => "lock-zzz-1", Quiet, None;
    SecondZ => "lock-zzz-2", Quiet, None;
    ThirdZ => "lock-zzz-3", Quiet, None;
    // What he holds: upright, and gripped in the middle of its square.
    Key => "key", Key, Some((0.0, 0.0, 400.0));
    Plug => "plug", Key, Some((0.0, 0.0, 400.0));
    Globe => "globe", Key, Some((0.0, 0.0, 400.0));
    // What else stands or flies around.
    MothWings => "moth-wings", Quiet, Some((0.0, 0.0, 200.0));
    MothBody => "moth-body", Quiet, Some((0.0, 0.0, 200.0));
    Star => "star", Cheek, Some((0.0, 0.0, 400.0));
    StarFace => "star-face", Eye, Some((0.0, 0.0, 400.0));
    Pillow => "pillow", Metal, Some((0.0, 0.0, 400.0));
    PillowStripes => "pillow-stripes", Key, Some((0.0, 0.0, 400.0));
    Mug => "mug", Key, Some((0.0, 0.0, 300.0));
    // His broom, gripped in the middle of its square.
    BroomStick => "broom-stick", Quiet, Some((0.0, 0.0, 800.0));
    BroomHead => "broom-head", Chest, Some((0.0, 0.0, 800.0));
    BroomBand => "broom-band", Hollow, Some((0.0, 0.0, 800.0));
}

impl Sprite {
    /// Left, top, width and height, in units. It is also the `viewBox` of
    /// the sprite's file.
    pub(super) fn frame(self) -> (f32, f32, f32, f32) {
        match self.square() {
            Some((left, top, side)) => (left, top, side, side),
            None => (0.0, 0.0, CANVAS.0, CANVAS.1),
        }
    }

    /// The point the sprite turns and scales around.
    pub(super) fn middle(self) -> (f32, f32) {
        let (left, top, width, height) = self.frame();
        (left + width / 2.0, top + height / 2.0)
    }

    /// The size in whole pixels the sprite is drawn at before it is placed:
    /// at least `width` wide, and in the exact proportions of its frame, so
    /// that nothing in it is stretched to fit the pixels.
    fn raster(self, width: f32) -> (f32, f32) {
        // Five to four, or a square.
        let (across, down) = match self.square() {
            Some(_) => (1.0, 1.0),
            None => (5.0, 4.0),
        };
        let steps = (width / across - 0.001).ceil().max(1.0);
        (steps * across, steps * down)
    }
}

/// How a sprite stands in one picture: scaled and turned around its middle,
/// then moved. Lengths are units, the angle is degrees, clockwise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) turn: f32,
    pub(super) scale: (f32, f32),
    pub(super) opacity: f32,
}

impl Place {
    pub(super) const REST: Self = Self {
        x: 0.0,
        y: 0.0,
        turn: 0.0,
        scale: (1.0, 1.0),
        opacity: 1.0,
    };

    pub(super) fn lifted(y: f32) -> Self {
        Self { y, ..Self::REST }
    }

    pub(super) fn at(x: f32, y: f32) -> Self {
        Self { x, y, ..Self::REST }
    }

    pub(super) fn turned(self, turn: f32) -> Self {
        Self { turn, ..self }
    }

    pub(super) fn scaled(self, x: f32, y: f32) -> Self {
        Self {
            scale: (x, y),
            ..self
        }
    }
}

/// A sprite in its place.
pub(super) type Part = (Sprite, Place);

/// The part of the canvas a figure shows, in units. It may reach beyond the
/// canvas on every side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct View {
    pub(super) left: f32,
    pub(super) width: f32,
    pub(super) height: f32,
}

impl View {
    /// The canvas as it is.
    pub(super) const CANVAS: Self = Self {
        left: 0.0,
        width: CANVAS.0,
        height: CANVAS.1,
    };
}

/// Draws `picture` into `bounds`, which show `view`, in the colors it has
/// before what it stands in front of.
///
/// Every sprite is drawn at a size and a place in whole pixels, as GPUI
/// wants it, and the transformation carries the rest. So all parts stand
/// where the numbers say, to a fraction of a pixel: two that touch do not
/// round apart, and one that moves slowly does not step from pixel to pixel.
/// The left and the top edge of the canvas lie on a whole pixel.
pub(super) fn paint(
    picture: &[Part],
    view: View,
    before: Before,
    bounds: Bounds<Pixels>,
    colors: &ColorSet,
    window: &mut Window,
    cx: &App,
) {
    let scale = window.scale_factor();
    let unit = f32::from(bounds.size.width) * scale / view.width;
    let left = (f32::from(bounds.left()) * scale - view.left * unit).round();
    let top = (f32::from(bounds.top()) * scale).round();
    // An arm that is raised and a lid that is up reach beyond the frame.
    for &(sprite, place) in picture {
        if place.opacity <= 0.0 {
            continue;
        }
        let (_, _, width, _) = sprite.frame();
        let (middle_x, middle_y) = sprite.middle();
        let raster = sprite.raster(width * unit);
        let fit = width * unit / raster.0;
        let middle = (
            left + (middle_x + place.x) * unit,
            top + (middle_y + place.y) * unit,
        );
        let corner = (
            (middle.0 - raster.0 / 2.0).round(),
            (middle.1 - raster.1 / 2.0).round(),
        );
        let device = |x: f32, y: f32| point(px(x), px(y)).scale(1.0);
        let transformation = TransformationMatrix::unit()
            .translate(device(middle.0, middle.1))
            .rotate(radians(place.turn.to_radians()))
            .scale(size(place.scale.0 * fit, place.scale.1 * fit))
            .translate(device(
                -(corner.0 + raster.0 / 2.0),
                -(corner.1 + raster.1 / 2.0),
            ));
        let square = Bounds::new(
            point(px(corner.0 / scale), px(corner.1 / scale)),
            size(px(raster.0 / scale), px(raster.1 / scale)),
        );
        let color = sprite.paint().color(before, colors).opacity(place.opacity);
        // GPUI puts what does not overlap on one level, where the order is
        // that of the atlas, and it does not look at the transformation. A
        // layer for each sprite keeps the order of the picture.
        window.paint_layer(|window| {
            let drawn = window.paint_svg(square, sprite.asset(), None, transformation, color, cx);
            debug_assert!(drawn.is_ok(), "{sprite:?}: {drawn:?}");
        });
    }
}

/// The same as an SVG, for what GPUI does not draw. It shows the canvas and is
/// `width` wide with its left and top edge at `x` and `y` of the SVG it is put
/// into. A sprite that is not embedded is left out.
pub(super) fn svg(
    picture: &[Part],
    before: Before,
    (x, y): (f32, f32),
    width: f32,
    colors: &ColorSet,
) -> String {
    let unit = width / CANVAS.0;
    let mut svg = format!("<g transform=\"translate({x} {y}) scale({unit})\">");
    let assets = AppAssets::new();
    for &(sprite, place) in picture {
        let Ok(Some(file)) = assets.load(&sprite.asset()) else {
            continue;
        };
        let color = format!("#{:06X}", sprite.paint().token(before, colors).rgb);
        let (left, top, width, height) = sprite.frame();
        let (middle_x, middle_y) = sprite.middle();
        // Each file is an SVG of its own that shows its frame.
        let file = String::from_utf8_lossy(&file)
            .replace("currentColor", &color)
            .replacen(
                "<svg ",
                &format!("<svg x=\"{left}\" y=\"{top}\" width=\"{width}\" height=\"{height}\" "),
                1,
            );
        svg.push_str(&format!(
            "<g opacity=\"{}\" transform=\"translate({} {}) rotate({}) scale({} {}) \
             translate({} {})\">{file}</g>",
            place.opacity,
            middle_x + place.x,
            middle_y + place.y,
            place.turn,
            place.scale.0,
            place.scale.1,
            -middle_x,
            -middle_y,
        ));
    }
    svg.push_str("</g>");
    svg
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::ui::ds::tokens::Mode;

    #[test]
    fn every_sprite_is_embedded_and_has_no_color_of_its_own() {
        let assets = AppAssets::new();
        let mut files = HashSet::new();
        for sprite in Sprite::ALL {
            let path = sprite.asset();
            let file = assets
                .load(&path)
                .expect("read the assets")
                .unwrap_or_else(|| panic!("{path} is not embedded"));
            let svg = String::from_utf8(file.to_vec()).expect("a text file");
            assert!(svg.contains("currentColor"), "{path}");
            for color in ["#", "rgb", "url("] {
                assert!(!svg.contains(color), "{path} names a color: {color}");
            }
            assert!(files.insert(path), "{sprite:?} has a file of its own");
        }
        let there: HashSet<SharedString> = assets
            .list("brand/ferris")
            .expect("list the assets")
            .into_iter()
            .collect();
        assert_eq!(there, files, "every file belongs to a sprite");
    }

    /// The frame of a sprite is also the `viewBox` in its file: GPUI turns
    /// around the middle of the one, and the drawing has its pivot in the
    /// middle of the other.
    #[test]
    fn the_frame_of_a_sprite_is_its_view_box() {
        let assets = AppAssets::new();
        for sprite in Sprite::ALL {
            let file = assets.load(&sprite.asset()).unwrap().unwrap();
            let svg = String::from_utf8(file.to_vec()).unwrap();
            let start = svg.find("viewBox=\"").expect("a viewBox") + 9;
            let numbers: Vec<f32> = svg[start..]
                .split('"')
                .next()
                .unwrap()
                .split_whitespace()
                .map(|number| number.parse().unwrap())
                .collect();
            let (left, top, width, height) = sprite.frame();
            assert_eq!(numbers, [left, top, width, height], "{sprite:?}");
        }
    }

    #[test]
    fn the_figures_take_their_colors_from_the_tokens_in_all_four_modes() {
        for mode in Mode::ALL {
            let colors = mode.colors();
            for (paint, token) in [
                (Paint::Chest, colors.brand_ferris_chest),
                (Paint::Hollow, colors.brand_ferris_hollow),
                (Paint::Metal, colors.brand_ferris_metal),
                (Paint::Claw, colors.brand_ferris_claw),
                (Paint::Shell, colors.brand_ferris_shell),
                (Paint::Cheek, colors.brand_ferris_cheek),
                (Paint::Eye, colors.brand_ferris_eye),
                (Paint::Glint, colors.brand_ferris_glint),
                (Paint::Key, colors.brand_ferris_key),
                (Paint::Quiet, colors.brand_ferris_quiet),
            ] {
                let color = paint.color(Before::Page, colors);
                assert_eq!(color, token.hsla, "{paint:?} in {mode:?}");
            }
        }
        // The Zzz and the moth stand on the page and have to follow the mode.
        let quiet: HashSet<String> = Mode::ALL
            .map(|mode| format!("{:?}", Paint::Quiet.color(Before::Page, mode.colors())))
            .into();
        assert_eq!(quiet.len(), 4);
    }

    /// His green key would be gone on the green ground.
    #[test]
    fn on_the_ground_his_key_and_the_zzz_can_be_seen() {
        for colors in Mode::ALL.map(Mode::colors) {
            let ground = |paint: Paint| paint.color(Before::Ground, colors);
            assert_eq!(ground(Paint::Key), colors.brand_ferris_metal.hsla);
            assert_eq!(ground(Paint::Quiet), colors.ground_text_secondary.hsla);
            assert_eq!(ground(Paint::Shell), colors.brand_ferris_shell.hsla);
        }
    }

    /// A sprite is drawn in whole pixels and in the proportions of its
    /// frame, never smaller than it stands on the screen, so that it is
    /// only ever made smaller, by less than the step to the next size.
    #[test]
    fn a_sprite_is_drawn_in_whole_pixels_and_its_own_proportions() {
        for sprite in Sprite::ALL {
            let (_, _, width, height) = sprite.frame();
            for points in [64.0, 80.0, 90.0, 108.0, 110.0, 120.0, 140.0] {
                for scale in [1.0, 1.15, 2.0] {
                    let wide = width * points * scale / CANVAS.0;
                    let (across, down) = sprite.raster(wide);
                    assert_eq!((across.fract(), down.fract()), (0.0, 0.0));
                    assert!(across >= wide - 0.01 && across < wide + 5.0, "{sprite:?}");
                    assert!((across / down - width / height).abs() < 0.0001);
                }
            }
        }
        // At the size of the lock screen on a Retina display they fit.
        assert_eq!(Sprite::Shell.raster(240.0), (240.0, 192.0));
    }

    /// A sprite stands in the SVG where [`paint`] puts it: turned and scaled
    /// around its own middle and then moved, in the color of its token.
    #[test]
    fn the_svg_puts_a_sprite_where_its_place_says() {
        use tiny_skia::{Pixmap, Transform};

        let colors = Mode::Dark.colors();
        // Left, top, right and bottom of what is drawn, in units of the canvas.
        let drawn = |place: Place| {
            let picture = [(Sprite::Mug, place)];
            let figure = svg(&picture, Before::Page, (20.0, 10.0), 500.0, colors);
            let whole = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"600\" height=\"500\">\
                 {figure}</svg>"
            );
            let tree = usvg::Tree::from_str(&whole, &usvg::Options::default());
            let mut pixels = Pixmap::new(600, 500).expect("a fixed size");
            resvg::render(
                &tree.expect("an SVG"),
                Transform::identity(),
                &mut pixels.as_mut(),
            );
            let token = colors.brand_ferris_key.rgb;
            let there = |x: u32, y: u32| {
                let color = pixels.pixel(x, y).expect("inside").demultiply();
                let [r, g, b] = [color.red(), color.green(), color.blue()].map(u32::from);
                color.alpha() > 127 && (r << 16 | g << 8 | b) == token
            };
            let all = (0..500).flat_map(|y| (0..600).map(move |x| (x, y)));
            let all: Vec<_> = all.filter(|(x, y)| there(*x, *y)).collect();
            assert!(!all.is_empty(), "nothing at {place:?}");
            let (xs, ys) = (all.iter().map(|it| it.0), all.iter().map(|it| it.1));
            let unit =
                |pixel: Option<u32>, from: f32| (pixel.expect("something") as f32 - from) * 2.0;
            [
                unit(xs.clone().min(), 20.0),
                unit(ys.clone().min(), 10.0),
                unit(xs.max().map(|x| x + 1), 20.0),
                unit(ys.max().map(|y| y + 1), 10.0),
            ]
        };
        let near = |a: [f32; 4], b: [f32; 4]| {
            let apart = a.iter().zip(b).map(|(a, b)| (a - b).abs());
            assert!(apart.fold(0.0, f32::max) <= 4.0, "{a:?} and {b:?}");
        };
        let (x, y) = Sprite::Mug.middle();
        let rest = drawn(Place::REST);
        let [left, top, right, bottom] = rest;
        near(
            drawn(Place::at(300.0, 200.0)),
            [left + 300.0, top + 200.0, right + 300.0, bottom + 200.0],
        );
        // A quarter to the right: what was on the left is above.
        near(
            drawn(Place::at(100.0, 100.0).turned(90.0)),
            [
                x - (bottom - y) + 100.0,
                y + (left - x) + 100.0,
                x - (top - y) + 100.0,
                y + (right - x) + 100.0,
            ],
        );
        near(
            drawn(Place::REST.scaled(0.5, 1.0)),
            [x + (left - x) / 2.0, top, x + (right - x) / 2.0, bottom],
        );
    }
}
