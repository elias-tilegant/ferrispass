//! The type tile: what an entry is, on a small square at the start of a row
//! and in the head of an entry's details.
//!
//! A tile shows one of three faces:
//!
//! - The glyph of a kind, through [`Tile::new`]: remote access, server and
//!   note, and an SAP system whose id is not known.
//! - The three letters of an SAP system, through [`Tile::monogram`]. They
//!   come from a [`Sid`], which only a recognized system id becomes, never
//!   from a title.
//! - The icon a web login has in the vault, through [`Tile::website`], or the
//!   globe without one. The icon is somebody's picture, not proof of a site:
//!   it stands next to the title and never in its place.
//!
//! A production system wears the ochre of the production chip with an ochre
//! edge ([`Tile::production`]), also in the selected row. The color never
//! carries it alone: the row has the chip and the word in its name.
//!
//! A row of one line has no room for the square and shows the bare glyph of
//! the kind, or the icon ([`Tile::bare`]).
//!
//! In a row the tile writes no node: it has no id and no role, and the
//! row's name starts with the kind, so VoiceOver hears it there. On its own
//! it is an image with the name of the kind, through [`Tile::standalone`].

use gpui::{
    AnyElement, App, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Role, SharedString, Styled as _, Window, div, px,
};
use gpui_component::Icon;

use super::{CustomIcon, Standalone};
use crate::app::kinds::Sid;
use crate::domain::FaviconImage;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::{ColorSet, dimension};
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The size of a glyph and of an icon on the tile, in points.
const GLYPH: f32 = 16.;

/// What a tile shows of its entry.
enum Face {
    Glyph(Box<Icon>),
    Monogram(SharedString),
    Website(FaviconImage),
}

/// An entry's kind on a square of 32 points with a radius of 8.
#[derive(IntoElement)]
pub struct Tile {
    face: Face,
    production: bool,
    selected: bool,
    bare: bool,
}

/// The surface, the edge and the glyph or the letters of a tile.
struct Look {
    surface: Hsla,
    edge: Hsla,
    ink: Hsla,
}

impl Tile {
    /// The glyph of a kind. A tile for a row, which writes no node.
    pub fn new(icon: impl Into<Icon>) -> Self {
        Self::of(Face::Glyph(Box::new(icon.into())))
    }

    /// The id of an SAP system, such as "NHP".
    pub fn monogram(sid: &Sid) -> Self {
        Self::of(Face::Monogram(sid.as_str().to_string().into()))
    }

    /// A web login: its own icon from the vault, or the globe.
    pub fn website(icon: Option<FaviconImage>) -> Self {
        match icon {
            Some(icon) => Self::of(Face::Website(icon)),
            None => Self::new(FpIcon::TypeWeb),
        }
    }

    fn of(face: Face) -> Self {
        Self {
            face,
            production: false,
            selected: false,
            bare: false,
        }
    }

    /// Whether the entry is a production system, which takes the ochre of
    /// the production chip.
    pub fn production(mut self, production: bool) -> Self {
        self.production = production;
        self
    }

    /// The tile of a selected row. The row sets it.
    pub(in crate::ui::ds) fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// The glyph without its square, for a row of one line. The letters of a
    /// system need the square, so a system shows the glyph of its kind. The
    /// row sets it.
    pub(in crate::ui::ds) fn bare(mut self, bare: bool) -> Self {
        self.bare = bare;
        self
    }

    /// The tile on its own, such as in the head of an entry's details: an
    /// image named after the kind, `name`, from a text key such as
    /// `tr!("glossary.type.sap_system")`. Panics on an empty name.
    pub fn standalone(self, id: impl Into<ElementId>, name: impl Into<SharedString>) -> Standalone {
        Standalone::new(id.into(), Role::Image, name.into(), self.into_any_element())
    }

    fn look(&self, colors: &ColorSet) -> Look {
        if self.production {
            return Look {
                surface: colors.tile_prd_bg.hsla,
                edge: colors.tile_prd_border.hsla,
                ink: colors.tile_prd_text.hsla,
            };
        }
        let (surface, ink) = match &self.face {
            Face::Monogram(_) if !self.bare => (colors.tile_sid_bg, colors.tile_sid_text),
            Face::Website(_) => (colors.tile_icon_bg, colors.tile_glyph),
            _ if self.selected => (colors.tile_selected_bg, colors.tile_selected_glyph),
            _ => (colors.tile_bg, colors.tile_glyph),
        };
        Look {
            surface: surface.hsla,
            edge: colors.tile_border.hsla,
            ink: ink.hsla,
        }
    }
}

impl RenderOnce for Tile {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // An icon too small to be drawn leaves the globe, on the globe's tile.
        if let Face::Website(icon) = &self.face
            && icon
                .fitted(u(GLYPH).to_pixels(window.rem_size()), window.scale_factor())
                .is_none()
        {
            self.face = Face::Glyph(Box::new(FpIcon::TypeWeb.into()));
        }
        let look = self.look(cx.ds().colors);
        let glyph = |icon: Icon| icon.size(u(GLYPH)).text_color(look.ink);
        let face: AnyElement = match self.face {
            Face::Glyph(icon) => glyph(*icon).into_any_element(),
            Face::Monogram(_) if self.bare => glyph(FpIcon::TypeSap.into()).into_any_element(),
            Face::Monogram(letters) => monogram(letters, look.ink).into_any_element(),
            Face::Website(icon) => {
                CustomIcon::new(icon, u(GLYPH), glyph(FpIcon::TypeWeb.into())).into_any_element()
            }
        };
        let tile = div()
            .debug_selector(|| "fp-tile".into())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .child(face);
        if self.bare {
            tile.size(u(GLYPH))
        } else {
            tile.size(u(dimension::HEIGHT_TILE))
                .rounded(px(dimension::RADIUS_MD))
                .border_1()
                .border_color(look.edge)
                .bg(look.surface)
        }
    }
}

