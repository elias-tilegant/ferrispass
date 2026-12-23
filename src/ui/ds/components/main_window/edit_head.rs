//! The head of the editor: the tile, the name in its field, and the kind and
//! the place under it.
//!
//! Everything stands where the head of the reading view has it.

use gpui::{
    App, IntoElement, ParentElement as _, RenderOnce, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::EntryShape;
use super::edit_kinds::KindWords;
use super::edit_place::PlaceWord;
use super::editor::{EditField, INSET, edit_line};
use super::tile::EntryTile;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;

/// The tile and the name of the entry, with its kind and its place.
#[derive(IntoElement)]
pub struct EditTitle {
    shape: EntryShape,
    tile: EntryTile,
    name: EditField,
    kind: Option<KindWords>,
    place: Option<PlaceWord>,
}

impl EditTitle {
    /// `name` is the field for the name. It gets the size the name has in the
    /// reading view.
    pub fn new(shape: EntryShape, tile: EntryTile, name: EditField) -> Self {
        Self {
            shape,
            tile,
            name: name.entry_name(shape),
            kind: None,
            place: None,
        }
    }

    pub fn kind(mut self, kind: KindWords) -> Self {
        self.kind = Some(kind);
        self
    }

    pub fn place(mut self, place: PlaceWord) -> Self {
        self.place = Some(place);
        self
    }
}

impl RenderOnce for EditTitle {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let shape = self.shape;
        // The field is a little higher than its text, which stays on its line.
        let up = if shape.narrow() { -9. } else { -8. };
        let name = div()
            .flex()
            .mt(u(up))
            .when(!shape.stacked(), |this| this.ml(px(-INSET)))
            .child(self.name);
        let texts = div()
            .flex_1()
            .min_w(px(0.))
            .child(name)
            .children(self.kind.map(|kind| div().pt(u(7.)).child(kind)))
            .children(
                self.place
                    .map(|place| div().pt(u(dimension::SPACE_4)).child(place)),
            );
        let tile = self.tile.large(shape);
        if shape.stacked() {
            // As in the reading view, the tile stands beside the texts.
            return div().flex().w_full().gap(u(14.)).child(tile).child(texts);
        }
        edit_line(shape, Some(div().child(tile)), 0., texts, cx)
    }
}
