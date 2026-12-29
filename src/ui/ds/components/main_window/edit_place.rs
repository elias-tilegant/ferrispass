//! Where an entry belongs, as the editor says it under the kind: the vault and
//! the folder in one word that opens a list.
//!
//! Up to eight folders stand in a plain list. More of them make a tree with a
//! line to search in, [`PlaceList::searches`]: the keyboard is in the search
//! then, and the arrow keys go through the rows from there. What the search
//! found says where it is, since "Test systems" may be in many folders.
//!
//! The caller gives the rows of the moment and keeps the text of the search.

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, ClickEvent, Div, ElementId, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Pixels, RenderOnce, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, accesskit::Live, canvas, div, fill,
    linear_color_stop, linear_gradient, prelude::FluentBuilder as _, px,
};
use gpui_component::FocusableExt as _;
use gpui_component::input::{Enter, Escape, Input, InputState, MoveDown, MoveUp};

use super::super::{InputKeys as _, OneLine};
use super::EntryShape;
use super::drop_list::{
    Act, DROP_ROW, DropList, DropRow, End, Hands, HangRoom, Hangs, Sign, Speaks, Typed, hang,
    in_view, only_closes, own_presses, parting, raised, row, rows,
};
use super::edit_head::BESIDE_TILE;
use super::edit_words::Word;
use super::editor::Change;
use super::fold::more_below;
use super::mark::VaultMark;
use super::name::fade_down;
use super::nodes::{announced, spoken};
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The width of the tree, in points. The plain list is as wide as its widest
/// row, from `LIST` up to that. A stacked entry is narrower than the tree, and
/// both lists take all of its column.
const LIST: f32 = 260.;
const TREE: f32 = 340.;

/// How many rows of a tree show at once.
const TREE_ROWS: f32 = 10.;

/// The height of the fades over and under the rows of a tree, in points.
const FADE: f32 = 20.;

/// How far below the line of the place a list hangs, in points.
const BELOW: f32 = 22.;

/// The keys that make a folder while the list is open. The binding lives with
/// the window.
const NEW_FOLDER: &str = "shift-cmd-n";

/// A place an entry can go to, as a row of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceChoice {
    row: DropRow,
}

impl PlaceChoice {
    /// The vault itself, without a folder.
    pub fn vault(mark: VaultMark, name: impl Into<SharedString>) -> Self {
        let row = DropRow::new(Sign::Vault(mark), name)
            .end(End::Words(tr!("main.edit.no_folder")))
            .chosen(false);
        Self { row }
    }

    /// A folder, `level` folders deep in its vault, counted from zero.
    pub fn folder(name: impl Into<SharedString>, level: usize) -> Self {
        let mut row = DropRow::new(Sign::Glyph(FpIcon::Folder), name)
            .end(End::Check)
            .chosen(false);
        row.level = Some(level);
        Self { row }
    }

    /// A folder the search found. `marked` is the part of its name that was
    /// typed, in bytes, and `within` says where it is: "Nordhafen, Portals".
    pub fn found(
        name: impl Into<SharedString>,
        marked: Range<usize>,
        within: impl Into<SharedString>,
    ) -> Self {
        let mut found = Self::folder(name, 0);
        found.row.marked = Some(marked);
        found.row.behind = Some(within.into());
        found
    }

    /// The entry is there now.
    pub fn current(mut self, current: bool) -> Self {
        self.row.chosen = Some(current);
        self
    }
}

/// What somebody takes in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacePick {
    /// The place at this index of the ones that were given.
    Place(usize),
    NewFolder,
}

/// The open list of the places.
pub struct PlaceList {
    places: Vec<PlaceChoice>,
    at: usize,
    search: Option<Entity<InputState>>,
    inside: Option<SharedString>,
    scroll: Option<ScrollHandle>,
}

impl PlaceList {
    /// The mark is on the row `at`. The one after the last place makes a new
    /// folder.
    pub fn new(places: impl IntoIterator<Item = PlaceChoice>, at: usize) -> Self {
        Self {
            places: places.into_iter().collect(),
            at,
            search: None,
            inside: None,
            scroll: None,
        }
    }

