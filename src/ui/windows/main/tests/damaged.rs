//! Damaged vaults in the window. Somebody opens one, goes through all places
//! and entries, reveals what is hidden, searches, opens the menus, and
//! meanwhile a sync puts another damaged version in its place. Nothing of it
//! may end the app.
//!
//! The files and the way to run one of them again are those of
//! `keepass::damaged_files`. Each frame is laid out and painted, so there are
//! fewer files here than there.

use gpui::TestDispatcher;
use rand::{Rng as _, rngs::StdRng, seq::IndexedRandom as _};

use super::menu::MenuKind;
use super::*;
use crate::app::services::save_file::system::panel;
use crate::keepass::damaged_files::{any_open_vault, for_every_seed};
use crate::ui::vm::main::Zone;

/// More of anything than this is no other case than the first ones.
const ENOUGH: usize = 12;

impl App {
    /// Goes down the list and does with each entry what can be done with it.
    fn through_the_list(&self, cx: &mut TestAppContext, rng: &mut StdRng) {
        self.with(cx, |view, window, cx| view.focus_list(window, cx));
        self.keys(cx, "home");
        for _ in 0..ENOUGH {
            let before = self.shown(cx);
            self.look_at_the_page(cx, rng);
            self.keys(cx, "down");
            if self.shown(cx) == before {
                break;
            }
        }
        self.keys(cx, "end");
        self.look_at_the_page(cx, rng);
    }

    /// Reveals everything that is hidden, scrolls to the end, and opens a menu.
    fn look_at_the_page(&self, cx: &mut TestAppContext, rng: &mut StdRng) {
        let hidden = self.view.read_with(cx, |view, _| {
            let page = view.vm.page().and_then(Page::entry)?;
            let hidden = page.fields.iter().filter(|field| field.is_secret());
            let hidden: Vec<FieldId> = hidden.map(|field| field.id.clone()).collect();
            Some((page.key.clone(), hidden))
        });
        if let Some((key, hidden)) = hidden {
            for field in hidden.into_iter().take(ENOUGH) {
                self.with(cx, |view, window, cx| {
                    view.toggle_secret(&key, field, window, cx);
                });
            }
        }
        if self.at(cx, "fp-sheet-entry").is_some() {
            self.scroll_page(cx, 50_000.);
        }
        self.through_the_files(cx, rng);
        if rng.random_bool(0.1) {
            self.through_the_versions(cx, rng);
        }
        if rng.random_bool(0.3) {
            let kinds = [MenuKind::Kinds, MenuKind::Entry, MenuKind::Row];
            let kind = *kinds.choose(rng).expect("a menu");
            self.through_a_menu(cx, kind);
        }
    }

    /// Shows all the files of the entry or the version, and presses "Save As…"
    /// at one of them.
    fn through_the_files(&self, cx: &mut TestAppContext, rng: &mut StdRng) {
        let press = ClickEvent::default();
        let read = |cx: &mut TestAppContext| {
            self.view.read_with(cx, |view, _| {
                let versions = view.vm.versions().map(|page| &page.key);
                let key = versions.or_else(|| view.shown())?.clone();
                let files = &view.vm.page_with_files()?.files;
                let lines = files.lines.iter().take(ENOUGH).cloned().collect();
                Some((key, view.version_shown(), lines, files.more.is_some()))
            })
        };
        let files: Option<(_, _, Vec<_>, _)> = read(cx);
        let Some((key, version, lines, more)) = files else {
            return;
        };
        let Some(line) = lines.choose(rng) else {
            return;
        };
        self.wait(cx, Duration::from_millis(500));
        self.with(cx, |view, window, cx| {
            view.save_file(&press, &key, version, line, window, cx);
        });
        let panel = panel().expect("a press on what is there now");
        assert!(!panel.name.is_empty());
        panel.answer(None);
        cx.run_until_parked();
        if more && rng.random_bool(0.2) {
            self.with(cx, |view, window, cx| {
                view.more_files(&press, &key, version, window, cx);
            });
        }
    }

