//! What there is to pick from under a field of the editor: the role of a
//! system, what connects to a server, the apps for remote access.
//!
//! A [`SelectField`](super::SelectField) takes nothing but one of them. In an
//! [`EditField`](super::EditField) they are only offered, behind a chevron:
//! somebody can type another one.
//!
//! What can be done with a field, such as another name for it, has the same
//! list, behind three dots.

use std::rc::Rc;

use gpui::{App, Div, ElementId, FocusHandle, SharedString, Window};

use super::control::Tool;
use super::drop_list::{DropList, DropRow, Hands, HangRoom, Hangs, Sign, Speaks, Typed, hang};
use crate::tr;
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::TextStyle;

/// Below the field, in points.
const BELOW: f32 = super::editor::FIELD + dimension::SPACE_6;

/// The width of a list under a field that takes the room there is, in points.
const WIDE: f32 = 240.;

/// The width of a menu, in points.
const MENU: f32 = 180.;

type OpenHandler = Rc<dyn Fn(Option<usize>, &mut Window, &mut App)>;

/// The choices of a field and the list with them.
#[derive(Default)]
pub struct Picks {
    choices: Vec<(Sign, SharedString)>,
    /// What VoiceOver reads for the three dots of a menu.
    menu: Option<SharedString>,
    chosen: Option<usize>,
    open: Option<usize>,
    room: Option<HangRoom>,
    focus: Option<FocusHandle>,
    list_focus: Option<FocusHandle>,
    on_open: Option<OpenHandler>,
    hands: Hands,
}

impl Picks {
    pub fn new(
        choices: impl IntoIterator<Item = impl Into<SharedString>>,
        chosen: Option<usize>,
    ) -> Self {
        Self {
            choices: choices
                .into_iter()
                .map(|words| (Sign::Check, words.into()))
                .collect(),
            chosen,
            ..Self::default()
        }
    }

    /// What can be done with the field. `name` says what is in the menu.
    pub fn menu(
        name: impl Into<SharedString>,
        rows: impl IntoIterator<Item = (FpIcon, SharedString)>,
    ) -> Self {
        Self {
            choices: rows
                .into_iter()
                .map(|(icon, words)| (Sign::Glyph(icon), words))
                .collect(),
            menu: Some(name.into()),
            ..Self::default()
        }
    }

    /// The row the mark is on, while the list is open.
    pub fn open(mut self, at: Option<usize>) -> Self {
        self.open = at;
        self
    }

    /// See [`HangRoom`].
    pub fn hangs_in(mut self, room: &HangRoom) -> Self {
        self.room = Some(room.clone());
        self
    }

    /// The focus handles of what opens the list, which gets the focus back
    /// when it closes, and of the list, which gets it when it opens.
    pub fn focus(mut self, opener: FocusHandle, list: FocusHandle) -> Self {
        (self.focus, self.list_focus) = (Some(opener), Some(list));
        self
    }

    /// Runs when the list is to open, with the row its mark starts on, and
    /// with nothing when it is to close.
    pub fn on_open(
        mut self,
        handler: impl Fn(Option<usize>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open = Some(Rc::new(handler));
        self
    }

    /// Runs when the mark goes to another row.
    pub fn on_move(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.hands.on_move = Some(Rc::new(handler));
        self
    }

    /// Runs with the place of the choice that is taken.
    pub fn on_pick(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.hands.on_pick = Some(Rc::new(handler));
        self
    }

    pub(super) fn is_menu(&self) -> bool {
        self.menu.is_some()
    }

    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub(super) fn opener_focus(&self) -> Option<FocusHandle> {
        self.focus.clone()
    }

    /// Opens the list, or closes it.
    pub(super) fn toggles(&self) -> impl Fn(&mut Window, &mut App) + 'static {
        let handler = self.on_open.clone();
        let to = (!self.is_open()).then(|| self.chosen.unwrap_or(0));
        move |window, cx| {
            if let Some(handler) = &handler {
                handler(to, window, cx);
            }
        }
    }

    /// The chevron at the end of the field `id`, whose own value is typed, or
    /// the three dots.
    pub(super) fn chevron(&self, id: &ElementId, name: &str) -> Tool {
        let toggles = self.toggles();
        let (icon, says) = match &self.menu {
            Some(says) => (FpIcon::More, says.clone()),
            None => (
                FpIcon::ChevronDown,
                tr!("main.edit.suggestions", field = name),
            ),
        };
        // While the list is open a press of the mouse closes it and gets no
        // further. One of VoiceOver comes here.
        let tool = Tool::new((id.clone(), "picks"), icon, says)
            .expanded(self.is_open())
            .on_click(move |_, window, cx| toggles(window, cx));
        match self.opener_focus() {
            Some(focus) => tool.focus_handle(focus),
            None => tool,
        }
    }