    /// Many folders, with a line to search in, which has the focus while the
    /// list is open. The caller puts what was found in the place of the tree
    /// while there is something in `state`.
    pub fn searches(mut self, state: &Entity<InputState>) -> Self {
        self.search = Some(state.clone());
        self
    }

    /// The folder a new one goes into. Without it a new one goes into the
    /// vault itself.
    pub fn new_folder_in(mut self, folder: impl Into<SharedString>) -> Self {
        self.inside = Some(folder.into());
        self
    }

    /// Keeps where the rows are scrolled to with the caller. Without it the
    /// list keeps the place itself and starts with its mark in view.
    pub fn scroll(mut self, scroll: &ScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self
    }

    /// The row that makes a new folder.
    fn new_folder(&self, shape: EntryShape, cx: &App) -> DropRow {
        let typed = self
            .search
            .as_ref()
            .map(|state| state.read(cx).value().trim().to_string())
            .filter(|typed| !typed.is_empty());
        let label = match (typed, self.inside.clone()) {
            (Some(name), Some(folder)) => {
                tr!(
                    "main.edit.new_folder_named_in",
                    name = name,
                    folder = folder
                )
            }
            (Some(name), None) => tr!("main.edit.new_folder_named", name = name),
            (None, Some(folder)) => tr!("main.edit.new_folder_in", folder = folder),
            (None, None) => tr!("main.edit.new_folder"),
        };
        let keys = if shape.stacked() {
            End::KeysUnseen(NEW_FOLDER)
        } else {
            End::Keys(NEW_FOLDER)
        };
        DropRow::new(Sign::Glyph(FpIcon::Plus), label)
            .end(keys)
            .parted(true)
    }
}

type PickHandler = Rc<dyn Fn(PlacePick, &mut Window, &mut App)>;
type OpenHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// The vault and the folder of an entry.
#[derive(IntoElement)]
pub struct PlaceWord {
    id: ElementId,
    shape: EntryShape,
    mark: VaultMark,
    vault: SharedString,
    folder: Option<SharedString>,
    change: Change,
    open: Option<PlaceList>,
    ringed: bool,
    room: Option<HangRoom>,
    focus: Option<FocusHandle>,
    list_focus: Option<FocusHandle>,
    on_pick: Option<PickHandler>,
    on_open: Option<OpenHandler>,
    hands: Hands,
}

