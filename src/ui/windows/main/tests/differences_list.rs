//! The rows of "Differences" in the window: what they look like, and that no
//! key, no menu and no mouse takes one for an entry.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::list::difference_tile;
use super::*;
use crate::app::actions::{
    CopyCode, CopyUrl, DeleteEntry, DuplicateEntry, EditEntry, MoveEntryToGroup,
    PerformAutoTypeForSelected,
};
use crate::app::services::settings::change_in_memory;
use crate::app::settings::ListDensity;
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Question, Thing};
use crate::sync::config::SyncProvider;
use crate::ui::ds::components::main_window::heard;
use crate::ui::vm::main::differences::{Other, ToDecide};
use crate::ui::vm::main::tests::differences::one_of_each;
use crate::ui::vm::main::{Apart, ListItem};

/// These questions with these answers. No two calls have the same stamp, as
/// with the state behind it.
pub(super) fn to_decide(questions: Vec<Question>, answers: HashMap<Thing, Side>) -> ToDecide {
    static STAMP: AtomicU64 = AtomicU64::new(0);
    ToDecide {
        questions,
        answers,
        other: Other::Cloud(SyncProvider::ICloudDrive),
        // An answer on the page counts on from it.
        stamp: STAMP.fetch_add(1_000, Ordering::Relaxed),
    }
}

impl App {
    /// These are the questions about the vault that is shown.
    pub(super) fn is_asked(
        &self,
        cx: &mut TestAppContext,
        questions: Vec<Question>,
        answers: HashMap<Thing, Side>,
    ) {
        let vault = self.vault_id(cx);
        let all = to_decide(questions, answers);
        self.with(cx, |view, window, cx| {
            view.vm.decide_for_test(vault, all);
            view.catch_up(window, cx);
        });
        cx.run_until_parked();
    }

    fn go_to_differences(&self, cx: &mut TestAppContext) {
        self.with(cx, |view, window, cx| {
            view.open_differences(None, window, cx);
            view.focus_list(window, cx);
        });
        assert!(matches!(self.apart(cx), Some(Apart::Differences(_))));
    }

    /// The name on the row that is selected, and what differs.
    fn asks_about(&self, cx: &mut TestAppContext) -> String {
        self.view.read_with(cx, |view, _| {
            let list = view.vm.list().expect("the list");
            let row = view.vm.selected().and_then(|key| list.difference(key));
            let line = &row.expect("one is always selected").line;
            format!("{}: {}", line.name, line.what)
        })
    }
}

/// A question of every kind, and the vault they are about as this Mac has it.
fn asked(cx: &mut TestAppContext) -> (App, Vec<Question>) {
    let (vault, questions) = one_of_each();
    let app = open(cx, vault);
    app.lock_screen_is_gone(cx);
    app.is_asked(cx, questions.clone(), HashMap::new());
    app.go_to_differences(cx);
    (app, questions)
}

/// Each row has its picture, two lines and one name for VoiceOver, and is as
/// high as that of an entry.
#[gpui::test]
fn a_row_shows_what_it_stands_for(cx: &mut TestAppContext) {
    let (app, _) = asked(cx);
    let rows = heard::again(&mut app.see(cx)).into_iter();
    let rows: Vec<_> = rows
        .filter(|node| node.role == gpui::Role::ListBoxOption)
        .map(|node| (node.name, node.selected, node.pressable))
        .collect();
    let mut names: Vec<&str> = rows.iter().map(|(name, ..)| name.as_str()).collect();
    // The list builds the first one twice, to know how wide a row is.
    names.dedup();
    assert_eq!(
        names,
        [
            "Buchladen, Password, open",
            "Filme, Deleted on this Mac, open",
            "Mail, Deleted in iCloud Drive, open",
            "NHP 100, Password · Haushalt, open",
            "NHP 100, Password · Urlaub, open",
            "Haushalt, Folder, Name, open",
            "Earlier versions per entry, Vault settings, open",
        ]
    );
    let selected = rows
        .iter()
        .filter(|(_, selected, _)| *selected == Some(true));
    assert!(selected.eq(rows.iter().filter(|(name, ..)| name == names[0])));
    assert!(rows.iter().all(|(.., pressable)| *pressable));

    for (density, points) in [(ListDensity::TwoLines, 44.), (ListDensity::Compact, 28.)] {
        cx.update(|cx| change_in_memory(cx, |settings| settings.list_density = density));
        cx.run_until_parked();
        let row = app.at(cx, "fp-entry-row").expect("a row");
        assert_eq!(row.size.height, px(points), "{density:?}");
    }
}

/// A folder and a setting have the picture they have everywhere, and an entry
/// its own. No two of them can be taken for one another.
#[gpui::test]
fn the_pictures_tell_them_apart(cx: &mut TestAppContext) {
    let (app, _) = asked(cx);
    let tiles = app.view.read_with(cx, |view, _| {
        let items = view.vm.list().expect("the list").items.clone();
        let tile = |item: &ListItem| match item {
            ListItem::Difference(row) => difference_tile(row),
            _ => panic!("only questions"),
        };
        items.iter().map(tile).collect::<Vec<_>>()
    });
    let [shop, films, mail, one, two, folder, setting] = &tiles[..] else {
        panic!("seven rows");
    };
    assert!(one == two, "two systems of the same name");
    let others = [shop, films, mail, one, folder, setting];
    for (at, tile) in others.iter().enumerate() {
        assert!(others[at + 1..].iter().all(|other| tile != other));
    }
}

