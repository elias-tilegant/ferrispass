//! The ways out of the editor.
//!
//! Whoever wants to go elsewhere says what they want to do then, and it is
//! done once nothing can be lost any more: at once, after the question in the
//! bar, or after a save that got into the file.

use gpui::{Action, App, Context, Window};

use super::{Editor, MainView};
use crate::app::EditorDiscard;

/// What somebody wants to do once the editor is closed.
pub(super) type Then = Box<dyn FnOnce(&mut MainView, &mut Window, &mut Context<MainView>)>;

impl MainView {
    /// Closes the editor and then does `then`. With changes that would be
    /// lost it asks first, in the bar over the form.
    pub(in crate::ui::windows::main) fn leave_then(
        &mut self,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.would_lose(window, cx) {
            self.ask_first(Box::new(then), window, cx);
            return;
        }
        if self.editor.is_some() {
            self.close_editor(window, cx);
        }
        then(self, window, cx);
    }

    /// Escape, and "Cancel" in the bar: back to the page.
    pub(in crate::ui::windows::main) fn leave_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_then(Self::back_to_reading, window, cx);
    }

    fn back_to_reading(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.take_focus(window, cx);
    }

    fn would_lose(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.editor.as_mut().is_some_and(|editor| {
            editor.take_all(window, cx);
            editor.would_lose()
        })
    }

    fn ask_first(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menu(window, cx);
        self.close_list(false, window, cx);
        if let Some(editor) = &mut self.editor {
            editor.asks = Some(then);
            window.focus(&editor.focus.keep, cx);
        }
        self.draw_page(cx);
    }

    /// The form takes the keyboard, if there is one: the field somebody was in
    /// last, or the question in the bar.
    pub(in crate::ui::windows::main) fn focus_the_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = &mut self.editor else {
            return false;
        };
        if editor.asks.is_some() {
            window.focus(&editor.focus.keep, cx);
        } else {
            editor.go_to_the_last(window, cx);
        }
        true
    }

    /// Whether the bar asks if the changes are to be saved first.
    pub(in crate::ui::windows::main) fn asks_to_save(&self) -> bool {
        let editor = self.editor.as_ref();
        editor.is_some_and(|editor| editor.asks.is_some())
    }

    /// "Keep editing": the cursor goes back to where it was, or to the name.
    pub(in crate::ui::windows::main) fn keep_editing(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        editor.asks = None;
        editor.go_to_the_last(window, cx);
        self.draw_page(cx);
    }

    /// "Discard": form and vault are as the file is, and the editor closes.
    pub(in crate::ui::windows::main) fn discard_changes(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let done = self.state.update(cx, |state, cx| {
            state.discard_editor(&mut editor.session, cx)
        });
        let words = match done {
            Ok(EditorDiscard::Done) => None,
            Ok(EditorDiscard::ButTheFolder(words)) => Some(words),
            // A save is on its way, and nobody knows yet what the file will
            // have. The question stays.
            Ok(EditorDiscard::StillSaving) => return,
            Ok(EditorDiscard::OtherVault) => {
                self.close_editor(window, cx);
                return;
            }
            Err(error) => {
                editor.asks = None;
                editor.refused = Some(editor.why_not(&error));
                self.draw_page(cx);
                return;
            }
        };
        let then = editor.asks.take();
        self.close_editor(window, cx);
        match then {
            Some(then) => then(self, window, cx),
            None => self.back_to_reading(window, cx),
        }
        if let Some(words) = words {
            self.say(words, cx);
        }
    }

    /// "Close" after a failed save: the changes stay in the open vault, and
    /// the page says that they are not in the file.
    pub(super) fn close_unsaved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_then(Self::back_to_reading, window, cx);
    }

    /// A command that takes the vault from the screen. With changes that would
    /// be lost it waits for the answer, and runs again after it.
    pub(in crate::ui::windows::main) fn holds_command(
        &mut self,
        command: &dyn Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.would_lose(window, cx) {
            return false;
        }
        let command = command.boxed_clone();
        let again = move |_: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            window.dispatch_action(command, cx);
        };
        self.ask_first(Box::new(again), window, cx);
        true
    }

    /// The same for what comes from outside the window, such as Quit in the
    /// menu bar. What lies over the editor closes, or nobody could see the
    /// question.
    pub(crate) fn holds_back(&mut self, then: fn(&mut App), cx: &mut Context<Self>) -> bool {
        if !self.has_unsaved_entry() {
            return false;
        }
        let window = self.window;
        cx.spawn(async move |view, cx| {
            let _ = window.update(cx, |_, window, cx| {
                let _ = view.update(cx, |main, cx| {
                    if main.covered {
                        main.state.update(cx, |state, cx| {
                            let _ = state.close_overlay(cx);
                        });
                    }
                    let after = move |_: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                        cx.defer(then);
                    };
                    main.leave_then(after, window, cx);
                });
            });
        })
        .detach();
        true
    }

    /// Whether a lock would throw away something that somebody typed.
    pub(crate) fn has_unsaved_entry(&self) -> bool {
        let editor = self.editor.as_ref();
        editor.is_some_and(Editor::would_lose)
    }
}
