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
//! and those of the app. A command that is not available now stays in the
//! list, faint, and says why under its word. The reason is the table's too,
//! unless its sentence names keys that belong to the list while it is open.
//!
//! [`Actions`] also holds the row the arrow keys stand on. [`Actions::press`]
//! takes a key press and says what it means: the arrows move and stop at both
//! ends, Return runs the row, unless it is not available, and Escape closes
//! the list. The screen that shows the list hands it the key presses; the
//! list binds none. The arrows stop at a row that is not available as well,
//! so that VoiceOver reads the reason.
//!
//! For VoiceOver the list is a list box and each row an option in it. The
//! focus stays where it was, in the search field, and the row the arrows
//! stand on says it is the active descendant, as in the result list.

use std::rc::Rc;

use gpui::{
    App, BoxShadow, Div, ElementId, InteractiveElement as _, IntoElement, Keystroke,
    ParentElement as _, RenderOnce, Role, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window, accesskit, div, point, prelude::FluentBuilder as _, px,
};

use super::keycap::{keys_text, parse_keys};
use super::{ListSelection, Shortcut, move_selection};
use crate::app::registry::{
    self, CommandCtx, CommandId, CommandSpec, Enablement, Surface, TargetKind,
};
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::{ColorSet, Shadow, dimension};
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The opacity of the word and the keys of a row that is not available.
const FAINT: f32 = 0.5;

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
    /// Why the command is not available now; `None` when it is.
    pub reason: Option<SharedString>,
}

/// What a key press in the open list means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionKey {
    /// The list took the key: another row, or the same one at the end of the
    /// list or when it is not available.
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
}

