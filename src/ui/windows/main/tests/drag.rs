//! Taking an entry from its row to a place in the sidebar with the mouse.

use super::folders::{four_folders, with_folders};
use super::*;
use crate::ui::vm::main::Zone;
use gpui::MouseButton;

impl App {
    pub(super) fn press(&self, cx: &mut TestAppContext, at: Point<Pixels>) {
        self.see(cx)
            .simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    }

    pub(super) fn carry(&self, cx: &mut TestAppContext, to: Point<Pixels>) {
        let mut window = self.see(cx);
        window.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        window.run_until_parked();
    }

    pub(super) fn let_go(&self, cx: &mut TestAppContext, at: Point<Pixels>) {
        let mut window = self.see(cx);
        window.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        window.run_until_parked();
    }

    /// Drags the row of `key` to `to` and lets it go there.
    pub(super) fn drag(&self, cx: &mut TestAppContext, key: &EntryKey, to: Point<Pixels>) {
        self.lock_screen_is_gone(cx);
        let row = self.row_of(cx, key);
        self.press(cx, row);
        self.carry(cx, row + point(px(-20.), px(4.)));
        self.carry(cx, to);
        self.let_go(cx, to);
        assert!(!cx.update(|cx| cx.has_active_drag()));
        let carrying = self.view.read_with(cx, |view, _| view.carrying.is_some());
        assert!(!carrying, "nothing is left of it");
    }

    /// The middle of a row of the sidebar. Of two with the same name it is
    /// the lower one, a vault and not a folder.
    pub(super) fn place_row(
        &self,
        cx: &mut TestAppContext,
        zone: Zone,
        name: &str,
    ) -> Point<Pixels> {
        self.with(cx, |view, window, cx| {
            let rows: Vec<_> = view.rows_of(zone).map(|row| row.name.clone()).collect();
            let at = rows.iter().rposition(|row| row == name);
            view.cursors[zone as usize] = Some(at.expect("the row"));
            window.focus(&view.zone_focus[zone as usize].clone(), cx);
            view.draw_all(cx);
        });
        cx.run_until_parked();
        let at = self.with(cx, |view, window, cx| {
            let at = view.sidebar_pane.read(cx).measured().expect("a row");
            view.focus_list(window, cx);
            at
        });
        cx.run_until_parked();
        at.center()
    }

    fn inside(&self, cx: &mut TestAppContext, key: &EntryKey) -> Option<String> {
        self.view.read_with(cx, |view, _| {
            let folder = view.vm.folder_of(key)?;
            Some(match view.vm.folder_name(&folder) {
                Some(name) if !name.is_empty() => name.to_string(),
                _ => "the vault".to_string(),
            })
        })
    }
}

/// An entry goes to the folder it is let go on. The head of the list says
/// where it is and takes it back, and the keyboard is in the list again.
#[gpui::test]
fn an_entry_goes_to_the_folder_it_is_dropped_on(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let key = app.id(cx, "Mailbox");
    let work = app.place_of(cx, "Work");
    assert_eq!(app.inside(cx, &key).as_deref(), Some("the vault"));
    app.drag(cx, &key, work);
    assert_eq!(app.inside(cx, &key).as_deref(), Some("Work"));
    assert_eq!(
        app.offers(cx).as_deref(),
        Some("Now in Work: Mailbox"),
        "and the way back"
    );
    assert!(app.with(cx, |view, window, _| view.list_focus.is_focused(window)));
    app.keys(cx, "cmd-z");
    assert_eq!(app.inside(cx, &key).as_deref(), Some("the vault"));

    // Out of a folder again, onto the vault itself.
    let wiki = app.id(cx, "Wiki");
    let vault = app.view.read_with(cx, |view, _| view.vault_name());
    let vault = app.place_row(cx, Zone::Middle, &vault);
    app.drag(cx, &wiki, vault);
    assert_eq!(app.inside(cx, &wiki).as_deref(), Some("the vault"));
    assert_eq!(app.offers(cx).as_deref(), Some("Now in no folder: Wiki"));
    app.keys(cx, "cmd-z");
    assert_eq!(app.inside(cx, &wiki).as_deref(), Some("Work"));
}

