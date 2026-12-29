//! One of the two things worth trying: its name, a sentence and the way there,
//! and under them a piece of the app on its own ground.

use gpui::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::super::main_window::axis::{Hairline, line};
use super::super::main_window::nodes::spoken;
use super::super::main_window::{EntryShape, QuietVerb, VerbTone};
use super::super::settings::InView;
use super::head::sentence;
use super::picture::Picture;
use super::row::with_verb;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The room over the name and under the picture, in points. There is more of
/// it than around a line: these two are what somebody comes for.
const OVER: f32 = 18.;
const UNDER: f32 = 26.;

#[derive(IntoElement)]
pub struct BigThing {
    id: ElementId,
    shape: EntryShape,
    name: SharedString,
    text: SharedString,
    verb: Option<QuietVerb>,
    picture: Option<Picture>,
    page: ScrollHandle,
}

impl BigThing {
    /// `page` comes along when Tab goes to its verb.
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        name: impl Into<SharedString>,
        text: impl Into<SharedString>,
        page: &ScrollHandle,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            name: name.into(),
            text: text.into(),
            verb: None,
            picture: None,
            page: page.clone(),
        }
    }

    pub fn verb(mut self, verb: QuietVerb) -> Self {
        self.verb = Some(verb.tone(VerbTone::Primary));
        self
    }

    pub fn picture(mut self, picture: Option<Picture>) -> Self {
        self.picture = picture;
        self
    }
}

impl RenderOnce for BigThing {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let id = self.id;
        let name = spoken(
            div()
                .id((id.clone(), "name"))
                .debug_selector(|| "fp-thing-name".into())
                .role(Role::Heading)
                .aria_level(2)
                .aria_label(self.name.clone()),
        )
        .text_style(TextStyle::Title2)
        .child(self.name);
        let words = div().child(name).child(
            sentence((id.clone(), "text"), self.text)
                .debug_selector(|| "fp-thing-text".into())
                .pt(u(3.))
                .text_color(colors.text_secondary.hsla),
        );
        let height = TextStyle::Title2.line_height();
        let value = div()
            .pt(u(OVER))
            .pb(u(UNDER))
            .child(with_verb(self.shape, words, height, self.verb))
            .children(
                self.picture
                    .map(|picture| div().pt(u(dimension::SPACE_16)).child(picture)),
            );
        let thing = div().debug_selector(|| "fp-thing".into()).child(line(
            self.shape,
            None,
            0.,
            value,
            Hairline::Above,
            cx,
        ));
        InView::new((id, "view"), &self.page, thing)
    }
}
