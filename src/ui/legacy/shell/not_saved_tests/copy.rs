//! "Save an encrypted copy…" from the press to the way on, with a panel that is
//! none.

use std::path::Path;

use super::*;
use crate::app::services::save_file::system::{SavePanel, one_came_up, panel};
use crate::tp;

impl Bench {
    /// Another program has put something else in the place of the file, and
    /// the sheet is open.
    fn cannot_be_saved(&self, cx: &mut TestAppContext) {
        self.pretend(SaveTrouble::ChangedElsewhere, cx);
        self.press_help(cx);
    }

    fn asks_for_a_place(&self, cx: &mut TestAppContext) -> SavePanel {
        self.press(&tr!("save.copy.button"), cx);
        panel().expect("the panel")
    }

    fn place(&self, file: &str) -> PathBuf {
        self.path.with_file_name(file)
    }

    fn sheet_says(&self, words: &str, cx: &mut TestAppContext) -> bool {
        let heard = heard::again(&mut VisualTestContext::from_window(self.main, cx));
        let read = self.snapshots(cx);
        let read = read.iter().filter_map(ElementSnapshot::value);
        let mut all = heard.iter().map(|node| &*node.value).chain(read);
        all.any(|value| value.contains(words))
    }

    fn lock_screen<R>(&self, cx: &mut TestAppContext, read: impl FnOnce(WaitingLock) -> R) -> R {
        let waits = cx.update(|cx| {
            crate::app::with_shared_shell(cx, |shell, cx| shell.waiting_lock(cx)).flatten()
        });
        read(waits.expect("the lock waits"))
    }
}

fn answers(asks: &SavePanel, place: Option<&Path>, cx: &mut TestAppContext) {
    asks.answer(place.map(Path::to_path_buf));
    cx.run_until_parked();
}

/// Return asks for a place, and the copy that comes of it is a vault with the
/// change. The sheet stays and says where it is, the vault is as little saved
/// as before, and its file is not touched. Then Return closes the sheet.
#[gpui::test]
fn the_changes_leave_in_a_copy(cx: &mut TestAppContext) {
    let app = bench(cx);
    let theirs = fs::read(&app.away).expect("the file");
    app.cannot_be_saved(cx);
    app.key("enter", cx);
    let asks = panel().expect("Return asks for a place");
    assert!(asks.name.starts_with("Work 20") && asks.name.ends_with(".kdbx"));
    let place = app.place("Work copy.kdbx");
    answers(&asks, Some(&place), cx);

    assert_eq!(read(&place), [one("Bank", "ours")]);
    assert!(app.is_open(cx), "it says what comes next");
    assert!(app.sheet_says("Work copy.kdbx", cx));
    assert!(app.sheet_says(&tr!("save.next.copied"), cx));
    assert_eq!(app.trouble(cx), Some(SaveTrouble::ChangedElsewhere));
    assert!(!app.path.exists());
    assert_eq!(fs::read(&app.away).expect("the file"), theirs);
    app.key("enter", cx);
    assert!(!app.is_open(cx) && panel().is_none());

    // The next change is not in it, and the sheet and Return go by that.
    app.edit("later", cx);
    app.press_help(cx);
    assert!(app.sheet_says(&tr!("save.copy.changed_since"), cx));
    app.key("enter", cx);
    answers(&panel().expect("the panel"), None, cx);
    assert!(app.sheet_says(&tr!("save.copy.changed_since"), cx));
}

