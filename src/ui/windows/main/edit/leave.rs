//! The ways out of the editor.
//!
//! Whoever wants to go elsewhere says what they want to do then, and it is
//! done once nothing can be lost any more: at once, after the question in the
//! bar, or after a save that got into the file.

use gpui::{App, Context, Window};

use super::MainView;
use crate::app::EditorDiscard;
use crate::app::read::VaultSession;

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

    /// Escape, and "Cancel" in the bar: back to the page. So does "Close"
    /// after a save that failed: the changes stay in the open vault, and the
    /// page says that they are not in the file.
    pub(super) fn leave_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_then(Self::back_to_reading, window, cx);
    }

    pub(super) fn back_to_reading(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.take_focus(window, cx);
    }

    fn would_lose(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.editor.as_mut().is_some_and(|editor| {
            editor.take_all(window, cx);
            editor.would_lose(self.state.read(cx))
        })
    }

    /// What lies over the form closes, or nobody could see the question.
    fn ask_first(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        if self.covered {
            self.state.update(cx, |state, cx| {
                let _ = state.close_overlay(cx);
            });
        }
        self.close_menu(window, cx);
        self.close_list(false, window, cx);
        if let Some(editor) = &mut self.editor {
            editor.asks = Some(then);
            editor.asks_about_the_rest = editor.is_on_its_way();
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
        // What was in front may be gone since the last frame.
        self.look_at_the_cover(window);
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
    pub(super) fn keep_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        editor.stays();
        editor.go_to_the_last(window, cx);
        self.draw_page(cx);
    }

    /// The question on leaving is answered and goes. They get where they want
    /// to once the file has what is on its way. Until then the keyboard is on
    /// "Save", for a save that fails.
    pub(super) fn leaves_after_the_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        editor.then = editor.asks.take();
        let was_asked = editor.focus.keep.is_focused(window);
        if editor.then.is_some() && (was_asked || editor.cursor.is_none()) {
            window.focus(&editor.focus.save, cx);
        }
    }

    /// "Discard": form and vault are as the file is, and the editor closes.
    /// During a save only what was typed since goes. What was saved is on its
    /// way, and the form keeps it until the file has it.
    pub(super) fn discard_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let done = self.state.update(cx, |state, cx| {
            state.discard_editor(&mut editor.session, cx)
        });
        let words = match done {
            Ok(EditorDiscard::Done) => None,
            Ok(EditorDiscard::ButTheFolder(words)) => Some(words),
            Ok(EditorDiscard::StillSaving) => {
                editor.touched = false;
                editor.odd_date = None;
                editor.before_roll = None;
                self.leaves_after_the_save(window, cx);
                self.lay_out_form(window, cx);
                return;
            }
            Ok(EditorDiscard::OtherVault) => {
                self.close_editor(window, cx);
                return;
            }
            Err(error) => {
                self.refuse(&error, window, cx);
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

    /// The gate for what takes the vault from the screen, whether it comes
    /// from this window or from the menu bar. With changes that would be lost
    /// it waits for the answer, and `then` runs after it.
    pub(crate) fn holds_back(
        &mut self,
        then: impl FnOnce(&mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.has_unsaved_entry(cx) {
            return false;
        }
        let window = self.window;
        cx.spawn(async move |view, cx| {
            let _ = window.update(cx, |_, window, cx| {
                let _ = view.update(cx, |main, cx| {
                    let after =
                        move |main: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                            // What had the keyboard went with the editor, and a
                            // command begins where that is.
                            window.focus(&main.host.focus, cx);
                            cx.defer(then);
                            // It may have shown nothing. Then the list has
                            // the keyboard, as it does after Escape.
                            cx.defer_in(window, |main, window, cx| {
                                if main.host.focus.is_focused(window) {
                                    main.take_focus(window, cx);
                                }
                            });
                        };
                    main.leave_then(after, window, cx);
                });
            });
        })
        .detach();
        true
    }

    /// Whether a lock would throw away something that somebody typed, if only
    /// half of a letter. The state asks this while it is changed, so nothing
    /// here may read it.
    pub(crate) fn has_unsaved_entry(&self, cx: &App) -> bool {
        self.unsaved_entry(cx).is_some()
    }

    /// The vault that somebody typed it into.
    pub(crate) fn unsaved_entry(&self, cx: &App) -> Option<VaultSession> {
        let editor = self.editor.as_ref()?;
        let typed = editor.may_lose() || editor.boxes.iter().any(|field| field.is_typed_in(cx));
        typed.then(|| VaultSession::of(&editor.session))
    }
}