impl PlaceWord {
    /// The vault with its mark, and the folder in it if the entry is in one.
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        mark: VaultMark,
        vault: impl Into<SharedString>,
        folder: Option<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            mark,
            vault: vault.into(),
            folder,
            change: Change::None,
            open: None,
            ringed: false,
            room: None,
            focus: None,
            list_focus: None,
            on_pick: None,
            on_open: None,
            hands: Hands::default(),
        }
    }

    /// The entry goes to another place than the saved one. `handler` takes
    /// that back.
    pub fn on_undo(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.change = Change::undo(handler);
        self
    }

    /// The list, while it is open.
    pub fn open(mut self, list: Option<PlaceList>) -> Self {
        self.open = list;
        self
    }

    /// Draws the focus ring without the focus, for a picture of it.
    pub fn ringed(mut self, ringed: bool) -> Self {
        self.ringed = ringed;
        self
    }

    /// The room the list may take under the entry. See [`HangRoom`].
    pub fn hangs_in(mut self, room: &HangRoom) -> Self {
        self.room = Some(room.clone());
        self
    }

    /// The focus handle of the word. It gets the focus back when the list
    /// closes.
    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    /// The focus handle of the plain list, which gets the focus when it opens.
    /// In a tree the search gets it.
    pub fn list_focus(mut self, focus: FocusHandle) -> Self {
        self.list_focus = Some(focus);
        self
    }

    pub fn on_pick(mut self, handler: impl Fn(PlacePick, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }

    /// Runs when the list is to open, with `true`, and when it is to close.
    pub fn on_open(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(handler));
        self
    }

    /// Runs when the mark goes to another row.
    pub fn on_move(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.hands.on_move = Some(Rc::new(handler));
        self
    }

    fn words(&self) -> SharedString {
        self.words_with(self.vault.clone())
    }

    fn words_with(&self, vault: SharedString) -> SharedString {
        match &self.folder {
            None => vault,
            Some(folder) if self.shape.narrow() => {
                tr!("main.edit.place_short", vault = vault, folder = folder)
            }
            Some(folder) => tr!("main.edit.place", vault = vault, folder = folder),
        }
    }

    fn list(&mut self, window: &mut Window, cx: &mut App) -> Option<Div> {
        let open = self.open.take()?;
        let count = open.places.len();
        let mut hands = self.hands.clone();
        if let Some(handler) = self.on_pick.clone() {
            hands.on_pick = Some(Rc::new(move |at, window, cx| {
                let pick = if at < count {
                    PlacePick::Place(at)
                } else {
                    PlacePick::NewFolder
                };
                handler(pick, window, cx)
            }));
        }
        if let Some(handler) = self.on_open.clone() {
            hands.on_close = Some(Rc::new(move |window, cx| handler(false, window, cx)));
        }
        let id: ElementId = (self.id.clone(), "list").into();
        let new_folder = open.new_folder(self.shape, cx);
        let mut places: Vec<_> = open.places.into_iter().map(|place| place.row).collect();
        // Another vault opens a group of its own.
        for (at, place) in places.iter_mut().enumerate() {
            place.parted = at > 0 && matches!(place.sign, Sign::Vault(_));
        }
        let name = tr!("main.edit.place_name");
        let list = match open.search {
            None => {
                places.push(new_folder);
                let style = TextStyle::Callout;
                let widest = places.iter().map(|row| row.width(style, window));
                let widest = widest.fold(0., f32::max);
                DropList {
                    id,
                    name,
                    width: if self.shape.stacked() {
                        TREE
                    } else {
                        widest.clamp(LIST, TREE)
                    },
                    style,
                    rows: places,
                    at: open.at,
                    typed: Typed::Letters,
                    speaks: Speaks::Menu,
                    focus: self.list_focus.clone(),
                    hands,
                    room: self.room.clone(),
                }
                .build(window, cx)
                .into_any_element()
            }
            Some(search) => Tree {
                id,
                name,
                places,
                new_folder,
                at: open.at,
                search,
                scroll: open.scroll,
                hands,
                room: self.room.clone(),
            }
            .build(window, cx)
            .into_any_element(),
        };
        // A narrow entry has the word too far right for a list as wide as
        // that, and the folders need the room for their names.
        let hangs = if self.shape.stacked() {
            Hangs::Across(self.shape.tile().0 + BESIDE_TILE)
        } else if self.shape.narrow() {
            Hangs::Across(self.shape.label() + self.shape.gap())
        } else {
            Hangs::Left(14.)
        };
        let list = div().flex().flex_col().max_w_full().relative().child(list);
        Some(hang(list, hangs, BELOW, self.room.as_ref()))
    }
}

impl RenderOnce for PlaceWord {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let is_open = self.open.is_some();
        let words = self.words();
        let says = self.words_with(self.mark.says(&self.vault));
        let name = format!("{}, {says}", tr!("main.edit.place_name"));
        let mut word = Word::new((self.id.clone(), "word"), name, words);
        word.mark = Some(self.mark);
        word.change = self.change.clone();
        word.open = Some(is_open);
        word.ringed = self.ringed;
        word.style = TextStyle::Callout;
        word.press.focus = self.focus.clone();
        if let Some(handler) = self.on_open.clone() {
            word.press.handler = Some(Rc::new(move |_, window, cx| handler(!is_open, window, cx)));
        }
        let list = self.list(window, cx);
        div()
            .debug_selector(|| "fp-edit-place".into())
            .relative()
            .flex()
            .w_full()
            .h(u(TextStyle::Callout.line_height()))
            .items_center()
            .child(word.with_undo(window, cx))
            .children(list)
    }
}

/// The list with a line to search in.
struct Tree {
    id: ElementId,
    name: SharedString,
    places: Vec<DropRow>,
    new_folder: DropRow,
    at: usize,
    search: Entity<InputState>,
    scroll: Option<ScrollHandle>,
    hands: Hands,
    room: Option<HangRoom>,
}