/// The one way out that loses something says that nothing is lost, and does not
/// once something is in no copy. What was discarded is still in the copy.
#[gpui::test]
fn the_lock_screen_names_the_copy(cx: &mut TestAppContext) {
    use crate::ui::vm::lock_waits::Stage;
    let app = bench(cx);
    app.cannot_be_saved(cx);
    let place = app.place("Work copy.kdbx");
    let asks = app.asks_for_a_place(cx);
    answers(&asks, Some(&place), cx);
    cx.update(|cx| lock_service::lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    app.lock_screen(cx, |screen| {
        let Stage::Failed { why, .. } = screen.facts.stage() else {
            panic!("it has failed");
        };
        assert!(why.contains(&*tp!("save.next.discard_copied", 1)), "{why}");
    });
    let warns = |cx: &mut TestAppContext| {
        app.lock_screen(cx, |screen| match screen.facts.stage() {
            Stage::Question { warns, .. } => warns,
            other => panic!("{other:?}"),
        })
    };
    let asks = |it: bool, cx: &mut TestAppContext| {
        app.state
            .update(cx, |state, cx| state.arm_discard_deferred(it, cx));
        cx.run_until_parked();
    };
    asks(true, cx);
    assert!(warns(cx).contains("“Work copy.kdbx”"));

    // Somebody has moved it. These changes would be the only ones there are.
    asks(false, cx);
    let away = app.place("moved.kdbx");
    fs::rename(&place, &away).expect("moved");
    asks(true, cx);
    assert_eq!(warns(cx), tp!("lock.waiting.lost", 1));
    asks(false, cx);
    fs::rename(&away, &place).expect("back");
    asks(true, cx);
    assert!(warns(cx).contains("“Work copy.kdbx”"));
    app.state
        .update(cx, |state, cx| state.discard_deferred_saves_and_lock(cx));
    cx.run_until_parked();
    assert_eq!(read(&place), [one("Bank", "ours")]);
}

/// Somebody has changed the password of the vault's file. The panel says that
/// the copy still opens with the old one, and the lock screen that the vault
/// does not.
#[gpui::test]
fn each_password_is_named_where_it_is_needed(cx: &mut TestAppContext) {
    use crate::ui::vm::lock_waits::Stage;
    let app = bench(cx);
    app.pretend(SaveTrouble::OtherKey, cx);
    app.press_help(cx);
    let asks = app.asks_for_a_place(cx);
    let opens = tr!("save.copy.opens_as_before");
    assert!(asks.message.ends_with(&*opens), "{}", asks.message);
    answers(&asks, Some(&app.place("Work copy.kdbx")), cx);
    assert!(app.sheet_says(&opens, cx));
    cx.update(|cx| lock_service::lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    app.lock_screen(cx, |screen| {
        let Stage::Failed { why, .. } = screen.facts.stage() else {
            panic!("it has failed");
        };
        let next = tp!("save.next.discard_copied_other_key", 1);
        assert!(why.ends_with(&*next), "{why}");
    });
}

/// Why there is no copy stands in the sheet, until it is opened again. Nothing
/// is half written anywhere.
#[gpui::test]
fn a_copy_that_fails_is_said_in_the_sheet(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.cannot_be_saved(cx);
    let files = || fs::read_dir(app.path.parent().unwrap()).unwrap().count();
    let before = files();
    let own_place = tr!("save_file.own_place");
    for (place, why) in [
        (app.path.clone(), own_place),
        (app.place("nowhere/Work.kdbx"), tr!("save.why.not_written")),
    ] {
        let asks = app.asks_for_a_place(cx);
        answers(&asks, Some(&place), cx);
        let words = tr!("save.copy.not_saved", why = why);
        assert!(app.sheet_says(&words, cx), "{words}");
        assert_eq!(files(), before);
        assert!(app.button(&tr!("save.copy.button"), cx).is_some());
        app.key("escape", cx);
        app.press_help(cx);
        assert!(!app.sheet_says(&words, cx), "it is old news");
    }
    app.state
        .read_with(cx, |state, _| assert_eq!(state.saved_copy(), None));
}

/// Whoever closes the sheet while the copy is written still hears what became
/// of it.
#[gpui::test]
fn a_copy_is_told_after_the_sheet_is_closed(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.cannot_be_saved(cx);
    for place in [app.place("Work copy.kdbx"), app.path.clone()] {
        let asks = app.asks_for_a_place(cx);
        cx.update(|cx| {
            crate::app::with_shared_shell(cx, |shell, cx| shell.close_save_advice(cx));
        });
        answers(&asks, Some(&place), cx);
        assert!(!app.is_open(cx));
        let said = heard::again(&mut VisualTestContext::from_window(app.main, cx));
        let words = match place == app.path {
            true => "The copy was not saved.",
            false => "The copy “Work copy.kdbx” is",
        };
        let is_said = |text: &String| text.contains(words);
        assert!(
            (said.iter()).any(|node| is_said(&node.name) || is_said(&node.value)),
            "{words}"
        );
        // The answer stands where the line with the button was. The sidebar
        // leads to the sheet as well.
        let opened = (app.main).update(cx, |_, window, cx| {
            crate::app::with_shared_shell(cx, |shell, cx| shell.show_save_advice(window, cx))
        });
        opened.expect("the window").expect("the shell");
        cx.run_until_parked();
        assert!(app.is_open(cx));
    }
}

/// One press, one panel. A lock closes it, and nothing of the copy is left.
#[gpui::test]
fn a_lock_ends_the_copy(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.cannot_be_saved(cx);
    app.asks_for_a_place(cx);
    // A second panel would not come up without a word.
    app.press(&tr!("save.copy.button"), cx);
    app.key("enter", cx);
    assert!(app.is_open(cx));
    cx.update(|cx| lock_service::lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    assert!(one_came_up() && panel().is_none());
    app.lock_screen(cx, |screen| assert!(screen.facts.copies.is_empty()));
}

/// Beside a button that may solve it, the copy stands by itself, at the edge
/// where the text begins, and Return is not for it.
#[gpui::test]
fn the_copy_stands_apart_from_what_may_solve_it(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.pretend(SaveTrouble::NoRoom, cx);
    app.press_help(cx);
    let bounds = |name: &str, cx: &mut TestAppContext| {
        let button = app.button(name, cx).expect("a button");
        button.bounds()
    };
    let copy = bounds(&tr!("save.copy.button"), cx);
    let again = bounds(&tr!("save.again"), cx);
    assert!(copy.bottom() < again.top());
    let card = app.bounds("not-saved", cx).expect("the sheet");
    assert_eq!(copy.left() - card.left(), card.right() - again.right());
    let title = app.state.read_with(cx, |state, _| {
        let copy = vm::save::AboutTheCopy::default();
        vm::save::sheet(state.save_advice().expect("it failed"), &copy).title
    });
    let nodes = app.snapshots(cx);
    let title = nodes.iter().find(|node| node.value() == Some(&*title));
    assert_eq!(title.expect("the title").bounds().left(), copy.left());
}
