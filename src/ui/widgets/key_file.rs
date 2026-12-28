//! The key file on a lock screen. The one of the main window and the one of the
//! first start ask for it, name it and offer the ways on from it in the same
//! words and in the same order.
//!
//! It is chosen in the dialog of macOS. Its path is never typed: nobody knows
//! one by heart, and one letter too few looks like a file that is gone.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Div, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, SharedString, Styled as _, Task, Window, div,
};

use crate::platform::open_panel::OpenPanel;
use crate::tr;
use crate::ui::ds::components::{NoteTone, field_extra, field_note};
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::panel::display_untrusted;

/// How often a dialog that is to close and is not there yet is looked for again,
/// and how long after the last time: for two seconds in all.
const LOOKS: usize = 10;
const BETWEEN_LOOKS: Duration = Duration::from_millis(200);

thread_local! {
    /// How many dialogs were asked for. They all have the same word on their
    /// button, so nobody who looks for an older one can tell it from a newer one.
    static ASKED: Cell<usize> = const { Cell::new(0) };
}

/// A key file that is on its way to a lock screen: macOS asks for it, or one was
/// dropped and has to be looked at.
///
/// A screen keeps one of these at most, so what somebody does last counts. With
/// this goes the answer, and a dialog that is still open closes. The window behind
/// it goes on, so whoever gets the answer sees whether it still has something to be
/// for.
pub(crate) struct KeyFileOnItsWay {
    dialog: Dialog,
    app: AsyncApp,
    _answer: Task<()>,
}

/// The dialog of macOS that asks for a key file, as far as FerrisPass knows it.
#[derive(Clone, Default)]
struct Dialog(Rc<RefCell<Asks>>);

#[derive(Default)]
enum Asks {
    /// None was opened, or it has been answered and closes by itself.
    #[default]
    Nothing,
    /// One waits for its answer, with this word on its button.
    With(SharedString, Option<OpenPanel>),
}

impl Dialog {
    fn waits(&self) -> bool {
        matches!(*self.0.borrow(), Asks::With(..))
    }

    /// The dialog while it waits for its answer. Another process of macOS draws it,
    /// and nobody promises when AppKit calls it visible. So whoever needs it looks
    /// again if it was not there before.
    fn find(&self) -> Option<OpenPanel> {
        let mut asks = self.0.borrow_mut();
        let Asks::With(word, panel) = &mut *asks else {
            return None;
        };
        if !panel.as_ref().is_some_and(OpenPanel::is_there) {
            *panel = OpenPanel::that_says(word);
        }
        panel.clone()
    }
}

impl KeyFileOnItsWay {
    /// Asks macOS for one. `None` comes from somebody who closes the dialog
    /// without a file.
    pub fn asked_for<V: 'static>(
        window: &Window,
        cx: &mut Context<V>,
        then: impl FnOnce(&mut V, Option<PathBuf>, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        ASKED.set(ASKED.get() + 1);
        let choose = tr!("start.place.other.choose");
        let files = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(choose.clone()),
        });
        let dialog = Dialog(Rc::new(RefCell::new(Asks::With(choose, None))));
        let app = cx.to_async();
        let its_dialog = dialog.clone();
        let answer = cx.spawn_in(window, async move |view, cx| {
            // GPUI opens it in a turn of its own, which comes before this one. It
            // has the keyboard now, which tells it from one of another window.
            its_dialog.find();
            let files = files.await.ok().and_then(Result::ok).flatten();
            its_dialog.0.take();
            let file = files.and_then(|files| files.into_iter().next());
            let _ = view.update_in(cx, |view, window, cx| then(view, file, window, cx));
        });
        Self {
            dialog,
            app,
            _answer: answer,
        }
    }

    /// Looks whether `file` can be one. `None` comes for a folder: a document of
    /// Keynote can be one that is called "Haus.key". The disk may not answer, so
    /// nobody waits for it.
    pub fn dropped<V: 'static>(
        file: PathBuf,
        window: &Window,
        cx: &mut Context<V>,
        then: impl FnOnce(&mut V, Option<PathBuf>, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        let look = cx.background_spawn(async move { file.is_file().then_some(file) });
        let app = cx.to_async();
        let answer = cx.spawn_in(window, async move |view, cx| {
            let file = look.await;
            let _ = view.update_in(cx, |view, window, cx| then(view, file, window, cx));
        });
        Self {
            dialog: Dialog::default(),
            app,
            _answer: answer,
        }
    }

    /// Brings the dialog back in front, which can lie behind the window. `false`
    /// if none waits for an answer: the caller opens one then.
    ///
    /// One that cannot be found is still open as long as its answer is missing, and
    /// it comes up in front by itself: a second one beside it would leave a dialog
    /// on the screen whose file goes nowhere and that nobody closes.
    pub fn comes_to_the_front(&self) -> bool {
        if let Some(dialog) = self.dialog.find() {
            // Not in the middle of an update of the app.
            (self.app)
                .spawn(async move |_| dialog.to_the_front())
                .detach();
        }
        self.dialog.waits()
    }
}

impl Drop for KeyFileOnItsWay {
    /// Closes a dialog that still waits for its answer. Somebody can be quicker than
    /// macOS, which has not shown it yet then: it would come up later, and its file
    /// would go nowhere. So it is looked for again for a short time.
    fn drop(&mut self) {
        if !self.dialog.waits() {
            return;
        }
        let (dialog, asked) = (self.dialog.clone(), ASKED.get());
        let mut found = dialog.find();
        let closes = async move |cx: &mut AsyncApp| {
            for _ in 0..LOOKS {
                if found.is_some() {
                    break;
                }
                cx.background_executor().timer(BETWEEN_LOOKS).await;
                // What is found from now on may be the new one.
                if ASKED.get() != asked {
                    return;
                }
                found = dialog.find();
            }
            if let Some(dialog) = found {
                dialog.close();
            }
        };
        self.app.spawn(closes).detach();
    }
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
