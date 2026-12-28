//! A file from the Finder that is held over the window. An area says what
//! letting go does, over the sheet or in the place of the lock screen. The
//! page below stays as it is, with everything typed.
//!
//! There is none where letting go would mean something else first: under a
//! dialog, beside the form of an entry, and while a vault opens or a lock
//! waits.

use gpui::{AnyElement, DispatchPhase, DragMoveEvent, ExternalPaths, FileDropEvent, canvas};

use super::*;
use crate::app::VaultStatus;
use crate::app::services::incoming;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::main_window::GROUND_MARGIN;
use crate::ui::ds::typography::u;
use crate::ui::windows::held_file::{HeldFile, key_file_among};
use crate::ui::windows::main::STRIP;

impl AppShell {
    /// Whether letting go opens the file, and nothing else comes before that.
    fn takes_a_held_file(&self, cx: &App) -> bool {
        let state = self.state.read(cx);
        !self.is_covered(cx)
            && match state.vault_status() {
                VaultStatus::Open { .. } => !self.main_view.read(cx).is_editing(),
                VaultStatus::AwaitingPassword { .. } => true,
                _ => false,
            }
    }

    fn hold_files(
        &mut self,
        moved: &DragMoveEvent<ExternalPaths>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.takes_a_held_file(cx) {
            return;
        }
        let asks = self.takes_a_key_file(window, cx);
        let held = Some(HeldFile::of(moved.drag(cx), asks));
        if self.held_file != held {
            self.held_file = held;
            cx.notify();
        }
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if self.held_file.take().is_some() {
            cx.notify();
        }
    }

    fn drop_files(&mut self, files: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        self.let_go(cx);
        if let Some(file) = key_file_among(files)
            && self.takes_a_key_file(window, cx)
        {
            self.use_key_file(Some(file.clone()), window, cx);
        } else if let Some(file) = incoming::one_of(files.paths()) {
            self.open_vault_from_outside(file.clone(), window, cx);
        }
    }

    /// The root of the window with what a file over it does.
    pub(super) fn with_held_files(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        root.on_drag_move(cx.listener(Self::hold_files))
            .on_drop(cx.listener(Self::drop_files))
    }

    /// The file is over the window no longer. It may be over another one of
    /// FerrisPass at once, so whether there is one in the air does not tell.
    pub(super) fn note_files_leaving(shell: Entity<Self>) -> impl gpui::IntoElement {
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                window.on_mouse_event(move |event: &FileDropEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && matches!(event, FileDropEvent::Exited) {
                        shell.update(cx, |shell, cx| shell.let_go(cx));
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    /// What is held over the window, for one drawing of it. What lies there now
    /// may take no file any more.
    pub(super) fn file_in_the_air(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<HeldFile> {
        let held = self.held_file.clone()?;
        if cx.has_active_drag() && self.takes_a_held_file(cx) {
            return Some(held);
        }
        cx.defer_in(window, |shell, _, cx| shell.let_go(cx));
        None
    }

    /// The area in the place of the lock screen, below the strip with the
    /// buttons of the window.
    pub(super) fn over_the_lock_screen(held: &HeldFile, cx: &App) -> AnyElement {
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .bg(cx.ds().colors.bg_window.hsla)
            .child(div().flex_none().h(u(STRIP)))
            .child(
                (div().flex_1().min_h(px(0.)))
                    .mx(px(GROUND_MARGIN))
                    .mb(px(GROUND_MARGIN))
                    .child(held.area()),
            )
            .into_any_element()
    }
}