impl Actions {
    /// What `surface` offers now, by the command table, the first row
    /// selected.
    pub fn on(surface: Surface, ctx: &CommandCtx) -> Self {
        let main = ctx.selection.as_ref().map(registry::primary_command);
        // Each with whether it is the row of Return.
        let mut rows: Vec<(bool, Action)> = Vec::new();
        for (spec, enablement) in registry::for_surface(surface, ctx) {
            // Opening the website is what "Open address" does.
            let twin =
                spec.id == CommandId::ENTRY_OPEN_URL && main == Some(CommandId::ENTRY_OPEN_WEBSITE);
            if twin {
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
            rows.push((is_return, row_of(spec, word, enablement)));
        }
        // The main action may have a row under its own keys as well. The row
        // of Return stays, unless Return has to wait and the other has not.
        let place = |of_return: bool| {
            rows.iter()
                .position(|(is_return, row)| *is_return == of_return && Some(row.command) == main)
        };
        if let (Some(of_return), Some(own)) = (place(true), place(false)) {
            let waits = rows[of_return].1.reason.is_some() && rows[own].1.reason.is_none();
            rows.remove(if waits { of_return } else { own });
        }
        let mut rows: Vec<Action> = rows.into_iter().map(|(_, row)| row).collect();
        rows.sort_by_key(|row| row.section == ActionSection::App);
        let selection = ListSelection::first(rows.len());
        Self { rows, selection }
    }

    pub fn rows(&self) -> &[Action] {
        &self.rows
    }

    /// The row the arrow keys stand on.
    pub fn selected(&self) -> Option<usize> {
        self.selection.index()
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

    fn step(&mut self, delta: isize) -> ActionKey {
        self.selection = move_selection(self.selection, delta);
        ActionKey::Taken
    }

    /// The command of the row at `index`, if it is available.
    fn command(&self, index: usize) -> Option<CommandId> {
        self.rows
            .get(index)
            .filter(|row| row.reason.is_none())
            .map(|row| row.command)
    }
}

/// The row for `spec` under the word of `word`, which is another command only
/// for what Return does. The keys and the availability are those of `spec`.
fn row_of(spec: &CommandSpec, word: &CommandSpec, enablement: Enablement) -> Action {
    Action {
        command: word.id,
        section: match spec.target {
            TargetKind::Entry => ActionSection::Entry,
            TargetKind::None | TargetKind::Window => ActionSection::App,
        },
        label: (word.label)(),
        keys: spec.keys.first().copied().unwrap_or_default(),
        reason: match enablement {
            Enablement::Disabled(reason) => Some(reason_in_list(reason)),
            Enablement::Enabled | Enablement::Hidden => None,
        },
    }
}

/// The reason the command table gives, as the list says it. The table writes
/// for the panel's footer, where the arrow keys pick an entry and Return acts
/// on it. While the list is open the same keys pick and run an action, so a
/// reason that names them has a sentence of its own here.
fn reason_in_list(reason: &'static str) -> SharedString {
    match reason {
        "quick.footer.prd_select_first" => tr!("quick.action_list.prd_select_first"),
        reason => crate::i18n::command_reason(reason),
    }
}

type RunHandler = Rc<dyn Fn(CommandId, &mut Window, &mut App)>;

/// The list on its raised surface, 288 points wide.
#[derive(IntoElement)]
pub struct ActionList {
    id: ElementId,
    actions: Actions,
    on_run: RunHandler,
}

impl ActionList {
    /// `on_run` runs the command of a row that was clicked. A row that is
    /// not available runs nothing.
    pub fn new(
        id: impl Into<ElementId>,
        actions: &Actions,
        on_run: impl Fn(CommandId, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            actions: actions.clone(),
            on_run: Rc::new(on_run),
        }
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
        let command = self.actions.command(index);
        let keys = keys_text(&parse_keys(row.keys));
        let on_run = self.on_run.clone();
        let hover = colors.bg_hover.hsla;
        div()
            .id((self.id.clone(), row.command.as_str()))
            .role(Role::ListBoxOption)
            .aria_label(row.label.clone())
            .aria_selected(selected)
            .aria_position_in_set(index + 1)
            .aria_size_of_set(self.actions.rows.len())
            .when(!keys.is_empty(), |this| this.aria_keyshortcuts(keys))
            .when_some(row.reason.clone(), |this, reason| {
                this.aria_description(format!("{}: {reason}", tr!("a11y.not_available")))
            })
            .when(selected, |this| {
                this.aria_active_descendant()
                    .bg(colors.action_selected_bg.hsla)
            })
            .when_some(command, |this, command| {
                let pressed = on_run.clone();
                this.cursor_pointer()
                    .when(!selected, |this| this.hover(move |style| style.bg(hover)))
                    .on_a11y_action(accesskit::Action::Click, move |_, window, cx| {
                        pressed(command, window, cx)
                    })
                    .on_click(move |_, window, cx| on_run(command, window, cx))
            })
    }

    /// The row at `index`: the word, the keys at the end, and under them why
    /// it is not available.
    fn row(&self, index: usize, colors: &ColorSet) -> Stateful<Div> {
        let row = &self.actions.rows[index];
        let unavailable = row.reason.is_some();
        let pair = Shortcut::from_keystroke(row.keys, row.label.clone())
            .in_menu()
            .min_h(u(dimension::HEIGHT_ACTION))
            .text_style(TextStyle::Body)
            .text_color(colors.text_primary.hsla)
            .when(unavailable, |pair| pair.opacity(FAINT));
        // As on a row of the result list: with increased contrast the
        // selected row has an edge, and its color is transparent otherwise.
        let edge = colors.row_selected_border.hsla;
        let edged = self.actions.selected() == Some(index) && !edge.is_transparent();
        self.option(index, colors)
            .debug_selector(move || format!("fp-action-{index}"))
            .flex()
            .flex_col()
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
            .children(row.reason.clone().map(|reason| {
                div()
                    .debug_selector(|| "fp-action-reason".into())
                    .pb(u(dimension::SPACE_6))
                    .text_style(TextStyle::Caption)
                    .text_color(colors.text_secondary.hsla)
                    .child(reason)
            }))
    }
}

/// The layers of an elevation as GPUI draws them.
fn box_shadows(layers: &[Shadow]) -> Vec<BoxShadow> {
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

impl RenderOnce for ActionList {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let rows = &self.actions.rows;
        let mut list = self
            .list_box()
            .debug_selector(|| "fp-action-list".into())
            .flex()
            .flex_col()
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
                        .my(u(dimension::SPACE_6))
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
        Keystroke::parse(source).expect("a key")
    }

    /// The rows are the table's: every command the panel offers for the
    /// entry, with the table's word, its first keys and its availability,
    /// the main action first under its own name, and nothing twice.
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
                "Lock everything",
                "Settings",
                "Close",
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
        // Signing in waits for a production system to be picked, and so does
        // Return when it would only show the entry. Showing it does not.
        let bare = on_panel(Some(Selection {
            has_password: false,
            ..sap(true)
        }));
        let show = bare
            .rows()
            .iter()
            .find(|row| row.command == CommandId::ENTRY_SHOW_IN_APP)
            .expect("the entry can be shown");
        assert_eq!(show.reason, None);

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
                assert_eq!(
                    row.reason.is_some(),
                    matches!((spec.enabled)(&ctx), Enablement::Disabled(_)),
                    "{row:?}"
                );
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
            ActionKey::Run(CommandId::PANEL_CLOSE)
        );
        assert_eq!(actions.press(&key("escape")), ActionKey::Close);
        for other in ["cmd-c", "cmd-down", "a", "tab", "alt-enter"] {
            assert_eq!(actions.press(&key(other)), ActionKey::Other, "{other}");
        }
        assert_eq!(actions.selected(), Some(last));
    }

