//! The action list: what can be done with the selected entry, and the app's
//! own commands under it.
//!
//! The list is a view of the command table in `src/app/registry`.
//! [`Actions::on`] asks the table which commands a surface offers for the
//! entry that is selected; the word and the keys of a row come from there and
//! nowhere else. What Return does is the first row, under the name of the
//! entry's main action and with Return as its key, also when that action has
//! other keys as well. A command that would do the same as another row is
//! listed once.
//!
//! There are two sections with a line between them, the actions of the entry
//! and those of the app. Closing the window is not among them: Escape does
//! that, and next to an open list the word would leave open which of the two
//! it closes. Every row can be run: a command that has to ask first asks in
//! the bar under the list.
//!
//! [`Actions`] also holds the row the arrow keys stand on. [`Actions::press`]
//! takes a key press and says what it means: the arrows move and stop at both
//! ends, Return runs the row, and Escape closes the list. The screen that
//! shows the list hands it the key presses; the list binds none.
//!
//! The list is as high as its rows and no higher than the room it is put in.
//! With more rows than fit it scrolls, and the row the arrows stand on is
//! always in view.
//!
//! For VoiceOver the list is a list box and each row an option in it. The
//! focus stays where it was, in the search field, and the row the arrows
//! stand on says it is the active descendant, as in the result list.

use std::rc::Rc;

use gpui::{
    App, BoxShadow, ClickEvent, Div, ElementId, InteractiveElement as _, IntoElement, Keystroke,
    MouseDownEvent, ParentElement as _, RenderOnce, Role, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, accesskit, div, point,
    prelude::FluentBuilder as _, px,
};

use super::button::{ClickHandler, voiceover_press};
use super::keycap::{keys_text, parse_keys};
use super::{ListSelection, Shortcut, move_selection};
use crate::app::registry::{self, CommandCtx, CommandId, CommandSpec, Surface, TargetKind};
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::aid::AidAction as _;
use crate::ui::ds::tokens::{ColorSet, Shadow, dimension};
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The section a command stands in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionSection {
    /// What can be done with the selected entry.
    Entry,
    /// The commands of the app and the window.
    App,
}

/// One row of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub command: CommandId,
    pub section: ActionSection,
    pub label: SharedString,
    /// The first keys of the command, as a GPUI key string; empty without.
    pub keys: &'static str,
}

/// What a key press in the open list means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionKey {
    /// The list took the key: another row, or the same one at the end of the
    /// list.
    Taken,
    Run(CommandId),
    Close,
    /// Not a key of the list.
    Other,
}

/// The rows of the list and the row the arrow keys stand on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Actions {
    rows: Vec<Action>,
    selection: ListSelection,
    /// Counts the arrow keys. One that finds the end of the list moves
    /// nothing, and still brings back a row that was scrolled away.
    steps: usize,
}

impl Actions {
    /// What `surface` offers now, by the command table, the first row
    /// selected.
    pub fn on(surface: Surface, ctx: &CommandCtx) -> Self {
        let main = ctx.selection.as_ref().map(registry::primary_command);
        // Each with whether it is the row of Return.
        let mut rows: Vec<(bool, Action)> = Vec::new();
        for (spec, _) in registry::for_surface(surface, ctx) {
            // Opening the website is what "Open address" does.
            let twin =
                spec.id == CommandId::ENTRY_OPEN_URL && main == Some(CommandId::ENTRY_OPEN_WEBSITE);
            if twin || spec.target == TargetKind::Window {
                continue;
            }
            let is_return = spec.id == CommandId::ENTRY_PRIMARY;
            let word = if is_return {
                // The main action under its own name.
                match main.and_then(registry::command) {
                    Some(main) => main,
                    None => continue,
                }
            } else {
                spec
            };
            let keys = registry::keys_on(spec, ctx.selection.map(|entry| entry.kind));
            rows.push((is_return, row_of(spec, word, keys)));
        }
        // The main action may have a row under its own keys as well. The row
        // of Return stays.
        if rows.iter().any(|(is_return, _)| *is_return) {
            rows.retain(|(is_return, row)| *is_return || Some(row.command) != main);
        }
        let mut rows: Vec<Action> = rows.into_iter().map(|(_, row)| row).collect();
        rows.sort_by_key(|row| row.section == ActionSection::App);
        let selection = ListSelection::first(rows.len());
        Self {
            rows,
            selection,
            steps: 0,
        }
    }