/// The arrow keys and a click go from one question to the next.
#[gpui::test]
fn the_keys_and_the_mouse_go_through_the_questions(cx: &mut TestAppContext) {
    let (app, _) = asked(cx);
    assert_eq!(app.asks_about(cx), "Buchladen: Password");
    app.keys(cx, "up");
    assert_eq!(app.asks_about(cx), "Buchladen: Password", "it is the first");
    app.keys(cx, "down down down");
    assert_eq!(app.asks_about(cx), "NHP 100: Password · Haushalt");
    app.keys(cx, "end");
    let setting = "Earlier versions per entry: Vault settings";
    assert_eq!(app.asks_about(cx), setting);

    let folder = app.view.read_with(cx, |view, _| {
        let list = view.vm.list().expect("the list");
        list.items[5].key().expect("its key").clone()
    });
    let row = app.row_of(cx, &folder);
    app.click(cx, row);
    assert_eq!(app.asks_about(cx), "Haushalt: Folder, Name");
    assert_eq!(app.shown(cx), None, "and no folder is shown");
}

/// Each row is about something in the vault, and some of them about an entry
/// that could be edited. What a key would do to it, it does to none. The keys
/// the page has are in `decide.rs`.
#[gpui::test]
fn nothing_here_is_done_to_an_entry(cx: &mut TestAppContext) {
    let (app, _) = asked(cx);
    let entries = app.vault_entries(cx);
    let commands: [&dyn gpui::Action; 7] = [
        &CopyCode,
        &CopyUrl,
        &PerformAutoTypeForSelected,
        &EditEntry,
        &DeleteEntry,
        &DuplicateEntry,
        &MoveEntryToGroup,
    ];
    for row in 0..7 {
        let about = app.asks_about(cx);
        for command in commands {
            let is_offered = app.with(cx, |_, window, cx| window.is_action_available(command, cx));
            assert!(!is_offered, "{} in row {row}", command.name());
            app.dispatch(cx, command);
        }
        app.keys(cx, "enter cmd-d cmd-e cmd-backspace");
        assert!(app.copied().is_none());
        assert_eq!(app.overlay(cx), Overlay::None);
        assert_eq!(app.asks_about(cx), about);
        assert!(app.vault_entries(cx) == entries, "row {row}");
        app.keys(cx, "down");
    }
}

impl App {
    /// Every entry of the vault, with whether it is in the trash.
    pub(super) fn vault_entries(
        &self,
        cx: &mut TestAppContext,
    ) -> Vec<(String, bool, Vec<String>)> {
        self.state.read_with(cx, |state, _| {
            let vault = state.open_vault().expect("a vault");
            let live = vault.snapshot().live_entries().into_iter();
            live.map(|entry| (entry.id.clone(), entry.in_recycle_bin, entry.tags.clone()))
                .collect()
        })
    }
}

/// There is no menu for a row and nothing to carry: both would be about an
/// entry.
#[gpui::test]
fn a_row_has_no_menu_and_goes_nowhere(cx: &mut TestAppContext) {
    let (app, _) = asked(cx);
    let shop = app.view.read_with(cx, |view, _| {
        let list = view.vm.list().expect("the list");
        list.items[0].key().expect("its key").clone()
    });
    let row = app.row_of(cx, &shop);
    app.right_click(cx, row);
    assert!(!app.menu_is_open(cx));
    app.keys(cx, "shift-f10");
    assert!(!app.menu_is_open(cx));

    let mut seen = app.see(cx);
    let left = gpui::MouseButton::Left;
    seen.simulate_mouse_down(row, left, gpui::Modifiers::default());
    for step in 1..6 {
        let at = gpui::point(row.x - px(30. * step as f32), row.y + px(10.));
        seen.simulate_mouse_move(at, left, gpui::Modifiers::default());
    }
    assert!(!seen.update(|_, cx| cx.has_active_drag()));
    seen.simulate_mouse_up(row, left, gpui::Modifiers::default());
}

/// A row that is answered says which side was taken, at its end and to
/// VoiceOver.
#[gpui::test]
fn an_answer_stands_at_the_end_of_its_row(cx: &mut TestAppContext) {
    let (app, questions) = asked(cx);
    let sides = [Side::Local, Side::Remote];
    let answers = questions.iter().map(|one| one.thing.clone()).zip(sides);
    app.is_asked(cx, questions.clone(), answers.collect());
    let all = heard::again(&mut app.see(cx));
    let says = |name: &str| all.iter().any(|node| node.name == name);
    assert!(says("Buchladen, Password, from this Mac, not saved yet"));
    assert!(says(
        "Filme, Deleted on this Mac, from iCloud Drive, not saved yet"
    ));
    assert_eq!(app.asks_about(cx), "Buchladen: Password", "nobody is moved");
}