    /// While Return waits for a production system to be picked, its row is
    /// there, says why, and Return runs nothing on it.
    #[test]
    fn a_row_that_is_not_available_says_why_and_runs_nothing() {
        let mut actions = on_panel(Some(sap(true)));
        let first = &actions.rows()[0];
        assert_eq!(first.label, "Sign in");
        assert_eq!(
            first.reason,
            Some(tr!("quick.action_list.prd_select_first"))
        );
        assert_eq!(actions.press(&key("enter")), ActionKey::Taken);

        let picked = Selection {
            explicit: true,
            ..sap(true)
        };
        let mut actions = on_panel(Some(picked));
        assert_eq!(actions.rows()[0].reason, None);
        assert_eq!(
            actions.press(&key("enter")),
            ActionKey::Run(CommandId::ENTRY_SAP_LOGIN)
        );
    }

    /// While the list is open the arrows and Return are its own. A reason
    /// that names them would send the user to another row and run it, so no
    /// reason in the list names a key.
    #[test]
    fn a_reason_in_the_list_names_no_key() {
        let actions = on_panel(Some(sap(true)));
        let reasons: Vec<_> = actions
            .rows()
            .iter()
            .filter_map(|row| row.reason.clone())
            .collect();
        assert!(!reasons.is_empty());
        for reason in reasons {
            for key in ['\u{2191}', '\u{2193}', '\u{23ce}', '\u{2318}'] {
                assert!(!reason.contains(key), "{reason}");
            }
        }
    }

    /// The list is a list box named "Actions" with an option for each row:
    /// its word, its keys, its place, whether the arrows stand on it, and
    /// why it is not available.
    #[gpui::test]
    fn the_list_is_a_list_box_with_an_option_for_each_row(cx: &mut TestAppContext) {
        let (list, options) = probe::in_frame(cx, |_, cx| {
            let list = ActionList::new("actions", &on_panel(Some(sap(true))), |_, _, _| {});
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
        assert_eq!(
            first.description(),
            Some("not available: Production system: first select it in the results")
        );
        assert_eq!(options[1].1.label(), Some("Copy user name"));
        assert_eq!(options[1].1.keyboard_shortcut(), Some("\u{2318}C"));
    }

    /// The selected row has an edge with increased contrast, where a surface
    /// alone is not enough, and none otherwise.
    #[gpui::test]
    fn the_selected_row_has_an_edge_with_increased_contrast(cx: &mut TestAppContext) {
        let _lock = crate::ui::ds::tests::lock_mode();
        let cx = probe::window(cx, |_, _| {
            ActionList::new("actions", &on_panel(Some(sap(false))), |_, _, _| {}).into_any_element()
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

    /// A click runs the command of its row, and nothing on a row that is not
    /// available.
    #[gpui::test]
    fn a_click_runs_the_row(cx: &mut TestAppContext) {
        let runs = Rc::new(RefCell::new(Vec::new()));
        let seen = runs.clone();
        let cx = probe::window(cx, move |_, _| {
            let seen = seen.clone();
            ActionList::new(
                "actions",
                &on_panel(Some(sap(true))),
                move |command, _, _| seen.borrow_mut().push(command),
            )
            .into_any_element()
        });
        // Signing in and the three copies wait until the system is picked.
        // Showing the entry touches nothing secret.
        for index in [
            "fp-action-0",
            "fp-action-1",
            "fp-action-2",
            "fp-action-3",
            "fp-action-4",
        ] {
            let row = cx.debug_bounds(index).expect("the row");
            cx.simulate_click(row.center(), Modifiers::none());
        }
        assert_eq!(*runs.borrow(), [CommandId::ENTRY_SHOW_IN_APP]);
        assert!(cx.debug_bounds("fp-action-reason").is_some());
        assert!(cx.debug_bounds("fp-action-line").is_some());
    }
}