    pub fn rows(&self) -> &[Action] {
        &self.rows
    }

    /// The row the arrow keys stand on.
    pub fn selected(&self) -> Option<usize> {
        self.selection.index()
    }

    pub fn selected_row(&self) -> Option<&Action> {
        self.selected().and_then(|index| self.rows.get(index))
    }

    /// These rows with the arrow keys on the command they stood on in
    /// `before`, if it is still listed: for a list whose entry changed behind
    /// it.
    pub fn standing_as_in(mut self, before: &Self) -> Self {
        let command = before.selected_row().map(|row| row.command);
        let place = self
            .rows
            .iter()
            .position(|row| Some(row.command) == command);
        if let Some(place) = place {
            self.selection = ListSelection::new(Some(place), self.rows.len());
        }
        self
    }

    /// Takes a key press while the list is open.
    pub fn press(&mut self, key: &Keystroke) -> ActionKey {
        if key.modifiers.modified() {
            return ActionKey::Other;
        }
        match key.key.as_str() {
            "up" => self.step(-1),
            "down" => self.step(1),
            "enter" => match self.selected().and_then(|index| self.command(index)) {
                Some(command) => ActionKey::Run(command),
                None => ActionKey::Taken,
            },
            "escape" => ActionKey::Close,
            _ => ActionKey::Other,
        }
    }

    /// Moves the arrow keys to the row of `command`, for a click on it that
    /// has to be answered first: the row and the question belong together.
    pub fn stand_on(&mut self, command: CommandId) {
        if let Some(index) = self.rows.iter().position(|row| row.command == command) {
            self.selection = ListSelection::new(Some(index), self.rows.len());
        }
    }

    fn step(&mut self, delta: isize) -> ActionKey {
        self.selection = move_selection(self.selection, delta);
        self.steps += 1;
        ActionKey::Taken
    }

    /// The command of the row at `index`.
    fn command(&self, index: usize) -> Option<CommandId> {
        self.rows.get(index).map(|row| row.command)
    }
}

