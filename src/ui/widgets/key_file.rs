//! The key file on a lock screen. The one of the main window and the one of the
//! first start ask for it, name it and offer the ways on from it in the same
//! words and in the same order.
//!
//! It is chosen in the dialog of macOS. Its path is never typed: nobody knows
//! one by heart, and one letter too few looks like a file that is gone.

use std::path::{Path, PathBuf};

use gpui::{
    AnyElement, App, Div, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, SharedString, Styled as _, div,
};

use crate::tr;
use crate::ui::ds::components::{NoteTone, field_extra, field_note};
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::panel::display_untrusted;

/// Asks macOS for a key file. Nothing comes from somebody who closes the dialog
/// without one. The window behind the dialog goes on, so whoever asks has to
/// see whether the answer still has something to be for.
pub(crate) fn ask_for_key_file(cx: &App) -> impl Future<Output = Option<PathBuf>> + use<> {
    let files = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(tr!("start.place.other.choose")),
    });
    async move { files.await.ok()?.ok()??.into_iter().next() }
}

/// What stands below the password about the key file that goes with it: its
/// name, and why it does not do.
pub(crate) fn key_file_notes(
    file: Option<&Path>,
    wrong: Option<SharedString>,
    cx: &App,
) -> impl IntoIterator<Item = AnyElement> {
    let name = file.map(|file| {
        let name = display_untrusted(&file.file_name().unwrap_or_default().to_string_lossy());
        let name = tr!("lock.key_file.name", name = name);
        let place = display_untrusted(&file.to_string_lossy());
        div()
            .debug_selector(|| "key-file-name".into())
            .child(field_extra("key-file-name", FpIcon::Key, name, place, cx))
            .into_any_element()
    });
    let wrong = wrong.map(|wrong| {
        div()
            .debug_selector(|| "key-file-wrong".into())
            .child(field_note("key-file-wrong", NoteTone::Error, wrong, cx))
            .into_any_element()
    });
    name.into_iter().chain(wrong)
}

/// The two ways on from a key file that is named, to another one and without
/// it, in one row while there is room.
pub(crate) fn ways_on(another: impl IntoElement, without: impl IntoElement) -> Div {
    div()
        .debug_selector(|| "key-file-ways".into())
        .flex()
        .flex_wrap()
        .max_w_full()
        .justify_center()
        .gap(u(dimension::SPACE_4))
        .child(another)
        .child(without)
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, px};

    use super::*;
    use crate::ui::ds::components::probe;

    /// Where one row is too short for the two, each of them stands in the
    /// middle of its own, as everything else on a lock screen.
    #[gpui::test]
    fn two_rows_are_both_in_the_middle(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |_, _| {
            let way = |name: &'static str, width: f32| {
                div()
                    .debug_selector(move || name.into())
                    .w(px(width))
                    .h(px(20.))
            };
            let ways = ways_on(way("another", 180.), way("without", 120.));
            div().w(px(200.)).child(ways).into_any_element()
        });
        let [all, another, without] =
            ["key-file-ways", "another", "without"].map(|part| cx.debug_bounds(part).expect(part));
        assert!(
            without.top() > another.bottom(),
            "there is no room for one row"
        );
        assert_eq!(another.center().x, all.center().x);
        assert_eq!(without.center().x, all.center().x);
    }
}