impl Tree {
    fn build(self, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
        let colors = cx.ds().colors;
        let count = self.places.len();
        let at = self.at.min(count);
        // It opens with the mark in the middle.
        let half = TREE_ROWS as usize / 2;
        let scroll = in_view(&self.id, self.scroll, &self.places, at, half, window, cx);
        // The keyboard is in the search, so VoiceOver does not follow the
        // mark by itself.
        let says = says_where(&self.places, at).unwrap_or_else(|| self.new_folder.label.clone());
        let input = Input::new(&self.search)
            .id((self.id.clone(), "search"))
            .aria_label(tr!("main.edit.search_folders"))
            .appearance(false)
            .focus_ring(false);
        let input = input.p_0().text_style(TextStyle::Callout);
        let find = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(10.))
            .h(u(dimension::SPACE_32))
            .px(u(dimension::SPACE_8))
            .pb(u(dimension::SPACE_4))
            .mb(px(dimension::SPACE_6))
            .border_b_1()
            .border_color(colors.border_separator.hsla)
            .child(
                glyph(FpIcon::Search, IconSize::Standard16)
                    .flex_none()
                    .text_color(colors.text_secondary.hsla),
            )
            .child(
                div()
                    .keys_of_one_line(&self.search, OneLine::Words)
                    .flex_1()
                    .min_w(px(0.))
                    .child(input),
            );
        let drawn = rows(&self.id, &self.places, at, Speaks::Tree, &self.hands, cx);
        // The search, the line and the last row stay in view.
        let rem = window.rem_size();
        let around = u(dimension::SPACE_32 + DROP_ROW).to_pixels(rem)
            + px(4. * dimension::SPACE_6 + 1. + dimension::SPACE_6);
        let most = u(DROP_ROW * TREE_ROWS).to_pixels(rem);
        let most = match self.room.and_then(|room| room.height()) {
            Some(room) => most.min(room - around),
            None => most,
        };
        let tree = spoken(
            div()
                .id((self.id.clone(), "tree"))
                .role(Role::Tree)
                .aria_label(self.name),
        )
        .debug_selector(|| "fp-place-rows".into())
        .flex()
        .flex_col()
        .max_h(most)
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .children(drawn);
        let new_folder = row(
            &self.id,
            count,
            &self.new_folder,
            at == count,
            Speaks::Button,
            &self.hands,
            cx,
        );
        let own_presses = own_presses(&self.id, window, cx);
        let act = move |act: Act, hands: &Hands, window: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            hands.act(act, window, cx);
        };
        let [up, down, enter, escape, leaves, away] = std::array::from_fn(|_| self.hands.clone());
        raised(TREE, cx)
            .text_style(TextStyle::Callout)
            .id(self.id)
            // The search has these keys for itself otherwise.
            .capture_action(move |_: &MoveUp, window, cx| {
                act(Act::Move(at.saturating_sub(1)), &up, window, cx)
            })
            .capture_action(move |_: &MoveDown, window, cx| {
                act(Act::Move((at + 1).min(count)), &down, window, cx)
            })
            .capture_action(move |_: &Enter, window, cx| act(Act::Pick(at), &enter, window, cx))
            .capture_action(move |_: &Escape, window, cx| act(Act::Close, &escape, window, cx))
            .on_key_down(move |press: &KeyDownEvent, window, cx| {
                let held = press.keystroke.modifiers;
                if press.keystroke.key == "tab" && !(held.control || held.platform || held.alt) {
                    cx.stop_propagation();
                    leaves.close(window, cx);
                }
            })
            .on_mouse_down_out(move |_, window, cx| only_closes(&away, window, cx))
            .capture_any_mouse_down(own_presses)
            .child(find)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .child(tree)
                    .children(fades(&scroll, cx)),
            )
            // Without a row over it, the line under the search is enough.
            .when(count > 0, |this| this.child(parting(cx)))
            .child(new_folder)
            .child(announced(
                div().id("marked").absolute().size_0(),
                says,
                Live::Polite,
            ))
    }
}

/// The row `at` as VoiceOver hears it: the name, where that is, and whether the
/// entry is there now. Two folders may have the same name, also one in the
/// other, and nobody would hear that the mark has moved.
fn says_where(places: &[DropRow], at: usize) -> Option<SharedString> {
    let row = places.get(at)?;
    let mut said = vec![row.says()];
    if let Some(within) = row.description() {
        said.push(within);
    } else {
        // Every folder it is in, from the inside.
        let mut level = row.level;
        for over in places[..at].iter().rev() {
            if level.is_some_and(|level| level > 0 && over.level == Some(level - 1)) {
                said.push(over.label.clone());
                level = over.level;
            }
        }
    }
    if row.chosen == Some(true) {
        said.push(tr!("a11y.chosen"));
    }
    Some(said.join(", ").into())
}