    /// The list under the field `id`, which is `width` points wide. A menu
    /// hangs at the end of the field, where its dots are.
    pub(super) fn list(
        self,
        id: &ElementId,
        name: SharedString,
        width: Option<f32>,
        below: Option<f32>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Div> {
        let at = self.open?;
        let is_menu = self.menu.is_some();
        let rows = self.choices.into_iter().enumerate().map(|(row, choice)| {
            let (sign, words) = choice;
            let row_of_it = DropRow::new(sign, words);
            if is_menu {
                row_of_it
            } else {
                row_of_it.chosen(Some(row) == self.chosen)
            }
        });
        let mut hands = self.hands;
        if let Some(handler) = self.on_open {
            hands.on_close = Some(Rc::new(move |window, cx| handler(None, window, cx)));
        }
        let list = DropList {
            id: (id.clone(), "list").into(),
            name,
            width: if is_menu { MENU } else { width.unwrap_or(WIDE) },
            style: TextStyle::Body,
            rows: rows.collect(),
            at,
            typed: Typed::Letters,
            speaks: Speaks::Menu,
            focus: self.list_focus,
            hands,
            room: self.room.clone(),
        };
        let list = list.build(window, cx);
        // The box it hangs in starts inside the edge of the field, unless it
        // is the whole field.
        let hangs = match (is_menu, below) {
            (true, Some(_)) => Hangs::Right(0.),
            (true, None) => Hangs::Right(1.),
            (false, _) => Hangs::Left(1.),
        };
        let below = below.unwrap_or(BELOW);
        Some(hang(list, hangs, below, self.room.as_ref()))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::{
        IntoElement as _, Modifiers, ParentElement as _, Styled as _, TestAppContext, div, px,
    };

    use super::*;
    use crate::ui::ds::components::main_window::{
        EditField, EntryShape, PasswordField, SelectField,
    };
    use crate::ui::ds::components::probe;
    use gpui_component::input::InputState;

    type Told = Rc<RefCell<Vec<String>>>;

    fn picks(told: &Told, open: Option<usize>) -> Picks {
        let tell = |what: &'static str| {
            let told = told.clone();
            move |at: String| told.borrow_mut().push(format!("{what} {at}"))
        };
        let (opens, moves, takes) = (tell("open"), tell("move"), tell("pick"));
        Picks::new(["SSH", "RDP", "VNC"], Some(1))
            .open(open)
            .on_open(move |at, _, _| opens(format!("{at:?}")))
            .on_move(move |at, _, _| moves(at.to_string()))
            .on_pick(move |at, _, _| takes(at.to_string()))
    }

    /// The whole field opens the list, with the mark on what is chosen, and a
    /// press on it while the list is open closes that.
    #[gpui::test]
    fn a_pick_opens_and_closes_with_the_same_press(cx: &mut TestAppContext) {
        for (open, says) in [(None, "open Some(1)"), (Some(0), "open None")] {
            let told = Told::default();
            let heard = told.clone();
            let cx = probe::window(cx, move |_, _| {
                let field = SelectField::new("way", "Connect with", "RDP")
                    .width(120.)
                    .picks(picks(&heard, open));
                div().w(px(400.)).child(field).into_any_element()
            });
            let field = cx.debug_bounds("fp-edit-field").expect("the field");
            cx.simulate_click(field.center(), Modifiers::default());
            assert_eq!(*told.borrow(), [says]);
            assert_eq!(cx.debug_bounds("fp-drop-list").is_some(), open.is_some());
        }
    }

    /// A menu ends where its field does, and nothing in it is chosen.
    #[gpui::test]
    fn a_menu_hangs_under_its_dots(cx: &mut TestAppContext) {
        for hidden in [false, true] {
            let told = Told::default();
            let heard = told.clone();
            let cx = probe::window(cx, move |window, cx| {
                let state = window.use_keyed_state("state", cx, InputState::new);
                let tell = heard.clone();
                let rows = [
                    (FpIcon::Tag, "Rename".into()),
                    (FpIcon::EyeOff, "Hide".into()),
                ];
                let menu = Picks::menu("Rename, hide", rows)
                    .open(Some(0))
                    .on_pick(move |at, _, _| tell.borrow_mut().push(at.to_string()));
                let field = if hidden {
                    PasswordField::new("own", "Own", EntryShape::default())
                        .menu(menu)
                        .into_any_element()
                } else {
                    let field = EditField::new("own", "Own", &state);
                    field.picks(menu).into_any_element()
                };
                div().w(px(400.)).child(field).into_any_element()
            });
            let field = if hidden {
                "fp-edit-password"
            } else {
                "fp-edit-field"
            };
            let field = cx.debug_bounds(field).expect("the field");
            let list = cx.debug_bounds("fp-drop-list").expect("the list");
            assert_eq!(list.right(), field.right(), "hidden: {hidden}");
            assert!(list.top() > field.bottom(), "{list:?} under {field:?}");
            let row = cx.debug_bounds("fp-drop-row-1").expect("a row");
            cx.simulate_click(row.center(), Modifiers::default());
            assert_eq!(*told.borrow(), ["1"]);
        }
    }

    /// In a field somebody types in only the chevron opens the list. The list
    /// is as wide as the field and right under it.
    #[gpui::test]
    fn a_typed_field_offers_its_choices(cx: &mut TestAppContext) {
        let told = Told::default();
        let heard = told.clone();
        let cx = probe::window(cx, move |window, cx| {
            let state = window.use_keyed_state("state", cx, InputState::new);
            let field = EditField::new("app", "App", &state)
                .width(170.)
                .picks(picks(&heard, Some(2)));
            div().w(px(400.)).child(field).into_any_element()
        });
        let field = cx.debug_bounds("fp-edit-field").expect("the field");
        let list = cx.debug_bounds("fp-drop-list").expect("the list");
        assert_eq!(list.left(), field.left());
        let less = field.size.width - list.size.width;
        assert!(less >= px(0.) && less <= px(1.), "{list:?} under {field:?}");
        assert!(list.top() > field.bottom(), "{list:?} under {field:?}");
        let row = cx.debug_bounds("fp-drop-row-0").expect("a row");
        cx.simulate_click(row.center(), Modifiers::default());
        assert_eq!(told.borrow().last().map(String::as_str), Some("pick 0"));
    }
}
