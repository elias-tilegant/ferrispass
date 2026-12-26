//! The tile of an entry in the main window: 32 in a row, 60 in the head of
//! the entry.
//!
//! It shows what [`Tile`](super::super::Tile) shows, the glyph of a kind, the
//! three letters of an SAP system or the website's own icon, and differs in
//! three things. A website without an icon has the first letter of its name
//! there, so that a list of them is no column of globes. A website's icon
//! takes the place of the tile and has its round corners when it has about as
//! many pixels; one with fewer stands on the tile with round corners of its
//! own. No icon is drawn larger than it is, which is the rule for all that
//! comes from a vault. And the edge is the line of the entry, which shows on
//! the second tone of the sheet too.
//!
//! The tile writes no node: the row and the title say what it shows.

use gpui::{
    AnyElement, App, Hsla, Img, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, SharedString, Size as Extent, Styled as _, Window, div, img,
    prelude::FluentBuilder as _, px,
};

use super::EntryShape;
use super::name::joins;
use crate::app::kinds::Sid;
use crate::domain::FaviconImage;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The glyph on the large tile, in points.
const GLYPH_LG: f32 = 28.;

/// The room for a website icon that is too small to take the place of the
/// tile, on the tile of a row and on the large one, in points.
const ICON_ROOM: (f32, f32) = (20., 36.);

/// An icon this much of the tile takes its place. The rest is what large text
/// adds to a tile, so that an icon does not go back into a frame for it.
const FILLS: f32 = 0.85;

/// The letter that stands for a website: the first letter or digit of its
/// name, with the accents that belong to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileLetter(SharedString);

impl TileLetter {
    /// `None` for a name without a letter and without a digit.
    pub fn of(name: &str) -> Option<Self> {
        let mut rest = name.chars().skip_while(|c| !c.is_alphanumeric());
        let first = rest.next()?;
        let mut upper = first.to_uppercase();
        // "\u{df}" would become two letters.
        let mut letter = match (upper.next(), upper.next()) {
            (Some(one), None) => String::from(one),
            _ => String::from(first),
        };
        letter.extend(rest.take_while(|c| joins(*c)));
        Some(Self(letter.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, PartialEq)]
enum Face {
    Glyph(FpIcon),
    Monogram(SharedString),
    Letter(TileLetter),
    Website(FaviconImage, Option<TileLetter>),
}

/// How large the tile is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Size {
    #[default]
    Row,
    /// The glyph alone, in a row of one line.
    Bare,
    Large(EntryShape),
}

/// The tile of an entry.
#[derive(Clone, PartialEq, IntoElement)]
pub struct EntryTile {
    face: Face,
    production: bool,
    selected: bool,
    size: Size,
}

impl EntryTile {
    /// The glyph of a kind.
    pub fn new(icon: FpIcon) -> Self {
        Self::of(Face::Glyph(icon))
    }

    /// The id of an SAP system, such as "NHP".
    pub fn monogram(sid: &Sid) -> Self {
        Self::of(Face::Monogram(sid.as_str().to_string().into()))
    }

    /// A web login: its own icon from the vault, else the letter of its
    /// name, else the globe.
    pub fn website(icon: Option<FaviconImage>, letter: Option<TileLetter>) -> Self {
        Self::of(match (icon, letter) {
            (Some(icon), letter) => Face::Website(icon, letter),
            (None, Some(letter)) => Face::Letter(letter),
            (None, None) => Face::Glyph(FpIcon::TypeWeb),
        })
    }

    fn of(face: Face) -> Self {
        Self {
            face,
            production: false,
            selected: false,
            size: Size::Row,
        }
    }

    /// Whether the entry is a production system, which takes the ochre of
    /// its word.
    pub fn production(mut self, production: bool) -> Self {
        self.production = production;
        self
    }

    /// The tile of the selected row. The row sets it.
    pub(super) fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// The glyph without its square. The row sets it.
    pub(super) fn bare(mut self) -> Self {
        self.size = Size::Bare;
        self
    }

    /// The tile in the head of the entry. The title sets it.
    pub(super) fn large(mut self, shape: EntryShape) -> Self {
        self.size = Size::Large(shape);
        self
    }

    /// The side in points and the radius in pixels.
    fn measures(&self) -> (f32, f32) {
        match self.size {
            Size::Row => (dimension::HEIGHT_TILE, dimension::RADIUS_MD),
            Size::Bare => (16., 0.),
            Size::Large(shape) => shape.tile(),
        }
    }
}

/// `icon`, `extent` large with round corners.
fn rounded(icon: &FaviconImage, extent: Extent<Pixels>, radius: f32) -> Img {
    img(icon.image().clone())
        .debug_selector(|| "fp-entry-tile-icon".into())
        .flex_none()
        .w(extent.width)
        .h(extent.height)
        .rounded(px(radius))
}

impl RenderOnce for EntryTile {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let (side, radius) = self.measures();
        let bare = self.size == Size::Bare;
        let large = matches!(self.size, Size::Large(_));
        let tile = div()
            .debug_selector(|| "fp-entry-tile".into())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(u(side));