/// The folder an entry is in does not take it, and neither do places that
/// are no folder. The offer to undo is for something that happened.
#[gpui::test]
fn a_drop_that_changes_nothing_does_nothing(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.pick(cx, "Wiki");
    let wiki = app.id(cx, "Wiki");
    let work = app.place_of(cx, "Work");
    let favorites = app.place_row(cx, Zone::Top, "Favorites");
    let page = app.at(cx, "fp-main-action").expect("a button").center();
    for (name, at) in [("Work", work), ("Favorites", favorites), ("page", page)] {
        app.drag(cx, &wiki, at);
        assert_eq!(app.inside(cx, &wiki).as_deref(), Some("Work"), "{name}");
        assert_eq!(app.offers(cx), None, "{name}");
    }
}

/// A click slips by a few pixels, and GPUI begins to drag then. It still
/// picks the row, and nothing flashes beside the pointer.
#[gpui::test]
fn a_click_that_slips_is_a_click(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.pick(cx, "Mailbox");
    let wiki = app.id(cx, "Wiki");
    let row = app.row_of(cx, &wiki);
    let slipped = row + point(px(3.), px(2.));
    app.press(cx, row);
    app.carry(cx, slipped);
    assert!(app.at(cx, "fp-carried").is_none(), "no card");
    app.let_go(cx, slipped);
    assert_eq!(app.shown(cx).as_ref(), Some(&wiki));

    // Taken away and back again is no click.
    let mailbox = app.id(cx, "Mailbox");
    let row = app.row_of(cx, &mailbox);
    app.press(cx, row);
    app.carry(cx, slipped);
    app.carry(cx, row + point(px(-60.), px(90.)));
    assert!(app.at(cx, "fp-carried").is_some(), "the card");
    app.carry(cx, row);
    app.let_go(cx, row);
    assert_eq!(app.shown(cx).as_ref(), Some(&wiki));
}

/// The trash takes an entry as ⌘⌫ does, and ⌘Z brings it back.
#[gpui::test]
fn the_trash_takes_an_entry(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let shown = app.pick(cx, "Mailbox");
    let wiki = app.id(cx, "Wiki");
    let trash = app.place_row(cx, Zone::Foot, "Trash");
    app.drag(cx, &wiki, trash);
    assert_eq!(app.in_trash(cx, &wiki), Some(true));
    assert_eq!(app.shown(cx).as_ref(), Some(&shown), "the other one stays");
    app.keys(cx, "cmd-z");
    assert_eq!(app.in_trash(cx, &wiki), Some(false));

    // From in there a row goes nowhere: restoring it is a button.
    app.drag(cx, &wiki, trash);
    app.with(cx, |view, window, cx| {
        view.go_to(Place::Trash, window, cx);
        assert!(!view.can_carry(&wiki));
    });
}

/// Where nothing goes to a trash somebody has to be asked first, which a drop
/// does not do.
#[gpui::test]
fn a_trash_that_is_switched_off_takes_nothing(cx: &mut TestAppContext) {
    let app = open(cx, super::trash::without_a_trash());
    let mut keys = Vec::new();
    app.view.read_with(cx, |view, _| {
        keys.extend(view.vm.list().expect("a list").keys().cloned());
    });
    let trash = app.place_row(cx, Zone::Foot, "Trash");
    app.drag(cx, &keys[0], trash);
    assert_eq!(app.in_trash(cx, &keys[0]), Some(false));
    let asks = app.view.read_with(cx, |view, _| view.deleting.is_some());
    assert!(!asks);
}