/// The row for `spec` under the word of `word`, which is another command only
/// for what Return does. `keys` are those of `spec` on the selected entry.
fn row_of(spec: &CommandSpec, word: &CommandSpec, keys: &[&'static str]) -> Action {
    Action {
        command: word.id,
        section: match spec.target {
            TargetKind::Entry | TargetKind::Trashed => ActionSection::Entry,
            TargetKind::None | TargetKind::Folder | TargetKind::Vault | TargetKind::Window => {
                ActionSection::App
            }
        },
        label: (word.label)(),
        keys: keys.first().copied().unwrap_or_default(),
    }
}

type RunHandler = Rc<dyn Fn(CommandId, &ClickEvent, &mut Window, &mut App)>;
type OutsideHandler = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;

/// The list on its raised surface, 288 points wide.
#[derive(IntoElement)]
pub struct ActionList {
    id: ElementId,
    actions: Actions,
    on_run: RunHandler,
    on_press_outside: Option<OutsideHandler>,
}

impl ActionList {
    /// `on_run` runs the command of a row that was clicked.
    pub fn new(
        id: impl Into<ElementId>,
        actions: &Actions,
        on_run: impl Fn(CommandId, &ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            actions: actions.clone(),
            on_run: Rc::new(on_run),
            on_press_outside: None,
        }
    }

    /// Runs when the mouse goes down anywhere else.
    pub fn on_press_outside(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_press_outside = Some(Box::new(handler));
        self
    }

    /// The list box around the rows, without them.
    fn list_box(&self) -> Stateful<Div> {
        div()
            .id(self.id.clone())
            .role(Role::ListBox)
            .aria_label(tr!("quick.footer.actions"))
    }

    /// The node of the row at `index`, without what it draws.
    fn option(&self, index: usize, colors: &ColorSet) -> Stateful<Div> {
        let row = &self.actions.rows[index];
        let selected = self.actions.selected() == Some(index);
        let command = row.command;
        let keys = keys_text(&parse_keys(row.keys));
        let on_run = self.on_run.clone();
        let handler: ClickHandler =
            Rc::new(move |event, window, cx| on_run(command, event, window, cx));
        let hover = colors.bg_hover.hsla;
        div()
            .id((self.id.clone(), row.command.as_str()))
            .role(Role::ListBoxOption)
            .aria_label(row.label.clone())
            .aria_selected(selected)
            .aria_position_in_set(index + 1)
            .aria_size_of_set(self.actions.rows.len())
            .when(!keys.is_empty(), |this| this.aria_keyshortcuts(keys))
            .when(selected, |this| {
                this.aria_active_descendant()
                    .bg(colors.action_selected_bg.hsla)
            })
            .cursor_pointer()
            .when(!selected, |this| this.hover(move |style| style.bg(hover)))
            .on_aid_action(accesskit::Action::Click, voiceover_press(handler.clone()))
            .on_click(move |event, window, cx| handler(event, window, cx))
    }

    /// The row at `index`: the word and the keys at the end.
    fn row(&self, index: usize, colors: &ColorSet) -> Stateful<Div> {
        let row = &self.actions.rows[index];
        let pair = Shortcut::from_keystroke(row.keys, row.label.clone())
            .in_menu()
            .min_h(u(dimension::HEIGHT_ACTION))
            .text_style(TextStyle::Body)
            .text_color(colors.text_primary.hsla);
        // As on a row of the result list: with increased contrast the
        // selected row has an edge, and its color is transparent otherwise.
        let edge = colors.row_selected_border.hsla;
        let edged = self.actions.selected() == Some(index) && !edge.is_transparent();
        self.option(index, colors)
            .debug_selector(move || format!("fp-action-{index}"))
            .flex_none()
            .relative()
            .px(u(dimension::SPACE_8))
            .rounded(px(dimension::RADIUS_SM))
            .when(edged, |this| {
                this.child(
                    div()
                        .debug_selector(|| "fp-action-edge".into())
                        .absolute()
                        .inset_0()
                        .border_1()
                        .border_color(edge)
                        .rounded(px(dimension::RADIUS_SM)),
                )
            })
            .child(pair)
    }

    /// The place of the row at `index` among the children of the list, where
    /// the line between the sections is one too.
    fn child_index(&self, index: usize) -> usize {
        let rows = &self.actions.rows;
        let line = (1..=index).any(|at| rows[at].section != rows[at - 1].section);
        index + usize::from(line)
    }
}

/// The layers of an elevation as GPUI draws them.
pub fn box_shadows(layers: &[Shadow]) -> Vec<BoxShadow> {
    layers
        .iter()
        .map(|layer| BoxShadow {
            color: layer.color.hsla,
            offset: point(px(0.), px(layer.offset_y)),
            blur_radius: px(layer.blur),
            spread_radius: px(layer.spread),
            inset: layer.inset,
        })
        .collect()
}

/// The most rows the list shows at once.
const ROWS_AT_ONCE: usize = 10;

/// How high the list is with more rows than that: the margin over the first
/// row, the line between the sections, and nine rows and a half. The half
/// says that the list goes on, where a row that is left out whole, or cut to
/// a sliver, would not.
const CUT_HEIGHT: f32 = dimension::SPACE_6
    + 2. * dimension::SPACE_4
    + 1.
    + (ROWS_AT_ONCE as f32 - 0.5) * dimension::HEIGHT_ACTION;

impl RenderOnce for ActionList {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        // The row that was scrolled into view last: only a change and an arrow
        // key scroll, so that the wheel is free in between.
        let scrolled = window.use_keyed_state((self.id.clone(), "scroll"), cx, |_, _| {
            (ScrollHandle::new(), (None::<usize>, 0))
        });
        let selected = self.actions.selected();
        let wanted = (selected, self.actions.steps);
        let scroll = scrolled.update(cx, |(handle, shown), _| {
            if *shown != wanted {
                *shown = wanted;
                match selected {
                    // With the margin over the first row and under the last.
                    Some(0) => handle.set_offset(point(px(0.), px(0.))),
                    Some(index) if index + 1 == self.actions.rows.len() => {
                        handle.scroll_to_bottom()
                    }
                    Some(index) => handle.scroll_to_item(self.child_index(index)),
                    None => {}
                }
            }
            handle.clone()
        });
        let on_press_outside = self.on_press_outside.take();
        let rows = &self.actions.rows;
        let mut list = self
            .list_box()
            .debug_selector(|| "fp-action-list".into())
            .flex()
            .flex_col()
            .min_h(px(0.))
            .when(rows.len() > ROWS_AT_ONCE, |this| this.max_h(u(CUT_HEIGHT)))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .when_some(on_press_outside, |this, handler| {
                this.on_mouse_down_out(handler)
            })
            .w(u(dimension::WIDTH_ACTIONS))
            .p(u(dimension::SPACE_6))
            .rounded(px(dimension::RADIUS_LG))
            .bg(colors.bg_elevated.hsla)
            .shadow(box_shadows(&colors.raised))
            // A click between two rows stays in the list.
            .occlude();
        for index in 0..rows.len() {
            if index > 0 && rows[index].section != rows[index - 1].section {
                list = list.child(
                    div()
                        .debug_selector(|| "fp-action-line".into())
                        .flex_none()
                        .h(px(1.))
                        .my(u(dimension::SPACE_4))
                        .mx(u(dimension::SPACE_8))
                        .bg(colors.border_separator.hsla),
                );
            }
            list = list.child(self.row(index, colors));
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashSet;

    use gpui::{Modifiers, TestAppContext};

    use super::super::probe;
    use super::*;
    use crate::app::registry::{SelectedKind, Selection, UrlKind};

    /// A system with everything an entry can have.
    fn sap(production: bool) -> Selection {
        Selection {
            kind: SelectedKind::Sap { production },
            explicit: false,
            url: UrlKind::Empty,
            has_password: true,
            sap_connection: true,
            has_otp: true,
            has_username: true,
        }
    }

    fn website() -> Selection {
        Selection {
            kind: SelectedKind::Web,
            url: UrlKind::Web,
            sap_connection: false,
            has_otp: false,
            ..sap(false)
        }
    }

    fn ctx(selection: Option<Selection>) -> CommandCtx {
        CommandCtx {
            locked: false,
            query_empty: true,
            selection,
        }
    }

    fn on_panel(selection: Option<Selection>) -> Actions {
        Actions::on(Surface::Panel, &ctx(selection))
    }

    fn labels(actions: &Actions) -> Vec<&str> {
        actions
            .rows()
            .iter()
            .map(|row| row.label.as_ref())
            .collect()
    }

    fn key(source: &str) -> Keystroke {
        Keystroke::parse_with_os(source, gpui::OperatingSystem::Mac).expect("a key")
    }

    /// The rows are the table's: every command the panel offers for the
    /// entry, with the table's word and its first keys, the main action first
    /// under its own name, and nothing twice.
    #[test]
    fn the_rows_are_the_command_table() {
        let system = on_panel(Some(sap(false)));
        assert_eq!(
            labels(&system),
            [
                "Sign in",
                "Copy user name",
                "Copy password",
                "Copy code",
                "Show in FerrisPass",
                "Roll a new password",
                "Open FerrisPass",
                "Lock everything",
                "Settings",
            ]
        );
        assert_eq!(system.rows()[0].keys, "enter");
        assert_eq!(system.rows()[0].command, CommandId::ENTRY_SAP_LOGIN);

        let site = on_panel(Some(website()));
        assert_eq!(labels(&site)[0], "Open website");
        assert!(!labels(&site).contains(&"Open address"), "the same again");

        // The main action of these two has keys of its own too. Its row is
        // the first, so that Return in the list does what Return does.
        let remote = |has_password| {
            Some(Selection {
                kind: SelectedKind::Remote,
                url: UrlKind::Empty,
                has_password,
                ..website()
            })
        };
        for (has_password, first) in [(true, "Copy password"), (false, "Show in FerrisPass")] {
            let actions = on_panel(remote(has_password));
            assert_eq!(labels(&actions)[0], first);
            assert_eq!(actions.rows()[0].keys, "enter");
        }
        let selections = [
            Some(sap(false)),
            Some(sap(true)),
            Some(website()),
            remote(true),
            remote(false),
            None,
        ];
        for selection in selections {
            let ctx = ctx(selection);
            let actions = Actions::on(Surface::Panel, &ctx);
            for row in actions.rows() {
                let own = registry::command(row.command).expect("a row of the table");
                assert_eq!(row.label, (own.label)());
                let spec = if row.keys == "enter" {
                    registry::command(CommandId::ENTRY_PRIMARY).expect("Return")
                } else {
                    own
                };
                assert_eq!(row.keys, spec.keys.first().copied().unwrap_or_default());
            }
            let commands: HashSet<_> = actions.rows().iter().map(|row| row.command).collect();
            assert_eq!(commands.len(), actions.rows().len(), "nothing twice");
        }
    }

    /// The entry's actions come first, then the app's.
    #[test]
    fn the_entry_stands_before_the_app() {
        for selection in [Some(sap(true)), Some(website())] {
            let actions = on_panel(selection);
            let sections: Vec<_> = actions.rows().iter().map(|row| row.section).collect();
            let app = sections
                .iter()
                .position(|section| *section == ActionSection::App)
                .expect("the app's commands");
            assert!(app > 0);
            assert!(sections[app..].iter().all(|s| *s == ActionSection::App));
        }
        let nothing = on_panel(None);
        assert!(!nothing.rows().is_empty());
        assert!(
            nothing
                .rows()
                .iter()
                .all(|row| row.section == ActionSection::App)
        );
    }

    /// Closing the window is not in the list: next to an open list the word
    /// would not say which of the two it closes.
    #[test]
    fn closing_the_window_is_not_in_the_list() {
        assert!(
            registry::command(CommandId::PANEL_CLOSE)
                .is_some_and(|spec| spec.surfaces.contains(&Surface::Panel)),
            "the test needs the command on the panel"
        );
        for selection in [Some(sap(false)), Some(website()), None] {
            let actions = on_panel(selection);
            let listed = |row: &Action| row.command == CommandId::PANEL_CLOSE;
            assert!(!actions.rows().iter().any(listed));
        }
    }

    /// With no entry selected the arrows start on a new entry, so that a
    /// Return pressed too often never locks anything.
    #[test]
    fn without_an_entry_the_first_row_is_a_new_one() {
        let mut nothing = on_panel(None);
        assert_eq!(
            labels(&nothing),
            [
                "New entry",
                "Roll a new password",
                "Open FerrisPass",
                "Lock everything",
                "Settings",
            ]
        );
        assert_eq!(
            nothing.press(&key("enter")),
            ActionKey::Run(CommandId::APP_NEW_ENTRY)
        );
    }

    /// The arrows move and stop at both ends, Return runs the row they stand
    /// on, Escape closes, and every other key is left to the screen.
    #[test]
    fn the_arrows_move_and_return_runs() {
        let mut actions = on_panel(Some(sap(false)));
        let last = actions.rows().len() - 1;
        assert_eq!(actions.selected(), Some(0));
        assert_eq!(actions.press(&key("up")), ActionKey::Taken);
        assert_eq!(actions.selected(), Some(0), "it stops at the top");
        assert_eq!(actions.press(&key("down")), ActionKey::Taken);
        assert_eq!(actions.selected(), Some(1));
        assert_eq!(
            actions.press(&key("enter")),
            ActionKey::Run(CommandId::ENTRY_COPY_USERNAME)
        );
        for _ in 0..20 {
            actions.press(&key("down"));
        }
        assert_eq!(actions.selected(), Some(last), "it stops at the bottom");
        assert_eq!(
            actions.press(&key("enter")),
            ActionKey::Run(CommandId::APP_SETTINGS)
        );
        assert_eq!(actions.press(&key("escape")), ActionKey::Close);
        for other in ["cmd-c", "cmd-down", "a", "tab", "alt-enter"] {
            assert_eq!(actions.press(&key(other)), ActionKey::Other, "{other}");
        }
        assert_eq!(actions.selected(), Some(last));
    }

    /// A production system nobody picked has the same rows as any other: the
    /// question comes when one of them is run. A click that is asked about
    /// puts the arrows on its row, and a command that is not listed moves
    /// nothing.
    #[test]
    fn a_production_system_has_the_same_rows() {
        let mut actions = on_panel(Some(sap(true)));
        assert_eq!(labels(&actions), labels(&on_panel(Some(sap(false)))));
        actions.stand_on(CommandId::ENTRY_COPY_PASSWORD);
        assert_eq!(
            actions.press(&key("enter")),
            ActionKey::Run(CommandId::ENTRY_COPY_PASSWORD)
        );
        actions.stand_on(CommandId::APP_NEW_ENTRY);
        assert_eq!(
            actions.selected_row().map(|row| row.command),
            Some(CommandId::ENTRY_COPY_PASSWORD)
        );
    }

    /// The list is a list box named "Actions" with an option for each row:
    /// its word, its keys, its place and whether the arrows stand on it.
    #[gpui::test]
    fn the_list_is_a_list_box_with_an_option_for_each_row(cx: &mut TestAppContext) {
        let (list, options) = probe::in_frame(cx, |_, cx| {
            let list = ActionList::new("actions", &on_panel(Some(sap(true))), |_, _, _, _| {});
            let colors = cx.ds().colors;
            let options: Vec<_> = (0..list.actions.rows().len())
                .map(|index| probe::node(list.option(index, colors)))
                .collect();
            (probe::node(list.list_box()), options)
        });
        assert_eq!(list.0, Some(Role::ListBox));
        assert_eq!(list.1.label(), Some("Actions"));
        let count = options.len();
        for (index, (role, node)) in options.iter().enumerate() {
            assert_eq!(*role, Some(Role::ListBoxOption));
            assert_eq!(node.position_in_set(), Some(index + 1));
            assert_eq!(node.size_of_set(), Some(count));
            assert_eq!(node.is_selected(), Some(index == 0));
        }
        let first = &options[0].1;
        assert_eq!(first.label(), Some("Sign in"));
        assert_eq!(first.keyboard_shortcut(), Some("\u{23ce}"));
        assert_eq!(options[1].1.label(), Some("Copy user name"));
        assert_eq!(options[1].1.keyboard_shortcut(), Some("\u{2318}C"));
    }

    /// The selected row has an edge with increased contrast, where a surface
    /// alone is not enough, and none otherwise.
    #[gpui::test]
    fn the_selected_row_has_an_edge_with_increased_contrast(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |_, _| {
            ActionList::new("actions", &on_panel(Some(sap(false))), |_, _, _, _| {})
                .into_any_element()
        });
        for increase_contrast in [false, true] {
            cx.update(|window, cx| {
                crate::ui::ds::apply(
                    cx,
                    crate::ui::ds::Appearance {
                        choice: crate::app::settings::ThemeChoice::Light,
                        prefs: crate::ui::ds::A11yPrefs {
                            increase_contrast,
                            ..Default::default()
                        },
                        text_size: crate::ui::ds::tokens::TEXT_SIZE_STANDARD,
                    },
                );
                window.refresh();
            });
            cx.run_until_parked();
            let edge = cx.debug_bounds("fp-action-edge");
            assert_eq!(edge.is_some(), increase_contrast);
            if let Some(edge) = edge {
                assert_eq!(Some(edge), cx.debug_bounds("fp-action-0"));
            }
        }
    }

    /// A click runs the command of its row, whatever row the arrows stand on.
    /// All rows are equally high.
    #[gpui::test]
    fn a_click_runs_the_row(cx: &mut TestAppContext) {
        let runs = Rc::new(RefCell::new(Vec::new()));
        let seen = runs.clone();
        let cx = probe::window(cx, move |_, _| {
            let seen = seen.clone();
            ActionList::new(
                "actions",
                &on_panel(Some(sap(true))),
                move |command, _, _, _| seen.borrow_mut().push(command),
            )
            .into_any_element()
        });
        let heights = ["fp-action-0", "fp-action-2", "fp-action-4"].map(|index| {
            let row = cx.debug_bounds(index).expect("the row");
            cx.simulate_click(row.center(), Modifiers::none());
            row.size.height
        });
        assert_eq!(
            *runs.borrow(),
            [
                CommandId::ENTRY_SAP_LOGIN,
                CommandId::ENTRY_COPY_PASSWORD,
                CommandId::ENTRY_SHOW_IN_APP,
            ]
        );
        assert_eq!(heights, [heights[0]; 3]);
        assert!(cx.debug_bounds("fp-action-line").is_some());
    }

    /// In a room lower than its rows the list gets no higher than the room
    /// and scrolls, and the row the arrows stand on is in view, the last one
    /// and the first one again.
    #[gpui::test]
    fn a_list_without_room_scrolls_to_its_row(cx: &mut TestAppContext) {
        let actions = Rc::new(RefCell::new(on_panel(Some(sap(false)))));
        let shown = actions.clone();
        let cx = probe::window(cx, move |_, _| {
            div()
                .h(u(120.))
                .flex()
                .flex_col()
                .justify_end()
                .child(ActionList::new("actions", &shown.borrow(), |_, _, _, _| {}))
                .into_any_element()
        });
        let room = cx.update(|window, _| u(120.).to_pixels(window.rem_size()));
        let last = actions.borrow().rows().len() - 1;
        for (press, at) in [("down", last), ("up", 0)] {
            for _ in 0..=last {
                actions.borrow_mut().press(&key(press));
                cx.update(|window, _| window.refresh());
                cx.run_until_parked();
            }
            let list = cx.debug_bounds("fp-action-list").expect("the list");
            assert!(list.size.height <= room + px(1.), "{:?}", list.size.height);
            let row: &'static str = Box::leak(format!("fp-action-{at}").into_boxed_str());
            let row = cx.debug_bounds(row).expect("the row");
            assert!(row.top() >= list.top(), "{press}: above the list");
            assert!(row.bottom() <= list.bottom(), "{press}: under the list");

            // The wheel takes it away. The arrow that is already at the end
            // brings it back.
            let away = if press == "down" { 2000. } else { -2000. };
            cx.simulate_event(gpui::ScrollEvent {
                position: list.center(),
                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(away))),
                ..Default::default()
            });
            cx.run_until_parked();
            let selector: &'static str = Box::leak(format!("fp-action-{at}").into_boxed_str());
            let gone = cx.debug_bounds(selector).expect("the row");
            assert!(gone != row, "{press}: the wheel moved nothing");
            actions.borrow_mut().press(&key(press));
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            let back = cx.debug_bounds(selector).expect("the row");
            assert_eq!(back, row, "{press}: the row stayed away");
        }
    }
}
