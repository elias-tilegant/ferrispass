//! The list of the libraries. It has hundreds of rows, and GPUI draws those
//! that show.
//!
//! So the list has the keyboard, and none of its rows. A row that is scrolled
//! away is not there any more, and while something that is not there has the
//! keyboard, no key does anything. One row is the one Return is about. VoiceOver
//! hears of that one as if it had the keyboard.

use std::rc::Rc;

use gpui::{
    App, Div, ElementId, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, UniformListScrollHandle, Window, div, prelude::FluentBuilder as _, px,
    uniform_list,
};

use super::super::main_window::nodes::spoken;
use super::SIDE;
use super::row::{AboutRow, hairline};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::typography::u;

type Opens = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Where one of the rows stands, and whether the keys are for it.
pub(super) struct Listed {
    pub at: usize,
    pub count: usize,
    pub is_meant: bool,
    pub ringed: bool,
}

#[derive(IntoElement)]
pub struct LibraryList {
    id: ElementId,
    name: SharedString,
    count: usize,
    row: Rc<dyn Fn(usize) -> AboutRow>,
    scroll: UniformListScrollHandle,
    focus: Option<FocusHandle>,
    meant: usize,
    opens: Option<Opens>,
}

impl LibraryList {
    /// `row` makes the one with a number below `count`. Panics on an empty
    /// name, in every build.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        count: usize,
        row: impl Fn(usize) -> AboutRow + 'static,
        scroll: &UniformListScrollHandle,
    ) -> Self {
        let name = name.into();
        assert!(!name.is_empty(), "a list needs a name");
        Self {
            id: id.into(),
            name,
            count,
            row: Rc::new(row),
            scroll: scroll.clone(),
            focus: None,
            meant: 0,
            opens: None,
        }
    }

    /// With the keyboard on `focus`, Return and Space open the row `meant`.
    pub fn keys(
        mut self,
        focus: &FocusHandle,
        meant: usize,
        opens: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.focus = Some(focus.clone());
        self.meant = meant;
        self.opens = Some(Rc::new(opens));
        self
    }
}

impl RenderOnce for LibraryList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let line = cx.ds().colors.entry_line.hsla;
        let has_the_keys = (self.focus.as_ref()).is_some_and(|focus| focus.is_focused(window));
        let ringed = has_the_keys && window.last_input_was_keyboard();
        let (count, meant, make) = (self.count, self.meant, self.row);
        let rows = uniform_list((self.id.clone(), "rows"), count, move |shown, _, _| {
            let rows = shown.map(|at| {
                let row = make(at).listed(Listed {
                    at,
                    count,
                    is_meant: at == meant,
                    ringed: ringed && at == meant,
                });
                with_its_line(row, (at > 0).then(|| hairline(line)))
            });
            rows.collect()
        });
        spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-about-list".into())
                .role(Role::ListBox)
                .aria_label(self.name),
        )
        .size_full()
        .when_some(self.focus, |list, focus| {
            list.track_focus(&focus.tab_stop(true))
        })
        .when_some(self.opens, |list, opens| {
            list.on_key_down(move |press: &KeyDownEvent, window, cx| {
                let key = &press.keystroke;
                if matches!(key.key.as_str(), "enter" | "space") && !key.modifiers.modified() {
                    cx.stop_propagation();
                    // Held down since the page before, it is not for this one.
                    if !press.is_held {
                        opens(meant, window, cx);
                    }
                }
            })
        })
        .child(rows.size_full().track_scroll(&self.scroll))
    }
}

/// A row as high as the others, with the hairline over it. The line has room of
/// its own, also over the first row, which has none: so the focus ring lies
/// beside it and not under it.
fn with_its_line(row: AboutRow, line: Option<Div>) -> Div {
    div()
        .w_full()
        .px(u(SIDE))
        .child(div().h(px(1.)).children(line))
        .child(row)
}
