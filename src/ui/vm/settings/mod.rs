//! What the settings show about a vault: the page of each one, and Touch ID
//! on the page Locking and copying. Nothing here draws.
//!
//! [`vault::Facts::read`] and [`touch_id::Facts::read`] take what the app
//! knows, and the functions of `Facts` make rows, sentences and buttons of it,
//! so the rules can be read in the tests. One holds for all of them: a
//! sentence that would not be true is not shown.

pub mod new_password;
pub mod touch_id;
pub mod vault;

use gpui::{App, SharedString};

/// Sentences one after the other, for one text below a row.
fn say(sentences: impl IntoIterator<Item = SharedString>) -> SharedString {
    let sentences: Vec<String> = sentences.into_iter().map(Into::into).collect();
    sentences.join(" ").into()
}

/// The same for a text that is not there without a sentence.
fn say_if_any(sentences: impl IntoIterator<Item = SharedString>) -> Option<SharedString> {
    let said = say(sentences);
    (!said.is_empty()).then_some(said)
}

/// Changes a setting of the app and writes it to disk.
fn set(change: impl FnOnce(&mut crate::app::AppSettings), cx: &mut App) {
    crate::app::services::settings::SettingsStore::handle(cx)
        .update(cx, |settings, cx| settings.update(change, cx));
}
