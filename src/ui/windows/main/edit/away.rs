//! The editor while its vault is locked.
//!
//! A lock closes the editor. What was typed in it is sealed by the state right
//! before that, and once the vault is unlocked again an editor opens with it as
//! it was. How it is sealed is in `keepass::draft_key`.

use gpui::{App, Context, Window};

use super::{Editor, Key, MainView};
use crate::app::editor::Draft;
use crate::ui::vm::main::EntryKey;

impl Editor {
    /// Puts into the form what stands in the inputs, half of a letter too. The
    /// inputs stay as they are: they go with the lock, and the window can be in
    /// the middle of something else.
    pub(super) fn take_all_for_a_lock(&mut self, cx: &App) {
        let typed = self.boxes.iter().filter(|field| field.is_typed_in(cx));
        let typed: Vec<_> = typed
            .map(|field| (field.key.clone(), field.means(cx)))
            .collect();
        for (key, text) in typed {
            if *self.text(&key) != *text {
                self.write(&key, &text);
                self.touched = true;
            }
        }
    }
}

impl MainView {
    /// Hands over what would be lost with the editor, right before a lock. Not
    /// from inside a change of the state.
    pub(crate) fn put_the_draft_away(&mut self, cx: &mut Context<Self>) {
        // The editor is still here after a lock in the same update.
        let (_, is_open) = self.state.read(cx).vault_on_screen();
        let Some(editor) = self.editor.as_mut().filter(|_| is_open) else {
            return;
        };
        editor.take_all_for_a_lock(cx);
        if editor.would_lose(self.state.read(cx)) {
            self.state.update(cx, |state, _| {
                state.keep_draft(&editor.session, &editor.odd_date);
            });
        }
    }

    /// Opens an editor with what was in one when the vault was locked. While
    /// another entry is edited or a dialog lies over the window it goes on
    /// waiting, and so it does while nobody is in this window: the vault can have
    /// been unlocked in quick access. The keyboard goes to the first change,
    /// unless somebody writes something else already.
    pub(in crate::ui::windows::main) fn bring_back_the_draft(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(vault) = self.session else {
            return;
        };
        if self.editor.is_some() || self.covered || !window.is_window_active() {
            return;
        }
        let draft = self
            .state
            .update(cx, |state, cx| state.bring_back_a_draft(cx));
        let Some(Draft { session, odd_date }) = draft else {
            return;
        };
        let writes = self.naming.is_some() || self.search_has_focus(window, cx);
        let keyboard = window.focused(cx).filter(|_| writes);
        // Closing the editor leads to the page of this entry, if there is one.
        if let Some(id) = session.entry_id() {
            self.vm.pick(&EntryKey::new(vault.session(), id));
        }
        self.begin(session, window, cx);
        let Some(editor) = &mut self.editor else {
            return;
        };
        editor.touched = true;
        editor.odd_date = odd_date;
        // Only now the form has a line for a date nobody can read.
        self.lay_out_form(window, cx);
        let Some(editor) = &mut self.editor else {
            return;
        };
        let changes = editor.changes();
        let changed: Vec<_> = (changes.iter())
            .filter_map(|field| editor.key_of(field))
            .collect();
        let own: Vec<_> = editor.own.iter().map(|own| own.number).collect();
        // Whoever comes back reads what is wrong. They have left every field.
        for key in changed
            .iter()
            .cloned()
            .chain(own.into_iter().map(Key::OwnName))
        {
            editor.judge(&key);
        }
        let first = changed.into_iter().next();
        match (keyboard, first) {
            (Some(keyboard), _) => window.focus(&keyboard, cx),
            (None, Some(first)) => self.go_to_field(&first, window, cx),
            (None, None) => {}
        }
        self.draw_all(cx);
    }
}