        // How large the icon can be drawn in a square of `points`.
        let fitted = |icon: &FaviconImage, points: f32| {
            let room = u(points).to_pixels(window.rem_size());
            icon.fitted(room, window.scale_factor())
        };
        if let Face::Website(icon, _) = &self.face
            && !bare
            && let Some(extent) = fitted(icon, side)
            && extent.width == extent.height
            && extent.width >= u(side * FILLS).to_pixels(window.rem_size())
        {
            return tile.child(rounded(icon, extent, radius)).into_any_element();
        }

        let (surface, edge, ink): (Hsla, Hsla, Hsla) = if self.production {
            (
                colors.tile_prd_bg.hsla,
                colors.tile_prd_border.hsla,
                colors.tile_prd_text.hsla,
            )
        } else if self.selected || matches!(self.face, Face::Monogram(_)) {
            (
                colors.tile_sid_bg.hsla,
                colors.entry_line.hsla,
                colors.tile_sid_text.hsla,
            )
        } else {
            (
                colors.tile_bg.hsla,
                colors.entry_line.hsla,
                colors.tile_glyph.hsla,
            )
        };
        let ink = if bare && !self.production {
            colors.text_secondary.hsla
        } else {
            ink
        };
        let drawn = |icon: FpIcon| {
            glyph(icon, IconSize::Standard16)
                .when(large, |this| this.size(u(GLYPH_LG)))
                .text_color(ink)
        };
        let letters = |letters: SharedString, style: TextStyle| {
            div()
                .debug_selector(|| "fp-entry-tile-letters".into())
                .flex_none()
                .whitespace_nowrap()
                .text_style(style)
                .text_color(ink)
                .child(letters)
                .into_any_element()
        };
        let letter = |letter: Option<TileLetter>| match letter {
            Some(letter) if large => letters(letter.0, TextStyle::LetterLg),
            Some(letter) if !bare => letters(letter.0, TextStyle::Letter),
            _ => drawn(FpIcon::TypeWeb).into_any_element(),
        };
        let face: AnyElement = match self.face {
            Face::Glyph(icon) => drawn(icon).into_any_element(),
            Face::Monogram(_) if bare => drawn(FpIcon::TypeSap).into_any_element(),
            Face::Monogram(sid) => letters(
                sid,
                match self.size {
                    Size::Large(shape) if shape.narrow() => TextStyle::MonogramMd,
                    Size::Large(_) => TextStyle::MonogramLg,
                    _ => TextStyle::Monogram,
                },
            ),
            Face::Letter(first) => letter(Some(first)),
            Face::Website(icon, first) => {
                let (room, radius) = match self.size {
                    Size::Large(_) => (ICON_ROOM.1, dimension::RADIUS_MD),
                    Size::Row => (ICON_ROOM.0, dimension::RADIUS_XS),
                    Size::Bare => (side, dimension::RADIUS_XS),
                };
                match fitted(&icon, room) {
                    Some(extent) => rounded(&icon, extent, radius).into_any_element(),
                    // Too small to show anything.
                    None => letter(first),
                }
            }
        };
        let tile = tile.child(face);
        if bare {
            tile.into_any_element()
        } else {
            tile.rounded(px(radius))
                .border_1()
                .border_color(edge)
                .bg(surface)
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::super::super::probe;
    use super::super::EntryStep;
    use super::super::nodes::heard;
    use super::*;

    fn sid() -> Sid {
        Sid::parse("NHP").expect("a system id")
    }

    /// The tile is a picture of what the row and the title say in words.
    #[gpui::test]
    fn a_tile_says_nothing(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            div()
                .child(EntryTile::monogram(&sid()).production(true))
                .child(EntryTile::new(FpIcon::TypeServer).large(EntryShape::default()))
                .into_any_element()
        });
        assert_eq!(said, []);
    }

