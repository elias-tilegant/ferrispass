//! The vault switcher (Command+O): a field to search in, every vault
//! FerrisPass knows, and the ways to one it does not know.
//!
//! It lies over whatever is in the window, also over the lock screen. The
//! arrow keys move the mark while the keyboard stays in the field, Return
//! takes the marked row, and Escape or a click next to the card closes it.
//! Which vaults there are and where the mark begins is decided in
//! `ui::vm::switcher`.

use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Div, Entity, FocusHandle, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Role, ScrollHandle,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window,
    accesskit, div, prelude::FluentBuilder as _, px,
};
use gpui_base::FocusTrapElement as _;
use gpui_component::input::{InputEvent, InputState};

use crate::app::actions::{SWITCHER_CONTEXT, SwitcherChoose, SwitcherDown, SwitcherUp};
use crate::app::read::VaultStanding;
use crate::app::{AppState, Overlay};
use crate::platform::key_repeat;
use crate::tr;
use crate::ui::app_shell::AppShell;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::aid::AidAction as _;
use crate::ui::ds::components::main_window::VaultMark;
use crate::ui::ds::components::{SearchLine, box_shadows};
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};
use crate::ui::vm::switcher::{Row, Stop, Switcher, WAYS};

const WIDTH: f32 = 440.;
/// How far the card hangs below the upper edge of the window.
const ABOVE: f32 = 88.;
/// A vault has two lines, a way to another one has one.
const VAULT_ROW: f32 = 46.;
/// So many vaults stand in the card before it scrolls.
const MOST_ROWS: f32 = 6.5;

pub struct VaultSwitcher {
    shell: WeakEntity<AppShell>,
    state: Entity<AppState>,
    input: Entity<InputState>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// Where somebody has put the mark, since the last letter.
    put: Option<Stop>,
    _subscriptions: Vec<gpui::Subscription>,
}

