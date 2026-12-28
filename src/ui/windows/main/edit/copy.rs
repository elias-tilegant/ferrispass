//! Copying a secret out of the form, as it stands there now.
//!
//! A new password has to be where somebody signs in with it before it is saved
//! here. If it is not taken there, the vault still has the one that counts. So the
//! form gives it away before that, and also while it is hidden. It goes the way of
//! every secret, through the service that clears it.
//!
//! The key for one-time codes stays in: the page of an entry does not give it away
//! either.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use gpui::{Context, SharedString, Window};
use rand::TryRngCore as _;
use rand::rngs::OsRng;
use zeroize::Zeroizing;

use super::{Editor, Key, MainView};
use crate::app::editor::{EditKind, FormField};
use crate::app::kinds::{KEY_CVV, KEY_PIN};
use crate::app::registry::{self, CommandId, SelectedKind};
use crate::keepass::EntryField;
use crate::tr;
use crate::ui::vm::main::field_name;
use crate::ui::vm::panel::{PanelError, Value};
use crate::ui::windows::main::copy::Face;

/// Where in the form a copy is from.
#[derive(Clone, PartialEq, Eq)]
pub(in crate::ui::windows::main) struct InForm {
    field: Key,
    /// A number for the value. With another value in the field, the field says
    /// nothing of the copy.
    value: u64,
}

/// What a form makes the numbers of its values with.
///
/// The window keeps the number of the last copy longer than the form is there, also
/// behind a lock. Nobody can try passwords against it without this key, which is
/// random, belongs to one form and is wiped with it. A `RandomState` would not do:
/// all of one thread have the same key but for a count, so the next one tells what
/// the one before was. It is a `Vec` because a move of the form would leave a copy
/// of an array behind.
pub(super) struct NumberKey(Zeroizing<Vec<u8>>);

impl NumberKey {
    pub(super) fn new() -> Self {
        let mut key = Zeroizing::new(vec![0; 32]);
        OsRng
            .try_fill_bytes(&mut key)
            .expect("the operating system hands out random bytes");
        Self(key)
    }

    /// A number that tells whether a value is still the same, without the value.
    fn number_of(&self, value: &str) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.0.hash(&mut hasher);
        value.hash(&mut hasher);
        hasher.finish()
    }
}

impl Editor {
    /// Whether the form gives away what is in a field.
    pub(super) fn copies(&self, key: &Key) -> bool {
        *key != EntryField::OneTimeCode.into()
            && self.is_secret(key)
            && !self.text(key).trim().is_empty()
    }

    fn in_form(&self, key: &Key) -> InForm {
        InForm {
            field: key.clone(),
            value: self.number_key.number_of(&self.text(key)),
        }
    }

    /// Whether "Discard" would leave a password nowhere that may count elsewhere by
    /// now: it was copied from here, and the file does not have it. The clipboard
    /// can be empty again.
    ///
    /// For somebody on the way out it takes only what was typed since the last save.
    /// What was saved stays in the vault then, also if the file does not have it.
    pub(super) fn discards_the_only_copy(&self) -> bool {
        let typed = self.session.password_not_in_file();
        let waits = self.session.password_that_waits();
        let goes = match self.asks {
            Some(_) => [typed.filter(|_| typed != waits), None],
            None => [typed, waits],
        };
        goes.into_iter().flatten().any(|password| {
            let number = self.number_key.number_of(password);
            self.copied_unsaved.contains(&number)
        })
    }

    fn name_of(&self, key: &Key) -> SharedString {
        self.find(key).map_or_else(
            || tr!("editor.label.password"),
            |shown| match shown.number {
                Some(_) => field_name(&shown.slot.label),
                None => shown.slot.label.clone().into(),
            },
        )
    }

    /// What ⇧⌘C means in this form: on a card it stands for its PIN, as on its page.
    pub(super) fn meant_by_keys(&self) -> Key {
        let extra = |name: &str| Key::from(EntryField::Extra(name.into()));
        let pin = extra(KEY_PIN);
        if self.session.kind() != EditKind::Card {
            return EntryField::Password.into();
        }
        let card = SelectedKind::Card {
            pin: self.copies(&pin),
            security_code: self.copies(&extra(KEY_CVV)),
        };
        match registry::by_the_same_keys(CommandId::ENTRY_COPY_PASSWORD, card) {
            CommandId::ENTRY_COPY_PIN => pin,
            _ => EntryField::Password.into(),
        }
    }
}

impl MainView {
    /// Whether the clipboard has what is in this field now.
    pub(super) fn has_copied(&self, editor: &Editor, key: &Key) -> bool {
        let copied = self.copied.as_ref().and_then(|copied| copied.form.as_ref());
        copied.is_some_and(|copied| copied.field == *key && *copied == editor.in_form(key))
            && matches!(self.face, Face::Running(_) | Face::Kept)
    }

    /// ⇧⌘C in the form.
    pub(in crate::ui::windows::main) fn copy_in_form_by_key(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.form_at_hand(window, cx) else {
            return;
        };
        let key = editor.meant_by_keys();
        self.copy_in_form(&key, window, cx);
    }

    /// Copies what is in a field of the form, and what a save would take from it:
    /// an accent that still waits for its letter counts for both.
    pub(super) fn copy_in_form(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_waiting(cx);
        self.leave_news(cx);
        let is_password = *key == Key::Field(FormField::from(EntryField::Password));
        self.draw_page(cx);
        let Some(editor) = self.form_at_hand(window, cx) else {
            return;
        };
        let label = editor.name_of(key);
        if !editor.copies(key) {
            let words = match is_password {
                true => PanelError::NothingToCopy(Value::Password).text(),
                false => tr!("main.field.nothing_to_copy", field = label),
            };
            self.say(words, cx);
            return;
        }
        let (value, from) = (editor.text(key), editor.in_form(key));
        let entry = editor.entry.clone();
        let is_new = is_password && editor.session.password_not_in_file().is_some();
        let number = from.value;
        if self.write_from_form(entry, from, label, value, cx)
            && is_new
            && let Some(editor) = &mut self.editor
        {
            editor.copied_unsaved.push(number);
        }
    }
}