/// The fades at the upper and the lower edge of the rows, each while more
/// follows there.
fn fades(scroll: &ScrollHandle, cx: &App) -> [Div; 2] {
    let surface = cx.ds().colors.bg_elevated.hsla;
    let up = linear_gradient(
        0.,
        linear_color_stop(surface.opacity(0.), 0.),
        linear_color_stop(surface, 1.),
    );
    let fade = |more: Box<dyn Fn() -> bool>, look: gpui::Background| {
        div().absolute().left_0().right_0().child(
            canvas(
                move |_, _, _| more(),
                move |bounds: gpui::Bounds<Pixels>, more, window, _| {
                    if more {
                        window.paint_quad(fill(bounds, look));
                    }
                },
            )
            .w_full()
            .h(u(FADE)),
        )
    };
    let (above, below) = (scroll.clone(), scroll.clone());
    [
        fade(Box::new(move || above.offset().y < px(-1.)), up).top_0(),
        fade(Box::new(move || more_below(&below)), fade_down(surface)).bottom_0(),
    ]
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use gpui::{AppContext as _, Focusable as _, Modifiers, TestAppContext, VisualTestContext};

    use super::super::super::probe;
    use super::super::EntryStep;
    use super::super::nodes::heard;
    use super::*;

    fn word(step: EntryStep, folder: Option<&'static str>) -> PlaceWord {
        let shape = EntryShape::of(step);
        PlaceWord::new(
            "place",
            shape,
            VaultMark::own(),
            "Personal",
            folder.map(Into::into),
        )
    }

    /// The word names the vault and the folder. A narrow entry leaves "folder"
    /// out.
    #[test]
    fn the_word_names_the_place() {
        for (step, folder, says) in [
            (EntryStep::Full, None, "Personal"),
            (EntryStep::Full, Some("Home"), "Personal, folder Home"),
            (EntryStep::Narrow, Some("Home"), "Personal, Home"),
            (EntryStep::Narrow, None, "Personal"),
        ] {
            assert_eq!(&*word(step, folder).words(), says);
        }
    }

    fn some_places() -> Vec<PlaceChoice> {
        vec![
            PlaceChoice::vault(VaultMark::own(), "Personal"),
            PlaceChoice::folder("Family", 0),
            PlaceChoice::folder("Home", 0).current(true),
        ]
    }

    /// What was taken, where the mark went, and whether the list opens.
    #[derive(Default)]
    struct Did {
        picks: Vec<PlacePick>,
        moves: Vec<usize>,
        opens: Vec<bool>,
    }

    fn window(
        cx: &mut TestAppContext,
        list: impl Fn(&mut Window, &mut App) -> Option<PlaceList> + 'static,
    ) -> (Rc<RefCell<Did>>, FocusHandle, &mut VisualTestContext) {
        let did = Rc::new(RefCell::new(Did::default()));
        let [focus, around] = cx.update(|cx| [cx.focus_handle(), cx.focus_handle()]);
        let (kept, handle) = (did.clone(), focus.clone());
        let cx = probe::window(cx, move |window, cx| {
            let [picks, moves, opens] = std::array::from_fn(|_| kept.clone());
            let word = word(EntryStep::Full, Some("Home"))
                .open(list(window, cx))
                .list_focus(handle.clone())
                .on_pick(move |pick, _, _| picks.borrow_mut().picks.push(pick))
                .on_move(move |at, _, _| moves.borrow_mut().moves.push(at))
                .on_open(move |open, _, _| opens.borrow_mut().opens.push(open));
            // The window itself takes the keyboard where nothing else does.
            div()
                .track_focus(&around)
                .p(px(40.))
                .w(px(640.))
                .h(px(700.))
                .child(word)
                .into_any_element()
        });
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        (did, focus, cx)
    }

    /// The plain list takes the arrow keys, Return and the first letter of a
    /// folder. The row after the last place makes a new one.
    #[gpui::test]
    fn the_plain_list(cx: &mut TestAppContext) {
        let (did, focus, cx) = window(cx, |_, _| Some(PlaceList::new(some_places(), 1)));
        cx.update(|window, cx| window.focus(&focus, cx));
        cx.simulate_keystrokes("up h enter escape");
        let new = cx.debug_bounds("fp-drop-row-3").expect("the last row");
        cx.simulate_click(new.center(), Modifiers::default());
        let did = did.borrow();
        assert_eq!(did.moves[..2], [0, 2]);
        assert_eq!(did.picks, [PlacePick::Place(1), PlacePick::NewFolder]);
        assert_eq!(did.opens, [false]);
    }

    /// Each row says what it is: a vault without a folder, a folder, and where
    /// the entry is now.
    #[gpui::test]
    fn the_plain_list_says_what_it_holds(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            word(EntryStep::Full, Some("Home"))
                .open(Some(PlaceList::new(some_places(), 1)))
                .on_open(|_, _, _| {})
                .into_any_element()
        });
        let rows: Vec<_> = said
            .iter()
            .filter(|node| {
                node.key
                    .as_ref()
                    .is_some_and(|key| format!("{key:?}").contains("row-"))
            })
            .map(|node| (&*node.name, &*node.description, node.toggled.is_some()))
            .collect();
        assert_eq!(
            rows,
            [
                ("Personal", "no folder", true),
                ("Family", "", true),
                ("Home", "", true),
                ("New folder…", "", false),
            ]
        );
        let word = said.iter().find(|node| node.expanded.is_some());
        let word = word.expect("the word");
        assert_eq!(word.name, "Vault and folder, Personal, folder Home");
        assert_eq!(word.expanded, Some(true));
    }

    type Search = Rc<RefCell<Option<Entity<InputState>>>>;

    fn search(kept: &Search, typed: &str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
        kept.borrow_mut()
            .get_or_insert_with(|| {
                cx.new(|cx| InputState::new(window, cx).default_value(typed.to_string()))
            })
            .clone()
    }

    /// In a tree the focus is in the search, and the arrow keys, Return and
    /// Escape belong to the rows all the same. Letters are typed.
    #[gpui::test]
    fn the_keys_of_a_tree(cx: &mut TestAppContext) {
        let kept = Search::default();
        let state = kept.clone();
        let (did, _, cx) = window(cx, move |window, cx| {
            let places = [("Portals", 1), ("Test systems", 1), ("Partners", 0)]
                .map(|(name, level)| PlaceChoice::folder(name, level));
            Some(PlaceList::new(places, 1).searches(&search(&state, "", window, cx)))
        });
        let state = kept.borrow().clone().expect("the search");
        cx.update(|window, cx| window.focus(&state.focus_handle(cx), cx));
        cx.simulate_keystrokes("down up enter escape");
        cx.simulate_input("p");
        assert_eq!(cx.update(|_, cx| state.read(cx).value()), "p");
        let did = did.borrow();
        assert_eq!(did.moves, [2, 0]);
        assert_eq!(did.picks, [PlacePick::Place(1)]);
        assert_eq!(did.opens, [false]);
    }

    /// A tree says how deep a folder is and where the entry is now. The row
    /// under the mark is read out, since the focus is in the search, and one
    /// that was found with where it is.
    #[gpui::test]
    fn a_tree_says_where_a_folder_is(cx: &mut TestAppContext) {
        let kept = Search::default();
        let said = heard::of(cx, move |window, cx| {
            let state = search(&kept, "test", window, cx);
            let places = [
                PlaceChoice::folder("Nordhafen", 0).current(true),
                PlaceChoice::folder("Portals", 1),
                PlaceChoice::found("Test systems", 0..4, "Nordhafen, S/4HANA"),
            ];
            let list = PlaceList::new(places, 2)
                .searches(&state)
                .new_folder_in("Nordhafen");
            word(EntryStep::Full, None)
                .open(Some(list))
                .on_open(|_, _, _| {})
                .into_any_element()
        });
        let folders: Vec<_> = said
            .iter()
            .filter(|node| node.role == Role::TreeItem)
            .map(|node| (&*node.name, node.level, node.selected, &*node.description))
            .collect();
        assert_eq!(
            folders,
            [
                ("Nordhafen", Some(1), Some(true), ""),
                ("Portals", Some(2), Some(false), ""),
                ("Test systems", Some(1), Some(false), "Nordhafen, S/4HANA"),
            ]
        );
        let new = said.iter().find(|node| node.name.starts_with("New folder"));
        assert_eq!(new.expect("the last row").role, Role::Button);
        assert_eq!(
            heard::read_out(&said),
            [("Test systems, Nordhafen, S/4HANA", Live::Polite)]
        );
        assert!(heard::names(&said).contains(&"New folder “test” in Nordhafen"));
    }

    /// While a new folder gets its name, there is no other row in the list, and
    /// one line under the search, not two.
    #[gpui::test]
    fn a_list_without_a_folder_has_one_line(cx: &mut TestAppContext) {
        for (places, is_parted) in [(some_places(), true), (Vec::new(), false)] {
            let kept = Search::default();
            let row = format!("fp-drop-row-{}", places.len());
            let (_, _, cx) = window(cx, move |window, cx| {
                let state = search(&kept, "", window, cx);
                Some(PlaceList::new(places.clone(), 0).searches(&state))
            });
            let rows = cx.debug_bounds("fp-place-rows").expect("the rows");
            let new = cx.debug_bounds(row.leak()).expect("the last row");
            assert_eq!(new.top() > rows.bottom(), is_parted);
        }
    }

    /// The plain list is as wide as its widest row. Where that is more than it
    /// can be the keys of the last row go, and its words are cut last.
    #[gpui::test]
    fn the_plain_list_has_room_for_its_words(cx: &mut TestAppContext) {
        let letters = Rc::new(Cell::new(0));
        let length = letters.clone();
        let (_, _, cx) = window(cx, move |_, _| {
            let list = PlaceList::new(some_places(), 0);
            Some(list.new_folder_in("m".repeat(length.get())))
        });
        let mut looks = Vec::new();
        for length in 1..50 {
            letters.set(length);
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            let list = cx.debug_bounds("fp-drop-list").expect("the list");
            let keys = cx.debug_bounds("fp-drop-keys").is_some();
            let is_cut = cx.debug_bounds("fp-name-fade").is_some();
            looks.push((list.size.width, keys, is_cut));
        }
        let (narrow, wide) = (looks[0].0, looks[looks.len() - 1].0);
        assert!(looks.is_sorted_by_key(|look| look.0));
        looks.dedup_by_key(|(width, keys, is_cut)| {
            let is_between = *width > narrow && *width < wide;
            (is_between, *width == wide, *keys, *is_cut)
        });
        let looks: Vec<_> = looks.iter().map(|look| (look.1, look.2)).collect();
        assert_eq!(
            looks,
            [(true, false), (true, false), (false, false), (false, true)],
            "as it is, wider, without the keys, and cut"
        );
    }

    /// Folders have long names, and a small entry has little room: both lists
    /// take all of it, from the edge of the column to the other.
    #[gpui::test]
    fn a_stacked_entry_gives_all_of_its_room(cx: &mut TestAppContext) {
        for tree in [false, true] {
            let kept = Search::default();
            let cx = probe::window(cx, move |window, cx| {
                window.set_rem_size(px(15.));
                let shape = EntryShape::of(EntryStep::Stacked);
                let places = [PlaceChoice::folder("Home", 0)];
                let list = PlaceList::new(places, 0);
                let list = if tree {
                    list.searches(&search(&kept, "", window, cx))
                } else {
                    list
                };
                let word = word(EntryStep::Stacked, None).open(Some(list));
                let tile = div().flex_none().size(u(shape.tile().0));
                let texts = div().flex_1().min_w(px(0.)).child(word);
                div()
                    .debug_selector(|| "column".into())
                    .flex()
                    .gap(u(BESIDE_TILE))
                    .w(px(325.))
                    .child(tile)
                    .child(texts)
                    .into_any_element()
            });
            let column = cx.debug_bounds("column").expect("the column");
            let list = cx.debug_bounds("fp-drop-list").expect("the list");
            assert!((list.left() - column.left()).abs() < px(1.), "{list:?}");
            assert!((list.right() - column.right()).abs() < px(1.), "{list:?}");
        }
    }

    /// Two folders may have one name. VoiceOver says where each is, and which
    /// one the entry is in now.
    #[test]
    fn the_mark_says_where_it_is() {
        let places = [
            PlaceChoice::vault(VaultMark::own(), "Personal"),
            PlaceChoice::folder("Home", 0),
            PlaceChoice::folder("Bills", 1),
            PlaceChoice::folder("2026", 2),
            PlaceChoice::folder("Garden", 0),
            PlaceChoice::folder("Bills", 1).current(true),
            PlaceChoice::folder("Bills", 2),
        ];
        let places: Vec<_> = places.into_iter().map(|place| place.row).collect();
        let says: Vec<_> = (0..places.len())
            .map(|at| says_where(&places, at).expect("a row").to_string())
            .collect();
        assert_eq!(
            says,
            [
                "Personal, no folder",
                "Home",
                "Bills, Home",
                "2026, Bills, Home",
                "Garden",
                "Bills, Garden, selected",
                "Bills, Bills, Garden",
            ]
        );
        assert_eq!(says_where(&places, places.len()), None);
    }

    /// The keyboard stays in the search, wherever in the list somebody
    /// presses.
    #[gpui::test]
    fn a_press_beside_the_rows_keeps_the_keyboard(cx: &mut TestAppContext) {
        let kept = Search::default();
        let state = kept.clone();
        let (did, _, cx) = window(cx, move |window, cx| {
            Some(PlaceList::new(some_places(), 1).searches(&search(&state, "", window, cx)))
        });
        let state = kept.borrow().clone().expect("the search");
        let inside = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| state.focus_handle(cx).is_focused(window))
        };
        cx.update(|window, cx| window.focus(&state.focus_handle(cx), cx));
        let list = cx.debug_bounds("fp-drop-list").expect("the list");
        let top = list.top() + px(16.);
        let bottom = list.bottom() - px(3.);
        for (by, y) in [(3., top), (16., top), (3., bottom), (100., bottom)] {
            let at = gpui::point(list.left() + px(by), y);
            cx.simulate_click(at, Modifiers::default());
            assert!(inside(cx), "{by:?} {y:?}");
        }
        cx.simulate_keystrokes("escape");
        assert_eq!(did.borrow().opens, [false]);
    }

    /// The last row says which folder it makes and where.
    #[gpui::test]
    fn a_new_folder_is_named(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |_, _| div().into_any_element());
        cx.update(|window, cx| {
            for (typed, inside, says) in [
                ("", None, "New folder…"),
                ("", Some("Home"), "New folder in Home…"),
                (" Garden ", None, "New folder “Garden”"),
                ("Garden", Some("Home"), "New folder “Garden” in Home"),
            ] {
                let state = cx.new(|cx| InputState::new(window, cx).default_value(typed));
                let mut list = PlaceList::new([], 0).searches(&state);
                if let Some(folder) = inside {
                    list = list.new_folder_in(folder);
                }
                let row = list.new_folder(EntryShape::default(), cx);
                assert_eq!(&*row.label, says);
                assert_eq!(row.end, End::Keys(NEW_FOLDER));
                let row = list.new_folder(EntryShape::of(EntryStep::Stacked), cx);
                assert_eq!(row.end, End::KeysUnseen(NEW_FOLDER));
            }
        });
    }

    /// A long tree opens with its mark in view and keeps it there.
    #[gpui::test]
    fn the_mark_of_a_long_tree_is_in_view(cx: &mut TestAppContext) {
        let kept = Search::default();
        let at = Rc::new(std::cell::Cell::new(25));
        let mark = at.clone();
        let (_, _, cx) = window(cx, move |window, cx| {
            let places = (0..40).map(|at| PlaceChoice::folder(format!("Folder {at}"), 0));
            Some(PlaceList::new(places, mark.get()).searches(&search(&kept, "", window, cx)))
        });
        let mut shown = |selector: &'static str| {
            for _ in 0..3 {
                cx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
            }
            let rows = cx.debug_bounds("fp-place-rows").expect("the rows");
            let row = cx.debug_bounds(selector).expect(selector);
            rows.contains(&row.center())
        };
        assert!(shown("fp-drop-row-25"));
        assert!(!shown("fp-drop-row-0"));
        at.set(2);
        assert!(shown("fp-drop-row-2"));
    }
}