impl VaultSwitcher {
    pub fn new(
        shell: WeakEntity<AppShell>,
        state: Entity<AppState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx));
        let _subscriptions = vec![
            cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.put = None;
                    this.scroll.scroll_to_item(0);
                    cx.notify();
                }
            }),
            cx.observe_in(&state, window, |this, state, window, cx| {
                if *state.read(cx).overlay() != Overlay::VaultSwitcher {
                    this.forget(window, cx);
                }
                cx.notify();
            }),
        ];
        Self {
            shell,
            state,
            input,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            put: None,
            _subscriptions,
        }
    }

    /// Begins anew, with an empty field that has the keyboard.
    pub fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.put = None;
        self.scroll.scroll_to_item(0);
        self.input.update(cx, |input, cx| {
            input.set_placeholder(tr!("switcher.search"), window, cx);
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// It is closed, by hand or by a lock. What was typed is somebody's own.
    fn forget(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.put = None;
        if !self.input.read(cx).value().is_empty() {
            self.input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    #[cfg(test)]
    pub(crate) fn typed(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    fn vaults(&self, cx: &App) -> Switcher {
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let query = self.input.read(cx).value();
        let vaults = self.state.read(cx).known_vaults();
        Switcher::new(&vaults, &WAYS, &query, home.as_deref())
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let vaults = self.vaults(cx);
        let to = vaults.step(&vaults.marked(self.put.as_ref()), delta);
        if let Stop::Vault(path) = &to
            && let Some(at) = vaults.rows.iter().position(|row| row.path == *path)
        {
            self.scroll.scroll_to_item(at);
        }
        self.point_at(to, cx);
    }

    /// There is one mark for the keys and the pointer.
    fn point_at(&mut self, stop: Stop, cx: &mut Context<Self>) {
        if self.put.as_ref() != Some(&stop) {
            self.put = Some(stop);
            cx.notify();
        }
    }

    fn choose(&mut self, stop: Stop, window: &mut Window, cx: &mut Context<Self>) {
        // The shell draws this view, so it is told once this is over.
        let shell = self.shell.clone();
        window.defer(cx, move |window, cx| {
            let _ = shell.update(cx, |shell, cx| shell.choose_vault(stop, window, cx));
        });
    }

    fn row(&self, at: usize, row: &Row, marked: &Stop, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.ds().colors;
        let stands = match row.standing {
            VaultStanding::Shown => Some((FpIcon::Check, tr!("main.line.shown"))),
            VaultStanding::Unlocked => None,
            VaultStanding::Locked => Some((FpIcon::ChestShut, tr!("main.place.vault_locked"))),
        };
        let word = stands.as_ref().map(|(_, word)| word);
        let shared = row.shared.then(|| tr!("main.place.vault_shared"));
        let spoken: Vec<&str> = [Some(&row.name), shared.as_ref(), Some(&row.folder), word]
            .into_iter()
            .flatten()
            .map(|words| &**words)
            .collect();
        let spoken = spoken.join(", ");
        let words = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .child(div().truncate().child(row.name.clone()))
            .child(
                // Of a long path both ends say more than the middle.
                div()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_middle()
                    .text_style(TextStyle::Callout)
                    .text_color(colors.text_secondary.hsla)
                    .child(row.folder.clone()),
            );
        let sign = stands.map(|(sign, _)| {
            glyph(sign, IconSize::Standard16)
                .flex_none()
                .text_color(colors.text_secondary.hsla)
        });
        let stop = Stop::Vault(row.path.clone());
        let marked = *marked == stop;
        // By the vault and not by its place: a press that began on one never
        // ends on another that has moved into the row meanwhile.
        let id = SharedString::from(format!("vault-switcher-{}", row.path.display()));
        // Its mark stands in the middle of the column of the glyphs below.
        self.stop(id, stop, marked, spoken, cx)
            .debug_selector(move || format!("vault-switcher-row-{at}"))
            .h(u(VAULT_ROW))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_center()
                    .w(u(IconSize::Standard16.points()))
                    .child(VaultMark::of_vault(row.shared)),
            )
            .child(words)
            .children(sign)
            .into_any_element()
    }

    /// A way to a vault that is not in the list.
    fn way(
        &self,
        stop: Stop,
        icon: FpIcon,
        words: SharedString,
        marked: &Stop,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = cx.ds().colors.text_secondary.hsla;
        let id = match stop {
            Stop::NewVault => "vault-switcher-new",
            Stop::SharePoint => "vault-switcher-sharepoint",
            _ => "vault-switcher-file",
        };
        let marked = *marked == stop;
        self.stop(id, stop, marked, words.clone(), cx)
            .debug_selector(move || id.into())
            .h(u(dimension::HEIGHT_ACTION))
            .child(
                glyph(icon, IconSize::Standard16)
                    .flex_none()
                    .text_color(ink),
            )
            .child(div().flex_1().min_w(px(0.)).truncate().child(words))
            .into_any_element()
    }

    /// What every row is and does. The caller gives it its height and content.
    fn stop(
        &self,
        id: impl Into<gpui::ElementId>,
        stop: Stop,
        marked: bool,
        spoken: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let colors = cx.ds().colors;
        let (pointed, pressed, chosen) = (stop.clone(), stop.clone(), stop);
        div()
            .id(id)
            .role(Role::ListBoxOption)
            .aria_label(spoken)
            .aria_selected(marked)
            .when(marked, |this| this.aria_active_descendant())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(dimension::SPACE_12))
            .px(u(dimension::SPACE_12))
            .rounded(px(dimension::RADIUS_SM))
            .cursor_pointer()
            .text_style(TextStyle::Body)
            .text_color(colors.text_primary.hsla)
            .when(marked, |this| {
                this.bg(colors.action_selected_bg.hsla)
                    .child(edge(colors.row_selected_border.hsla))
            })
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                this.point_at(pointed.clone(), cx);
            }))
            .on_aid_action(accesskit::Action::Click, {
                let this = cx.weak_entity();
                move |window, cx| {
                    let stop = pressed.clone();
                    let _ = this.update(cx, |this, cx| this.choose(stop, window, cx));
                }
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.choose(chosen.clone(), window, cx);
            }))
    }
}

/// The edge of the marked row, which shows with increased contrast only.
fn edge(color: Hsla) -> Div {
    div()
        .absolute()
        .inset_0()
        .border_1()
        .border_color(color)
        .rounded(px(dimension::RADIUS_SM))
}