/// Moving a production system signs in nowhere and asks nothing.
#[gpui::test]
fn a_production_system_goes_like_any_other_entry(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHP 100");
    let before = app.inside(cx, &key);
    let vault = app.view.read_with(cx, |view, _| view.vault_name());
    let vault = app.place_row(cx, Zone::Middle, &vault);
    app.drag(cx, &key, vault);
    assert_ne!(app.inside(cx, &key), before);
    assert!(!app.asks(cx));
    assert!(launches().is_empty());
}

/// Escape ends it. So does the lock, and nothing of the entry stays on the
/// lock screen.
#[gpui::test]
fn escape_and_the_lock_end_a_drag(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let key = app.id(cx, "Mailbox");
    let row = app.row_of(cx, &key);
    let work = app.place_of(cx, "Work");
    let begins = |cx: &mut TestAppContext| {
        app.press(cx, row);
        app.carry(cx, row + point(px(-20.), px(4.)));
        app.carry(cx, work);
        assert!(app.at(cx, "fp-carried").is_some());
    };
    begins(cx);
    app.keys(cx, "escape");
    assert!(!cx.update(|cx| cx.has_active_drag()));
    app.let_go(cx, work);
    assert_eq!(app.inside(cx, &key).as_deref(), Some("the vault"));

    begins(cx);
    app.see(cx).update(|_, cx| lock_all(LockReason::Key, cx));
    cx.run_until_parked();
    assert!(!app.is_open(cx));
    assert!(!cx.update(|cx| cx.has_active_drag()));
}

/// A folded folder unfolds under the pointer when it rests there, so that
/// what is in it can be reached, and folds again. The vault is not told.
#[gpui::test]
fn a_folded_folder_unfolds_under_what_is_carried(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let key = app.id(cx, "Mailbox");
    let private = app.place_of(cx, "Private");
    let family = app.folder_id(cx, "Family");
    let shows = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, _| {
            let mut rows = view.rows_of(Zone::Middle);
            rows.any(|row| row.folder() == Some(&family))
        })
    };
    let row = app.row_of(cx, &key);
    app.press(cx, row);
    app.carry(cx, row + point(px(-20.), px(4.)));
    app.carry(cx, private);
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    assert!(!shows(cx), "it only came by");
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.run_until_parked();
    assert!(shows(cx));
    let below = private + point(px(8.), px(28.));
    app.carry(cx, below);
    app.let_go(cx, below);
    assert_eq!(app.inside(cx, &key).as_deref(), Some("Family"));
    assert!(!shows(cx), "it folds again");
    let folded = app
        .view
        .read_with(cx, |view, _| view.vm.folded_on_the_way(&family).len());
    assert_eq!(folded, 1, "as the vault keeps it");
}

/// With more folders than there is room for, they scroll while the pointer is
/// near their end with something.
#[gpui::test]
fn the_places_scroll_under_what_is_carried(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Mailbox").login("nora", "pw").add(root);
            for at in 0..60 {
                folder(root, &format!("Folder {at:02}"), |_| {});
            }
        }),
    );
    let key = app.id(cx, "Mailbox");
    let (row, trash) = (app.row_of(cx, &key), app.place_row(cx, Zone::Foot, "Trash"));
    let gone = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, cx| {
            f32::from(-view.sidebar_pane.read(cx).scrolled())
        })
    };
    app.press(cx, row);
    app.carry(cx, row + point(px(-20.), px(4.)));
    let places = app
        .view
        .read_with(cx, |view, cx| view.sidebar_pane.read(cx).scroll_area());
    let end = point(trash.x, places.bottom() - px(6.));
    app.carry(cx, end);
    let before = gone(cx);
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    let after = gone(cx);
    assert!(after > before + 100., "{before} to {after}");
    app.carry(cx, places.center());
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    let rests = gone(cx);
    assert!(rests < after + 20., "it stops: {after} to {rests}");
    app.keys(cx, "escape");
}