    /// An icon with the pixels for it takes the place of the tile and keeps
    /// the place's size. One with fewer is drawn as large as it is and no
    /// larger, on the tile, and one that is too small leaves it to the
    /// letter.
    /// The test window has two pixels to a point, as a Retina display does.
    #[gpui::test]
    fn a_website_icon_fills_its_tile_or_stands_on_it(cx: &mut TestAppContext) {
        let picture = crate::custom_icon::decode(&crate::custom_icon::tests::png(64, 64));
        let picture = picture.expect("an icon").image().clone();
        // The side of the icon in pixels; what is drawn in points, on the
        // large tile of 60 and in the row of 32; whether the tile shows.
        for (pixels, large, on_large, row, on_row) in [
            (120, Some(60.), false, Some(32.), false),
            (64, Some(32.), true, Some(32.), false),
            (48, Some(24.), true, Some(20.), true),
            (8, None, true, None, true),
        ] {
            // The picture is one the decoder let through. Only its size is
            // made up, since the vault keeps no icon of 120 pixels.
            let icon = FaviconImage::decoded(picture.clone(), pixels, pixels);
            for (is_large, side, drawn, on_tile) in
                [(true, 60., large, on_large), (false, 32., row, on_row)]
            {
                let icon = icon.clone();
                let cx = probe::window(cx, move |window, _| {
                    window.set_rem_size(px(13.));
                    let tile = EntryTile::website(Some(icon.clone()), TileLetter::of("Shop"));
                    let tile = if is_large {
                        tile.large(EntryShape::default())
                    } else {
                        tile
                    };
                    div().flex().child(tile).into_any_element()
                });
                let name = format!("{pixels} pixels, large: {is_large}");
                let place = cx.debug_bounds("fp-entry-tile").expect("the tile");
                assert_eq!(place.size.width, px(side), "{name}");
                let shown = cx.debug_bounds("fp-entry-tile-icon");
                assert_eq!(shown.map(|icon| icon.size.width), drawn.map(px), "{name}");
                if let Some(shown) = shown {
                    assert_eq!(shown.center(), place.center(), "{name}");
                }
                let edges = cx.update(|window, _| {
                    let quads = window.painted_quads();
                    let edged = |quad: &&gpui::Quad| !quad.border_color.is_transparent();
                    quads.iter().filter(edged).count()
                });
                assert_eq!(edges > 0, on_tile, "{name}: the edge of the tile");
                let letter = cx.debug_bounds("fp-entry-tile-letters");
                assert_eq!(letter.is_some(), drawn.is_none(), "{name}: the letter");
            }
        }
    }

    /// The first letter somebody sees in the name, or a digit, as a capital.
    #[test]
    fn a_website_has_the_letter_of_its_name() {
        for (name, letter) in [
            ("Buchladen", Some("B")),
            ("filmkiste", Some("F")),
            ("  (alt) shop", Some("A")),
            ("1und1", Some("1")),
            ("\u{fc}bersicht", Some("\u{dc}")),
            // As macOS writes a file name: the letter and its dots apart.
            ("u\u{308}bersicht", Some("U\u{308}")),
            ("\u{df}eta", Some("\u{df}")),
            ("\u{43f}\u{43e}\u{447}\u{442}\u{430}", Some("\u{41f}")),
            ("\u{1f3ac} Kino", Some("K")),
            ("\u{1f3ac}", None),
            ("...", None),
            ("", None),
        ] {
            let found = TileLetter::of(name);
            assert_eq!(found.as_ref().map(TileLetter::as_str), letter, "{name}");
        }
    }

    /// Without an icon a website shows its letter, and the globe where its
    /// name has none and in a row of one line, which has no tile for it.
    #[gpui::test]
    fn a_website_without_an_icon_shows_its_letter(cx: &mut TestAppContext) {
        let lettered = |name: &'static str, bare: bool, cx: &mut TestAppContext| {
            let cx = probe::window(cx, move |_, _| {
                let tile = EntryTile::website(None, TileLetter::of(name));
                let tile = if bare { tile.bare() } else { tile };
                div().flex().child(tile).into_any_element()
            });
            let tile = cx.debug_bounds("fp-entry-tile").expect("the tile");
            cx.debug_bounds("fp-entry-tile-letters").map(|letter| {
                let off = letter.center() - tile.center();
                assert!(off.x.abs() < px(1.) && off.y.abs() < px(1.), "{off:?}");
            })
        };
        assert!(lettered("Buchladen", false, cx).is_some());
        assert!(lettered("Buchladen", true, cx).is_none());
        assert!(lettered("\u{1f3ac}", false, cx).is_none());
    }

    /// 60 in the wide entry and smaller in the narrow one, and the letters of
    /// a system stay inside their tile in each.
    #[gpui::test]
    fn the_letters_fit_their_tile(cx: &mut TestAppContext) {
        let shapes = [EntryStep::Full, EntryStep::Narrow, EntryStep::Stacked].map(EntryShape::of);
        for shape in shapes {
            let cx = probe::window(cx, move |_, _| {
                div()
                    .flex()
                    .child(EntryTile::monogram(&sid()).large(shape))
                    .into_any_element()
            });
            let unit = cx.update(|window, _| u(1.).to_pixels(window.rem_size()));
            let tile = cx.debug_bounds("fp-entry-tile").expect("the tile");
            let letters = cx
                .debug_bounds("fp-entry-tile-letters")
                .expect("the letters");
            assert!((tile.size.width - unit * shape.tile().0).abs() < px(1.));
            assert!(letters.left() > tile.left() && letters.right() < tile.right());
        }
        assert_eq!(EntryShape::default().tile().0, 60.);
    }
}