fn line(color: Hsla) -> Div {
    div()
        .flex_none()
        .h(px(1.))
        .mx(u(dimension::SPACE_12))
        .my(u(dimension::SPACE_6))
        .bg(color)
}

/// Instead of the vaults, when none fits what was typed.
fn nothing_found(color: Hsla) -> impl IntoElement {
    let words = tr!("switcher.nothing");
    div()
        .id("vault-switcher-nothing")
        .debug_selector(|| "vault-switcher-nothing".into())
        .role(Role::Label)
        .aria_value(words.clone())
        .flex()
        .flex_none()
        .items_center()
        .h(u(VAULT_ROW))
        .px(u(dimension::SPACE_12))
        .text_style(TextStyle::Body)
        .text_color(color)
        .child(words)
}

impl Render for VaultSwitcher {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.ds().colors;
        let vaults = self.vaults(cx);
        let marked = vaults.marked(self.put.as_ref());
        let searches = !self.input.read(cx).value().trim().is_empty();
        let rows: Vec<AnyElement> = vaults
            .rows
            .iter()
            .enumerate()
            .map(|(at, row)| self.row(at, row, &marked, cx))
            .collect();
        let ways: Vec<AnyElement> = [
            (Stop::NewVault, FpIcon::Plus, tr!("action.new_vault.label")),
            (
                Stop::OpenFile,
                FpIcon::File,
                tr!("action.open_vault_file.label"),
            ),
            (
                Stop::SharePoint,
                FpIcon::Cloud,
                tr!("action.add_sharepoint.label"),
            ),
        ]
        .into_iter()
        .map(|(stop, icon, words)| self.way(stop, icon, words, &marked, cx))
        .collect();
        let above = if !rows.is_empty() {
            let vaults = div()
                .id("vault-switcher-vaults")
                .flex()
                .flex_col()
                .min_h(px(0.))
                .max_h(u(VAULT_ROW * MOST_ROWS))
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .children(rows);
            Some(vaults.into_any_element())
        } else {
            searches.then(|| nothing_found(colors.text_secondary.hsla).into_any_element())
        };
        let apart = above.is_some().then(|| line(colors.border_separator.hsla));
        let name = tr!("switcher.name");
        let list = div()
            .id("vault-switcher-list")
            .role(Role::ListBox)
            .aria_label(name.clone())
            .flex()
            .flex_col()
            .min_h(px(0.))
            .p(u(dimension::SPACE_6))
            .children(above)
            .children(apart)
            .children(ways);
        let card = div()
            .id("vault-switcher")
            .debug_selector(|| "vault-switcher".into())
            .role(Role::Dialog)
            .aria_label(name)
            .key_context(SWITCHER_CONTEXT)
            .on_action(cx.listener(|this, _: &SwitcherUp, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &SwitcherDown, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &SwitcherChoose, window, cx| {
                // A Return that is still held from before chooses nothing.
                if !key_repeat::is_a_repeat() {
                    let marked = this.vaults(cx).marked(this.put.as_ref());
                    this.choose(marked, window, cx);
                }
            }))
            .flex()
            .flex_col()
            .w(u(WIDTH))
            .max_w_full()
            .max_h_full()
            .overflow_hidden()
            .rounded(px(dimension::RADIUS_LG))
            .bg(colors.bg_elevated.hsla)
            .shadow(box_shadows(&colors.raised))
            // A click on the card is not one next to it, and leaves the
            // keyboard in the field.
            .occlude()
            .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                window.prevent_default();
            })
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(SearchLine::new(
                "vault-switcher-search",
                &self.input,
                tr!("switcher.search"),
            ))
            .child(list);
        div()
            .id("vault-switcher-scrim")
            .absolute()
            .inset_0()
            .flex()
            .items_start()
            .justify_center()
            .pt(u(ABOVE))
            .px(u(dimension::SPACE_24))
            .pb(u(dimension::SPACE_24))
            .bg(colors.scrim.hsla)
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.state.update(cx, |state, cx| {
                    let _ = state.close_overlay(cx);
                });
            }))
            .child(card.focus_trap("vault-switcher-focus", &self.focus))
    }
}