    /// Reads the earlier versions of the entry, reveals what they hide, and
    /// sometimes brings one back.
    fn through_the_versions(&self, cx: &mut TestAppContext, rng: &mut StdRng) {
        let versions = self.view.read_with(cx, |view, _| {
            let page = view.vm.page().and_then(Page::entry)?;
            page.earlier_versions.as_ref()?;
            Some(page.key.clone())
        });
        let Some(key) = versions else { return };
        let press = ClickEvent::default();
        self.with(cx, |view, window, cx| {
            view.open_versions(&press, &key, window, cx);
        });
        for number in 0..3 {
            self.wait(cx, Duration::from_millis(500));
            self.with(cx, |view, window, cx| {
                view.open_version(&press, number, window, cx);
            });
            let hidden = self.view.read_with(cx, |view, _| {
                let (page, _) = view.vm.open_version_page()?;
                let hidden = page.page.fields.iter().filter(|field| field.is_secret());
                Some(hidden.map(|field| field.id.clone()).collect::<Vec<_>>())
            });
            let Some(hidden) = hidden else { break };
            self.wait(cx, Duration::from_millis(500));
            for field in hidden.into_iter().take(ENOUGH) {
                self.with(cx, |view, window, cx| {
                    view.toggle_in_version(&press, field, window, cx);
                });
            }
            self.through_the_files(cx, rng);
            if rng.random_bool(0.2) {
                for _ in 0..2 {
                    self.with(cx, |view, window, cx| view.bring_back(&press, window, cx));
                    self.wait(cx, Duration::from_secs(1));
                }
            }
            if self
                .view
                .read_with(cx, |view, _| view.vm.shown_versions().is_none())
            {
                return;
            }
            self.keys(cx, "escape");
        }
        for _ in 0..3 {
            if self
                .view
                .read_with(cx, |view, _| view.vm.shown_versions().is_some())
            {
                self.keys(cx, "escape");
            }
        }
    }

    fn through_a_menu(&self, cx: &mut TestAppContext, kind: MenuKind) {
        self.with(cx, |view, window, cx| match kind {
            MenuKind::Row => {
                view.open_row_menu(Subject::Shown, point(px(400.), px(200.)), None, window, cx);
            }
            MenuKind::Kinds | MenuKind::Entry => {
                view.toggle_menu(kind, &ClickEvent::default(), window, cx);
            }
        });
        if self.view.read_with(cx, |view, _| view.menu.is_some()) {
            self.keys(cx, "down down end up home escape");
        }
    }

    fn through_all_places(&self, cx: &mut TestAppContext, rng: &mut StdRng) {
        for zone in [Zone::Top, Zone::Middle, Zone::Foot] {
            let count = self
                .view
                .read_with(cx, |view, _| view.rows_of(zone).count());
            for at in 0..count.min(2 * ENOUGH) {
                self.with(cx, |view, window, cx| {
                    view.cursors[zone as usize] = Some(at);
                    window.focus(&view.zone_focus[zone as usize].clone(), cx);
                });
                // What it has inside, its menu, and the place itself.
                self.keys(cx, "right ctrl-enter");
                if self.view.read_with(cx, |view, _| view.menu.is_some()) {
                    self.keys(cx, "down end escape");
                }
                self.tap(cx, "enter");
                self.through_the_list(cx, rng);
            }
        }
    }

    fn searches_at_random(&self, cx: &mut TestAppContext, rng: &mut StdRng) {
        for _ in 0..3 {
            self.with(cx, |view, window, cx| view.focus_search(window, cx));
            for _ in 0..rng.random_range(1..5) {
                let letter = ["a", "e", "n", "s", "1", "0", "-", "space"].choose(rng);
                self.keys(cx, letter.expect("a letter"));
            }
            self.through_a_menu(cx, MenuKind::Kinds);
            self.keys(cx, "enter");
            self.through_the_list(cx, rng);
            self.keys(cx, "escape escape");
        }
    }
}

fn use_the_window(rng: &mut StdRng) {
    let mut cx = TestAppContext::build(TestDispatcher::new(rng.random()), None);
    let cx = &mut cx;
    let app = open(cx, any_open_vault(rng));
    app.lock_screen_is_gone(cx);
    app.through_all_places(cx, rng);
    app.searches_at_random(cx, rng);
    app.with(cx, |view, window, cx| view.open_security(window, cx));
    app.wait(cx, Duration::from_secs(1));
    app.through_the_list(cx, rng);

    // Another program has written over it, and the sync brings that.
    let other = any_open_vault(rng);
    app.the_sync_does(cx, |database| *database = other.database().clone());
    app.through_the_list(cx, rng);
    app.with(cx, |view, window, cx| {
        view.go_to(Place::AllItems, window, cx)
    });
    app.through_the_list(cx, rng);
    app.searches_at_random(cx, rng);
    app.lock(cx);
    assert!(!app.is_open(cx));
    cx.quit();
    cx.run_until_parked();
}

#[test]
fn no_vault_ends_the_window() {
    for_every_seed(40, use_the_window);
}

/// A part of the window that needs a name to be read out must get one.
#[gpui::test]
fn a_field_without_a_name_does_not_end_the_app(cx: &mut TestAppContext) {
    let vault = vault(|root| {
        for (title, name) in [("Empty", ""), ("Unseen", "\u{202e}")] {
            new(title).login("nora", "pw").field(name, "417").add(root);
        }
    });
    let app = open(cx, vault);
    app.lock_screen_is_gone(cx);
    app.with(cx, |view, window, cx| view.focus_list(window, cx));
    app.keys(cx, "home down end");
    assert!(app.at(cx, "fp-sheet-entry").is_some());
}
