//! An entry on its way to another place: what a row gives to the place it is
//! dragged to, and the card that goes with the pointer.
//!
//! The card is the entry as the list shows it, the tile and the name, on a
//! surface of its own. It hangs below the pointer, so that the name of the
//! place under the pointer can be read. It shows once the pointer is clearly
//! on its way. GPUI takes a click that slipped by three pixels for the start
//! of a drag, and [`EntryRow`](super::EntryRow) makes a click of that again.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point, Render,
    SharedString, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use super::super::box_shadows;
use super::name::FadingName;
use super::tile::EntryTile;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// How far the pointer goes before a press is no click any more, in pixels.
/// The hand decides that and not the text size.
const SLIPS: f64 = 6.;

/// From the pointer to the corner of the card, in pixels.
const HANGS: (f32, f32) = (12., 14.);

/// The widest name on the card, in points.
const NAME: f32 = 200.;

/// An entry somebody takes somewhere.
#[derive(Clone)]
pub struct Carried {
    entry: SharedString,
    name: SharedString,
    tile: EntryTile,
    /// The pointer went further than a click slips.
    on_its_way: Rc<Cell<bool>>,
}

impl Carried {
    pub(super) fn new(entry: SharedString, name: SharedString, tile: EntryTile) -> Self {
        Self {
            entry,
            name,
            tile,
            on_its_way: Rc::default(),
        }
    }

    /// Which entry it is, as the row was told.
    pub fn entry(&self) -> &str {
        &self.entry
    }

    /// Whether it was taken anywhere. A press that only slipped was not, so
    /// no place takes what was not on its way.
    pub fn is_on_its_way(&self) -> bool {
        self.on_its_way.get()
    }
}

/// The card beside the pointer. GPUI lets go of it when the drag is over,
/// however it ended.
pub struct CarriedCard {
    carried: Carried,
    /// Where in the row the pointer took hold. GPUI puts the card where the
    /// row would be.
    grip: Point<Pixels>,
    began: Point<Pixels>,
}

impl CarriedCard {
    pub(super) fn new(carried: Carried, grip: Point<Pixels>, began: Point<Pixels>) -> Self {
        carried.on_its_way.set(false);
        Self {
            carried,
            grip,
            began,
        }
    }

    /// The button went down at `at`. GPUI tells of a drag once the pointer has
    /// moved, which in one quick move is the whole way.
    pub fn began_at(&mut self, at: Point<Pixels>, window: &Window) {
        self.began = at;
        self.goes_on(window);
    }

    /// The pointer has moved. It may be let go before the card is drawn.
    pub fn goes_on(&self, window: &Window) {
        if (window.mouse_position() - self.began).magnitude() > SLIPS {
            self.carried.on_its_way.set(true);
        }
    }
}

impl Render for CarriedCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.goes_on(window);
        let colors = cx.ds().colors;
        let surface = colors.bg_elevated.hsla;
        div()
            .pl(self.grip.x + px(HANGS.0))
            .pt(self.grip.y + px(HANGS.1))
            .flex()
            .when(self.carried.is_on_its_way(), |this| {
                this.child(
                    div()
                        .debug_selector(|| "fp-carried".into())
                        .flex()
                        .flex_none()
                        .items_center()
                        .h(u(dimension::SPACE_12 + 32.))
                        .pl(u(dimension::SPACE_6))
                        .pr(u(dimension::SPACE_12))
                        .gap(u(dimension::SPACE_12))
                        .rounded(px(dimension::RADIUS_LG))
                        .bg(surface)
                        .shadow(box_shadows(&colors.raised))
                        .text_style(TextStyle::RowTitle)
                        .text_color(colors.text_primary.hsla)
                        .child(self.carried.tile.clone())
                        .child(
                            div()
                                .flex()
                                .max_w(u(NAME))
                                .child(FadingName::new(self.carried.name.clone(), surface)),
                        ),
                )
            })
    }
}