/// Without the sidebar there is no place to take an entry to, so its row is
/// not one that can be dragged.
#[gpui::test]
fn nothing_is_carried_without_the_sidebar(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let key = app.id(cx, "Mailbox");
    app.keys(cx, "ctrl-cmd-s");
    let row = app.row_of(cx, &key);
    app.press(cx, row);
    app.carry(cx, row + point(px(-20.), px(4.)));
    assert!(!cx.update(|cx| cx.has_active_drag()));
    app.let_go(cx, row);
}

/// The rows move under the pointer when a sync takes a folder away. What is
/// let go right then was meant for the row that was there.
#[gpui::test]
fn a_drop_never_goes_to_a_folder_nobody_has_seen(cx: &mut TestAppContext) {
    let app = open(cx, four_folders());
    let key = app.id(cx, "Mailbox");
    let bank = app.place_of(cx, "Bank");
    let row = app.row_of(cx, &key);
    for (gone, waits, there) in [("Archive", 299, "the vault"), ("Bank", 300, "Home")] {
        app.press(cx, row);
        app.carry(cx, row + point(px(-20.), px(4.)));
        app.carry(cx, bank);
        app.the_sync_takes(cx, gone);
        app.wait(cx, Duration::from_millis(waits));
        app.let_go(cx, bank);
        assert_eq!(app.inside(cx, &key).as_deref(), Some(there), "{gone}");
    }
}

/// The mouse can be quicker than the window draws. The card shows, and what
/// was let go goes where it was let go.
#[gpui::test]
fn one_quick_move_is_a_drag_as_well(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.lock_screen_is_gone(cx);
    let key = app.id(cx, "Mailbox");
    let (row, work) = (app.row_of(cx, &key), app.place_of(cx, "Work"));
    app.press(cx, row);
    app.carry(cx, work);
    assert!(app.at(cx, "fp-carried").is_some(), "the card");
    app.let_go(cx, work);
    assert_eq!(app.inside(cx, &key).as_deref(), Some("Work"));
}

/// A press that only slipped shows no card, so the place it slipped onto takes
/// nothing.
#[gpui::test]
fn a_press_that_slipped_is_no_drop(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.lock_screen_is_gone(cx);
    let key = app.id(cx, "Mailbox");
    let (row, work) = (app.row_of(cx, &key), app.place_of(cx, "Work"));
    app.press(cx, row);
    // As if the row lay beside the folder.
    app.view.update(cx, |view, _| {
        view.pressed_at = Some(work + point(px(3.), px(2.)));
    });
    app.carry(cx, work);
    assert!(app.at(cx, "fp-carried").is_none());
    app.let_go(cx, work);
    assert_eq!(app.inside(cx, &key).as_deref(), Some("the vault"));
    assert_eq!(app.offers(cx), None);
}

/// What the head of the list said before a drop is over with it, wherever it
/// went. The press on the row has brought the keyboard to the list, and there
/// it stays.
#[gpui::test]
fn a_drop_is_the_news(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let key = app.id(cx, "Mailbox");
    let work = app.place_of(cx, "Work");
    let trash = app.place_row(cx, Zone::Foot, "Trash");
    for to in [work, trash] {
        let row = app.row_of(cx, &key);
        app.keys(cx, "cmd-f");
        app.with(cx, |view, _, cx| view.say("Something", cx));
        app.lock_screen_is_gone(cx);
        app.press(cx, row);
        app.carry(cx, row + point(px(-20.), px(4.)));
        app.carry(cx, to);
        app.let_go(cx, to);
        assert!(app.with(cx, |view, window, _| view.list_focus.is_focused(window)));
        assert!(app.offers(cx).is_some());
        assert_eq!(app.view.read_with(cx, |view, _| view.news.clone()), None);
    }
    assert_eq!(app.in_trash(cx, &key), Some(true));
}

