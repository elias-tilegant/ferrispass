//! The frame around the rows of the list: one stop for Tab, one list box for
//! VoiceOver, the head that sticks and the fade at the lower edge.
//!
//! What stands in it is the caller's: a few rows as they are, or the Kit's
//! virtual list for a vault of thousands, which scrolls by itself. The keys
//! that move the selection belong to the window.

use gpui::{
    AnyElement, App, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use super::fold::{fold, more_below};
use super::list_head::{GROUP_HEAD, GroupHead};
use super::nodes::spoken;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;

/// Whether more follows below what a list shows.
type More = Box<dyn Fn() -> bool>;

/// The rows of the list.
#[derive(IntoElement)]
pub struct EntryList {
    id: ElementId,
    name: SharedString,
    focus: FocusHandle,
    scroll: Option<ScrollHandle>,
    more: Option<More>,
    sticky: Option<GroupHead>,
    children: Vec<AnyElement>,
}

impl EntryList {
    /// `name` is what VoiceOver reads for the list, such as "Entries". Panics
    /// on an empty name, in every build.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        focus: FocusHandle,
    ) -> Self {
        let name = name.into();
        assert!(!name.is_empty(), "a list needs a name");
        Self {
            id: id.into(),
            name,
            focus,
            scroll: None,
            more: None,
            sticky: None,
            children: Vec::new(),
        }
    }

    /// The list scrolls what stands in it.
    pub fn scroll(mut self, scroll: &ScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self
    }

    /// What stands in the list scrolls by itself, and `more` says whether
    /// something follows below.
    pub fn more(mut self, more: impl Fn() -> bool + 'static) -> Self {
        self.more = Some(Box::new(more));
        self
    }

    /// The head of the group under the upper edge, once its own head has
    /// scrolled away.
    pub fn sticky(mut self, head: Option<GroupHead>) -> Self {
        self.sticky = head.map(GroupHead::sticks);
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = AnyElement>) -> Self {
        self.children.extend(children);
        self
    }
}

impl RenderOnce for EntryList {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let surface = cx.ds().colors.bg_window.hsla;
        let more = self.more.or_else(|| {
            let scroll = self.scroll.clone()?;
            Some(Box::new(move || more_below(&scroll)) as More)
        });
        let list = spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-entry-list".into())
                .role(Role::ListBox)
                .aria_label(self.name)
                .track_focus(&self.focus.tab_stop(true)),
        )
        .size_full()
        .px(px(dimension::SPACE_8))
        .when_some(self.scroll, |this, scroll| {
            this.overflow_y_scroll().track_scroll(&scroll)
        })
        .children(self.children);
        div()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .child(list)
            // Cut off at the top of the rows, where the next head pushes it.
            .children(self.sticky.map(|head| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(u(GROUP_HEAD.0))
                    .overflow_hidden()
                    .child(head)
            }))
            .children(more.map(|more| fold(surface, more)))
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::super::super::probe;
    use super::super::nodes::heard;
    use super::*;

    /// The list is one stop for Tab and a list box with a name.
    #[gpui::test]
    fn the_list_is_one_stop(cx: &mut TestAppContext) {
        let focus = cx.update(|cx| cx.focus_handle());
        let handle = focus.clone();
        let said = heard::of(cx, move |_, _| {
            EntryList::new("list", "Entries", handle.clone()).into_any_element()
        });
        assert_eq!(
            (said[0].role, said[0].name.as_str()),
            (Role::ListBox, "Entries")
        );

        let handle = focus.clone();
        let cx = probe::window(cx, move |_, _| {
            div()
                .flex()
                .size(px(200.))
                .child(EntryList::new("list", "Entries", handle.clone()))
                .into_any_element()
        });
        cx.update(|window, cx| window.focus_next(cx));
        assert!(cx.update(|window, _| focus.is_focused(window)));
    }
}