fn monogram(letters: SharedString, ink: Hsla) -> Div {
    div()
        .debug_selector(|| "fp-tile-monogram".into())
        .flex_none()
        .whitespace_nowrap()
        .text_style(TextStyle::Monogram)
        .text_color(ink)
        .child(letters)
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, px};
    use gpui_component::IconName;

    use super::super::probe;
    use super::*;
    use crate::custom_icon::{decode, tests::png};
    use crate::ui::ds::tokens::LIGHT;

    fn name(text: &'static str) -> SharedString {
        SharedString::new_static(text)
    }

    fn nhp() -> Tile {
        Tile::monogram(&Sid::parse("NHP").expect("a system id"))
    }

    fn with_icon() -> Tile {
        Tile::website(decode(&png(64, 64)))
    }

    /// An icon that is never drawn at the size of a tile.
    fn too_small() -> Tile {
        Tile::website(decode(&png(64, 8)))
    }

    type Build = fn() -> Tile;

    /// Every face, by name.
    const FACES: [(&str, Build); 4] = [
        ("glyph", || Tile::new(FpIcon::TypeRemote)),
        ("monogram", nhp),
        ("website", || Tile::website(None)),
        ("own icon", with_icon),
    ];

    /// In a row the tile has no id and no role, so it writes no node: the
    /// row's name carries the kind. This reads the element the tile renders
    /// to; what it draws inside it is read in this file by a test in
    /// `row.rs`. It is 32 by 32 points at text size 13, 16 without its square,
    /// and grows with the text size.
    #[gpui::test]
    fn a_tile_in_a_row_writes_no_node(cx: &mut TestAppContext) {
        for (face, build) in FACES {
            let (role, id) = probe::in_frame(cx, move |window, cx| {
                let role = probe::node(RenderOnce::render(build(), window, cx)).0;
                let id = probe::element_id(RenderOnce::render(build(), window, cx));
                (role, id)
            });
            assert_eq!(role, None, "{face}: no role");
            assert_eq!(id, None, "{face}: no id");

            for (bare, points) in [(false, 32.), (true, 16.)] {
                let cx = probe::window(cx, move |_, _| build().bare(bare).into_any_element());
                let bounds = cx.debug_bounds("fp-tile").expect("the tile");
                // Layout snaps to device pixels, so each side is within one
                // of its points.
                let side = cx.update(|window, _| u(points).to_pixels(window.rem_size()));
                for length in [bounds.size.width, bounds.size.height] {
                    assert!(
                        (length - side).abs() <= px(1.),
                        "{face}: {length:?}, not {side:?}"
                    );
                }
            }
        }
    }

    /// Three letters need the square. The icon of a web login is drawn with
    /// it and without.
    #[gpui::test]
    fn a_tile_shows_the_letters_or_the_icon_it_was_given(cx: &mut TestAppContext) {
        for (build, bare, letters, icon) in [
            (nhp as Build, false, true, false),
            (nhp, true, false, false),
            (with_icon, false, false, true),
            (with_icon, true, false, true),
            (|| Tile::website(None), false, false, false),
            (too_small, false, false, false),
        ] {
            let cx = probe::window(cx, move |_, _| build().bare(bare).into_any_element());
            assert_eq!(cx.debug_bounds("fp-tile-monogram").is_some(), letters);
            assert_eq!(cx.debug_bounds("fp-custom-icon").is_some(), icon);
        }
    }

    /// A production system is ochre whatever its face, also while its row is
    /// selected; nothing else is.
    #[test]
    fn only_a_production_system_is_ochre() {
        let colors = &LIGHT;
        for (face, build) in FACES {
            for selected in [false, true] {
                let ochre = build().selected(selected).production(true).look(colors);
                assert_eq!(ochre.surface, colors.tile_prd_bg.hsla, "{face}");
                assert_eq!(ochre.ink, colors.tile_prd_text.hsla, "{face}");
                assert_eq!(ochre.edge, colors.tile_prd_border.hsla, "{face}");
                let plain = build().selected(selected).look(colors);
                assert_ne!(plain.surface, colors.tile_prd_bg.hsla, "{face}");
                assert_ne!(plain.ink, colors.tile_prd_text.hsla, "{face}");
                assert_eq!(plain.edge, colors.tile_border.hsla, "{face}");
            }
        }
    }

    /// On its own, as in the head of an entry's details, the tile is an
    /// image named after the kind, with an id, so that it reaches the tree.
    #[gpui::test]
    fn a_standalone_tile_is_an_image_with_its_name(cx: &mut TestAppContext) {
        let ((role, node), id) = probe::in_frame(cx, |window, cx| {
            let tile = || nhp().standalone("kind", name("SAP system"));
            let node = probe::node(RenderOnce::render(tile(), window, cx));
            (
                node,
                probe::element_id(RenderOnce::render(tile(), window, cx)),
            )
        });
        assert_eq!(role, Some(Role::Image));
        assert_eq!(node.label(), Some("SAP system"));
        assert_eq!(id, Some(ElementId::from("kind")));

        let cx = probe::window(cx, |_, _| {
            nhp()
                .standalone("kind", name("SAP system"))
                .into_any_element()
        });
        assert!(cx.debug_bounds("fp-tile").is_some(), "it draws the tile");
    }

    #[test]
    #[should_panic(expected = "a component on its own needs a name")]
    fn a_standalone_tile_needs_a_name_in_every_build() {
        let _ = Tile::new(IconName::Globe).standalone("kind", SharedString::default());
    }
}