/// ⌘Z of a move, seen from the folder the entry was put in: it leaves the
/// list, and the page goes on with the next one there.
#[gpui::test]
fn taking_a_move_back_stays_in_the_folder(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let (key, wiki) = (app.id(cx, "Mailbox"), app.id(cx, "Wiki"));
    let work = app.place_of(cx, "Work");
    app.drag(cx, &key, work);
    app.go_to_folder(cx, "Work");
    let place = app.view.read_with(cx, |view, _| view.vm.place().clone());
    app.pick(cx, "Mailbox");
    app.keys(cx, "cmd-z");
    assert_eq!(app.inside(cx, &key).as_deref(), Some("the vault"));
    app.view.read_with(cx, |view, _| {
        assert_eq!(*view.vm.place(), place);
        assert_eq!(view.shown(), Some(&wiki));
    });
}

/// A folder unfolds when the pointer rests on it, and not when it was there
/// before and comes back, or when the rows move under it.
#[gpui::test]
fn a_folder_unfolds_only_where_the_pointer_rests(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Mailbox").login("nora", "pw").add(root);
            for name in ["Archive", "Bank", "Club"] {
                folder(root, name, |group| {
                    group.is_expanded = false;
                    folder(group, &format!("In {name}"), |_| {});
                });
            }
        }),
    );
    let key = app.id(cx, "Mailbox");
    let (row, bank) = (app.row_of(cx, &key), app.place_of(cx, "Bank"));
    let all = app.place_row(cx, Zone::Top, "All entries");
    let rows = |cx: &mut TestAppContext| {
        app.view
            .read_with(cx, |view, _| view.rows_of(Zone::Middle).count())
    };
    let folded = rows(cx);
    let rests = |cx: &mut TestAppContext, millis| app.wait(cx, Duration::from_millis(millis));
    app.press(cx, row);
    app.carry(cx, row + point(px(-20.), px(4.)));
    app.carry(cx, bank);
    rests(cx, 400);
    app.carry(cx, all);
    rests(cx, 100);
    app.carry(cx, bank);
    rests(cx, 400);
    assert_eq!(rows(cx), folded, "it has only just come back");
    rests(cx, 300);
    assert_eq!(rows(cx), folded + 1);

    app.keys(cx, "escape");
    app.let_go(cx, bank);
    assert_eq!(rows(cx), folded);
    app.press(cx, row);
    app.carry(cx, row + point(px(-20.), px(4.)));
    app.carry(cx, bank);
    rests(cx, 300);
    app.the_sync_takes(cx, "Archive");
    rests(cx, 400);
    assert_eq!(rows(cx), folded - 1, "another folder is there now");
    app.keys(cx, "escape");
    app.let_go(cx, bank);
}

/// Over the trash and over the places above, the folders between them stay
/// where they are, and none that is scrolled out behind them unfolds.
#[gpui::test]
fn only_the_folders_scroll_and_unfold(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Mailbox").login("nora", "pw").add(root);
            for at in 0..60 {
                folder(root, &format!("Folder {at:02}"), |group| {
                    group.is_expanded = false;
                    folder(group, &format!("Inner {at:02}"), |_| {});
                });
            }
        }),
    );
    let key = app.id(cx, "Mailbox");
    let row = app.row_of(cx, &key);
    let trash = app.place_row(cx, Zone::Foot, "Trash");
    let above = app.place_row(cx, Zone::Top, "Recently used");
    app.view.update(cx, |view, cx| {
        view.sidebar_pane.read(cx).scroll_a_bit(400.);
        view.draw_all(cx);
    });
    cx.run_until_parked();
    let stands = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, cx| {
            let gone = f32::from(-view.sidebar_pane.read(cx).scrolled());
            (gone, view.rows_of(Zone::Middle).count())
        })
    };
    let before = stands(cx);
    assert!(before.0 > 300.);
    app.press(cx, row);
    app.carry(cx, row + point(px(-20.), px(4.)));
    for over in [trash, above] {
        app.carry(cx, over);
        app.wait(cx, Duration::from_millis(700));
        assert_eq!(stands(cx), before);
    }
    app.keys(cx, "escape");
    app.let_go(cx, above);
}
