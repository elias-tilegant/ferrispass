//! A line of text that VoiceOver reads out by itself.
//!
//! On a Mac the roles alert and status do not do that: AccessKit makes a
//! group of either. What it reads out is the value of a node that is live,
//! once when the node comes up and again whenever the value is another one.
//! So such a line is a text with a value, like every other text, and live.
//! GPUI has no word for live on a `div`, so [`Announced`] writes it.

use gpui::{
    App, Bounds, Div, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Role, SharedString, Stateful, StatefulInteractiveElement as _, Window,
    accesskit::{self, Live},
};

/// `line` as one that VoiceOver reads out by itself, in the words of `says`.
/// They must not count down, or it reads them again each second. A polite
/// line waits until VoiceOver is done with what it says; an assertive one,
/// for what went wrong, does not.
///
/// The words on the screen are children of `line`, which it already has.
pub(super) fn announced(
    line: Stateful<Div>,
    says: impl Into<SharedString>,
    live: Live,
) -> Announced {
    let line = Announced {
        line: line.role(Role::Label).aria_value(says),
        live,
    };
    #[cfg(test)]
    note(&line);
    line
}

#[cfg(test)]
thread_local! {
    static HEARD: std::cell::RefCell<Vec<(String, Live)>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn note(line: &Announced) {
    let (_, node) = super::probe::node_of(line);
    let said = node.value().unwrap_or_default().to_string();
    let live = node.live().expect("a live node");
    HEARD.with_borrow_mut(|heard| heard.push((said, live)));
}

/// The lines made to be read out since the last call, and how soon each is.
#[cfg(test)]
pub(crate) fn heard() -> Vec<(String, Live)> {
    HEARD.take()
}

/// The same for one frame with what `build` makes.
#[cfg(test)]
pub(super) fn heard_in_a_frame(
    cx: &mut gpui::TestAppContext,
    build: impl Fn(&mut Window, &mut App) -> gpui::AnyElement + 'static,
) -> Vec<(String, Live)> {
    let cx = super::probe::window(cx, build);
    heard();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    heard()
}

/// A line whose node is live; [`announced`] makes it.
pub struct Announced {
    line: Stateful<Div>,
    live: Live,
}

#[cfg(test)]
impl Announced {
    pub(super) fn line(&mut self) -> &mut Stateful<Div> {
        &mut self.line
    }
}

impl IntoElement for Announced {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Announced {
    type RequestLayoutState = <Stateful<Div> as Element>::RequestLayoutState;
    type PrepaintState = <Stateful<Div> as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        Element::id(&self.line)
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.line.source_location()
    }

    fn a11y_role(&self) -> Option<Role> {
        self.line.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        self.line.write_a11y_info(node);
        node.set_live(self.live);
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.line.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.line
            .prepaint(id, inspector_id, bounds, layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.line
            .paint(id, inspector_id, bounds, layout, prepaint, window, cx);
    }
}
