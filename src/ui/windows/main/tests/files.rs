//! "Save As…" at the files of an entry and of a version: which file a press
//! means, and what the line says of it.

use std::fs;

use ::keepass::db::Value;
use gpui::{MouseClickEvent, accesskit::Live};
use tempfile::TempDir;

use super::super::files::OnItsWay;
use super::super::list::Says;
use super::super::versions::FromVersion;
use super::*;
use crate::app::actions::OpenWhatsNew;
use crate::app::services::save_file::asks;
use crate::app::services::save_file::system::{one_came_up, panel, the_next_does_not_open};
use crate::keepass::append_version;
use crate::ui::ds::components::main_window::heard;
use crate::ui::vm::main::{FileLine, Shows};

const A_MOMENT: Duration = Duration::from_millis(500);

/// A bicycle with a contract, a receipt and a picture, another entry without
/// a file, and an earlier version with another contract.
fn with_files() -> VaultDocument {
    let mut document = vault(|root| {
        new("Bicycle").file("Contract.pdf").add(root);
        new("Garden").add(root);
    });
    document.synced_for_test(|database| {
        change_entry(database, "Bicycle", |mut entry| {
            append_version(&mut entry);
            put(&mut entry, "Contract.pdf", "the new contract");
            put(&mut entry, "Picture.jpg", "");
            put(&mut entry, "Receipt.pdf", "paid");
        });
    });
    document
}

/// The file `name`, which the entry can have had before.
fn put(entry: &mut EntryMut<'_>, name: &str, contents: &str) {
    entry.remove_attachment_by_name(name);
    entry.add_attachment(name, Value::protected(contents.as_bytes().to_vec()));
}

fn by_key() -> ClickEvent {
    ClickEvent::Keyboard(gpui::KeyboardClickEvent::default())
}

struct Bench {
    app: App,
    key: EntryKey,
    folder: TempDir,
}

/// The page of the bicycle, long enough there for a press.
fn bench(cx: &mut TestAppContext) -> Bench {
    let app = open(cx, with_files());
    let key = app.pick(cx, "Bicycle");
    app.wait(cx, A_MOMENT);
    let folder = tempfile::tempdir().expect("a folder");
    Bench { app, key, folder }
}

impl Bench {
    /// The lines on the page, as they were made.
    fn lines(&self, cx: &mut TestAppContext) -> Vec<FileLine> {
        let view = &self.app.view;
        view.read_with(cx, |view, _| {
            let page = view.vm.page_with_files().expect("the page");
            page.files.lines.clone()
        })
    }

    /// Opens the earlier version.
    fn open_the_version(&self, cx: &mut TestAppContext) -> FromVersion {
        self.app.with(cx, |view, window, cx| {
            view.open_versions(&by_key(), &self.key, window, cx);
        });
        self.app.click_on(cx, "fp-version-0");
        self.app.wait(cx, A_MOMENT);
        let version = self.version(cx);
        version.expect("the version")
    }

    fn version(&self, cx: &mut TestAppContext) -> Option<FromVersion> {
        self.app.view.read_with(cx, |view, _| view.version_shown())
    }

    /// A press on "Save As…" at `line`, as it was drawn.
    fn press(&self, cx: &mut TestAppContext, version: Option<FromVersion>, line: &FileLine) {
        self.app.with(cx, |view, window, cx| {
            view.save_file(&by_key(), &self.key, version, line, window, cx);
        });
    }

    /// Somebody chooses the place `name` in the folder of the test.
    fn choose(&self, cx: &mut TestAppContext, name: &str) {
        let place = self.folder.path().join(name);
        panel().expect("the panel").answer(Some(place));
        cx.run_until_parked();
    }

    fn saved(&self, name: &str) -> String {
        let contents = fs::read(self.folder.path().join(name)).expect("it is there");
        String::from_utf8(contents).expect("it is text")
    }

    fn files(&self) -> usize {
        let folder = fs::read_dir(self.folder.path());
        folder.expect("the folder").count()
    }

    /// Whether the page says that the entry is another one than somebody read.
    fn has_changed(&self, cx: &mut TestAppContext) -> bool {
        let all = heard::again(&mut self.app.see(cx));
        let read_out = heard::read_out(&all);
        read_out.contains(&("The entry has just changed.", Live::Polite))
    }

    /// What the page says by itself, and what stands in the head of the list.
    fn says(&self, cx: &mut TestAppContext) -> (Vec<String>, Option<String>) {
        let all = heard::again(&mut self.app.see(cx));
        let read_out = heard::read_out(&all).into_iter();
        let polite = read_out.filter(|(_, live)| *live == Live::Polite);
        let words = polite.map(|(words, _)| words.to_string());
        let news = self
            .app
            .view
            .read_with(cx, |view, _| view.news.as_ref().map(ToString::to_string));
        let words = words.filter(|words| words.to_lowercase().contains("sav"));
        (words.collect(), news)
    }
}

const IS_A_VAULT: &str =
    "That is a vault, and FerrisPass does not replace it. Choose another name.";

#[gpui::test]
fn a_click_saves_the_file_of_its_line(cx: &mut TestAppContext) {
    let bench = bench(cx);
    bench.app.the_sync_does(cx, |database| {
        change_entry(database, "Bicycle", |mut entry| entry.history = None);
    });
    bench.app.wait(cx, A_MOMENT);
    // The last line has the last of the verbs.
    bench.app.click_on(cx, "fp-quiet-verb");
    assert_eq!(panel().expect("the panel").name, "Receipt.pdf");
    assert_eq!(bench.says(cx), (vec![], None));
    assert!(bench.app.list_has_the_keyboard(cx), "as after every click");
    bench.choose(cx, "Mine.pdf");
    assert_eq!(bench.saved("Mine.pdf"), "paid");
    assert_eq!(bench.says(cx).0, ["“Receipt.pdf” is saved."]);

    // It is about this page. Somebody who comes back does not read it again.
    bench.app.pick(cx, "Garden");
    bench.app.pick(cx, "Bicycle");
    assert_eq!(bench.says(cx).0, [""; 0]);
}

/// Somebody waits for a large file and sees that it is on its way.
#[gpui::test]
fn the_verb_says_that_it_is_saving(cx: &mut TestAppContext) {
    let bench = bench(cx);
    bench.app.the_sync_does(cx, |database| {
        change_entry(database, "Bicycle", |mut entry| entry.history = None);
    });
    let lines = bench.lines(cx);
    let words = |cx: &mut TestAppContext| {
        let drawn = bench.app.at(cx, "fp-quiet-verb");
        drawn.expect("the last verb").size.width
    };
    bench.app.wait(cx, A_MOMENT);
    let save_as = words(cx);
    bench.press(cx, None, &lines[2]);
    assert_eq!(words(cx), save_as, "the panel asks");
    let place = bench.folder.path().join("Mine.pdf");
    panel().expect("the panel").answer(Some(place));
    let mut others = 0;
    while cx.executor().tick() {
        others += usize::from(words(cx) != save_as);
    }
    assert!(others > 0, "it is being written");
    assert_eq!(words(cx), save_as, "it is saved");
}

#[gpui::test]
fn every_line_saves_its_own_file(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let lines = bench.lines(cx);
    let expected = [
        ("Contract.pdf", "the new contract"),
        ("Picture.jpg", ""),
        ("Receipt.pdf", "paid"),
    ];
    assert_eq!(lines.len(), expected.len());
    for (line, (name, contents)) in lines.iter().zip(expected) {
        bench.press(cx, None, line);
        assert_eq!(panel().expect("the panel").name, name);
        bench.choose(cx, name);
        assert_eq!(bench.saved(name), contents);
    }
    assert_eq!(bench.says(cx).0.len(), 3, "each line says it");
}

#[gpui::test]
fn a_version_saves_its_own_file(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let version = bench.open_the_version(cx);
    let lines = bench.lines(cx);
    assert_eq!(lines.len(), 1);
    bench.app.click_on(cx, "fp-quiet-verb");
    bench.choose(cx, "Old.pdf");
    assert_eq!(bench.saved("Old.pdf"), "a plan");
    assert_eq!(bench.says(cx).0, ["“Contract.pdf” is saved."]);
    // The entry has a file of the same name, and that one is not saved.
    bench.app.keys(cx, "escape");
    bench.app.keys(cx, "escape");
    assert!(bench.version(cx).is_none());
    assert_eq!(bench.says(cx).0, [""; 0]);
    // A press on the page that is gone is about nothing.
    bench.app.wait(cx, A_MOMENT);
    bench.press(cx, Some(version), &lines[0]);
    assert!(panel().is_none());
}

/// Between the frame and the press a sync can put another file in the place
/// of the one somebody has read.
#[gpui::test]
fn a_press_means_the_file_that_was_drawn(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let lines = bench.lines(cx);
    let changes: [fn(&mut EntryMut<'_>); 3] = [
        |entry| entry.set_unprotected(fields::NOTES, "blue"),
        |entry| put(entry, "Bell.pdf", "another file, and all move down"),
        |entry| {
            entry.remove_attachment_by_name("Bell.pdf");
            entry.remove_attachment_by_name("Contract.pdf");
            put(entry, "Certificate.pdf", "in the same place");
        },
    ];
    for (change, comes_up) in changes.into_iter().zip([true, false, false]) {
        bench.app.the_sync_brings(cx, |database| {
            change_entry(database, "Bicycle", |mut entry| change(&mut entry));
        });
        bench.app.wait(cx, A_MOMENT);
        bench.press(cx, None, &lines[0]);
        assert_eq!(panel().is_some(), comes_up);
        // Nobody presses a button without an answer.
        assert_eq!(bench.has_changed(cx), !comes_up);
        if let Some(panel) = panel() {
            panel.answer(None);
            cx.run_until_parked();
        }
    }
    assert_eq!(bench.lines(cx)[0].name, "Certificate.pdf", "it is new");
    assert_eq!(bench.files(), 0);
}

/// Whoever pressed below the edge of a small window sees the sentence too, and
/// the second half of a double click means nothing that is under the mouse now.
#[gpui::test]
fn the_page_begins_again_after_a_change(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let gone = bench.lines(cx)[0].clone();
    let page = bench
        .app
        .view
        .read_with(cx, |view, _| view.page_pane.clone());
    let down =
        |cx: &mut TestAppContext| page.read_with(cx, |page, _| -page.scroll_handle().offset().y);
    bench.app.the_sync_does(cx, |database| {
        change_entry(database, "Bicycle", |mut entry| {
            entry.remove_attachment_by_name("Contract.pdf");
            for number in 0..90 {
                entry.set_unprotected(format!("Field {number}"), "blue");
            }
        });
    });
    for by_mouse in [false, true] {
        bench.app.wait(cx, A_MOMENT);
        page.update(cx, |page, _| {
            page.scroll_handle()
                .set_offset(gpui::point(px(0.), px(-200.)));
        });
        bench.app.see(cx);
        assert_eq!(down(cx), px(200.));
        let click = match by_mouse {
            true => ClickEvent::Mouse(MouseClickEvent::default()),
            false => by_key(),
        };
        bench.app.with(cx, |view, window, cx| {
            view.save_file(&click, &bench.key, None, &gone, window, cx);
        });
        assert!(bench.has_changed(cx));
        assert_eq!(down(cx), px(0.));
        assert!(bench.app.list_has_the_keyboard(cx));
        let line = bench.lines(cx)[0].clone();
        bench.press(cx, None, &line);
        assert_eq!(panel().is_none(), by_mouse, "too soon after a click");
        if let Some(panel) = panel() {
            assert!(!bench.has_changed(cx), "that is over");
            panel.answer(None);
            cx.run_until_parked();
        }
    }
    // It is about the page somebody has read.
    bench.app.pick(cx, "Garden");
    bench.app.pick(cx, "Bicycle");
    assert!(!bench.has_changed(cx));
}

/// The second version from the top is another one after a sync. The list
/// comes instead and says why, and VoiceOver reads that out.
///
/// It comes before anybody looks for the file: every press brings the page up
/// to date first, and a version that is still open then has its files.
#[gpui::test]
fn a_press_means_the_version_that_was_drawn(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let version = bench.open_the_version(cx);
    let lines = bench.lines(cx);
    let list_is_new = |cx: &mut TestAppContext| {
        let view = &bench.app.view;
        view.read_with(cx, |view, _| {
            match &view.vm.versions().expect("they are open").shows {
                Shows::List(list) => list.changed,
                Shows::One(_) => false,
            }
        })
    };
    assert!(!list_is_new(cx));
    // The view has not heard of it when the press comes.
    bench
        .app
        .window
        .update(cx, |_, window, cx| {
            bench.app.view.update(cx, |view, cx| {
                view.state.update(cx, |state, _| {
                    state.document_for_test().synced_for_test(|database| {
                        change_entry(database, "Bicycle", |mut entry| {
                            append_version(&mut entry);
                            put(&mut entry, "Contract.pdf", "the newest contract");
                        });
                    });
                });
                view.save_file(&by_key(), &bench.key, Some(version), &lines[0], window, cx);
            });
        })
        .expect("the window");
    cx.run_until_parked();
    assert!(!one_came_up());
    assert!(bench.version(cx).is_none());
    assert!(list_is_new(cx));
    let all = heard::again(&mut bench.app.see(cx));
    let answer = "The entry has just changed. This is the new list.";
    assert!(heard::read_out(&all).contains(&(answer, Live::Polite)));
}

/// Two versions can have a file of the same name.
#[gpui::test]
fn a_press_means_its_own_version(cx: &mut TestAppContext) {
    let bench = bench(cx);
    bench.app.the_sync_does(cx, |database| {
        change_entry(database, "Bicycle", |mut entry| {
            append_version(&mut entry);
            put(&mut entry, "Contract.pdf", "the newest contract");
        });
    });
    bench.app.wait(cx, A_MOMENT);
    let version = bench.open_the_version(cx);
    let lines = bench.lines(cx);
    bench.app.keys(cx, "escape");
    bench.app.click_on(cx, "fp-version-1");
    bench.app.wait(cx, A_MOMENT);
    assert!(bench.version(cx).is_some_and(|other| other != version));
    bench.press(cx, Some(version), &lines[0]);
    assert!(panel().is_none());
}

/// There is one panel, and a line that is on its way takes no second press.
#[gpui::test]
fn a_second_press_does_nothing(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let lines = bench.lines(cx);
    bench.press(cx, None, &lines[0]);
    bench.press(cx, None, &lines[0]);
    bench.press(cx, None, &lines[2]);
    assert_eq!(panel().expect("the first").name, "Contract.pdf");
    bench.choose(cx, "Contract.pdf");
    assert_eq!(bench.files(), 1);
    assert_eq!(bench.says(cx).0, ["“Contract.pdf” is saved."]);
    // And it can be saved again.
    bench.press(cx, None, &lines[0]);
    assert_eq!(bench.says(cx).0, [""; 0], "that is over");
    panel().expect("the panel").answer(None);
    cx.run_until_parked();
    assert_eq!(bench.says(cx).0, [""; 0]);
}

/// While a file is being written, its line takes no press. The panel has closed,
/// so another file can be saved.
#[gpui::test]
fn only_the_line_that_is_on_its_way_takes_no_press(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let lines = bench.lines(cx);
    bench.press(cx, None, &lines[0]);
    let place = bench.folder.path().join("Contract.pdf");
    panel().expect("the panel").answer(Some(place));
    let goes_on = |cx: &mut TestAppContext| {
        let view = &bench.app.view;
        view.read_with(cx, |view, _| view.files.iter().any(OnItsWay::goes_on))
    };
    while cx.update(|cx| asks(cx)) && cx.executor().tick() {}
    assert!(goes_on(cx), "it is being written");
    // Nothing else runs between the two presses.
    let press = |cx: &mut TestAppContext, line: &FileLine| {
        let pressed = bench.app.window.update(cx, |_, window, cx| {
            bench.app.view.update(cx, |view, cx| {
                view.save_file(&by_key(), &bench.key, None, line, window, cx);
                view.files.len()
            })
        });
        pressed.expect("the window")
    };
    assert_eq!(press(cx, &lines[0]), 1);
    assert_eq!(press(cx, &lines[2]), 2);
    cx.run_until_parked();
    assert_eq!(bench.saved("Contract.pdf"), "the new contract");
    assert_eq!(panel().expect("the second").name, "Receipt.pdf");
    panel().expect("the second").answer(None);
    cx.run_until_parked();
}

/// While the panel asks, a press on another line does nothing at all: that line
/// keeps what it says, and nobody looks for its file.
#[gpui::test]
fn a_press_beside_the_panel_does_nothing(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let lines = bench.lines(cx);
    bench.press(cx, None, &lines[2]);
    bench.choose(cx, "Receipt.pdf");
    let mut gone = lines[1].clone();
    gone.id.at = 7;
    bench.press(cx, None, &lines[0]);
    for line in [&lines[2], &gone] {
        bench.press(cx, None, line);
        assert_eq!(bench.says(cx).0, ["“Receipt.pdf” is saved."]);
        assert!(!bench.has_changed(cx));
    }
    assert_eq!(panel().expect("the panel").name, "Contract.pdf");
    panel().expect("the panel").answer(None);
    cx.run_until_parked();
    bench.press(cx, None, &gone);
    assert!(bench.has_changed(cx), "after that it is looked for");
}

/// Nobody presses a button without an answer, also if macOS opens no panel.
#[gpui::test]
fn a_panel_that_does_not_open_is_said_under_the_line(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let lines = bench.lines(cx);
    let says = |cx: &mut TestAppContext| {
        let all = heard::again(&mut bench.app.see(cx));
        let mut texts = all.iter().flat_map(heard::Heard::texts);
        texts.any(|it| it == "Not saved. The save panel did not open. Try again.")
    };
    the_next_does_not_open();
    bench.press(cx, None, &lines[0]);
    assert!(says(cx));
    bench.press(cx, None, &lines[0]);
    assert!(!says(cx));
    panel().expect("the panel").answer(None);
    cx.run_until_parked();
    assert!(!says(cx), "somebody has cancelled");
}

/// The reason stands under the line until the next press.
#[gpui::test]
fn a_refusal_stands_under_the_line(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let lines = bench.lines(cx);
    let vault = bench.folder.path().join("Home.kdbx");
    fs::write(&vault, [0x03, 0xD9, 0xA2, 0x9A, 0x67]).expect("written");
    bench.press(cx, None, &lines[1]);
    bench.choose(cx, "Home.kdbx");
    let all = heard::again(&mut bench.app.see(cx));
    let expected = format!("Not saved. {IS_A_VAULT}");
    let says = |all: &[heard::Heard]| {
        all.iter()
            .flat_map(heard::Heard::texts)
            .any(|it| it == expected)
    };
    assert!(says(&all));
    assert_eq!(bench.says(cx).1, None);
    bench.press(cx, None, &lines[1]);
    let all = heard::again(&mut bench.app.see(cx));
    assert!(!says(&all));
    panel().expect("the panel").answer(None);
}

/// Somebody reads another entry by the time it has failed. Its page has no
/// line for that, so the head of the list says which file it was.
#[gpui::test]
fn a_refusal_that_comes_late_names_the_file(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let lines = bench.lines(cx);
    let vault = bench.folder.path().join("Home.kdbx");
    fs::write(&vault, [0x03, 0xD9, 0xA2, 0x9A, 0x67]).expect("written");
    for (place, news) in [
        (
            "Home.kdbx",
            Some(format!("“Contract.pdf” was not saved. {IS_A_VAULT}")),
        ),
        ("Contract.pdf", None),
    ] {
        bench.app.pick(cx, "Bicycle");
        bench.app.wait(cx, A_MOMENT);
        bench.press(cx, None, &lines[0]);
        bench.app.pick(cx, "Garden");
        bench.choose(cx, place);
        assert_eq!(bench.says(cx).1, news);
        bench.app.pick(cx, "Bicycle");
        assert_eq!(bench.says(cx).0, [""; 0], "not on its page");
    }
}

/// What is on the screen by then can have a file of the same name, and says
/// nothing of the other one.
#[gpui::test]
fn a_refusal_stands_under_no_other_line(cx: &mut TestAppContext) {
    let bench = bench(cx);
    bench.app.the_sync_does(cx, |database| {
        for title in ["Bicycle", "Garden"] {
            change_entry(database, title, |mut entry| {
                put(&mut entry, "Contract.pdf", "one of the same name");
                entry.times.last_modification = None;
                append_version(&mut entry);
                entry.times.last_modification = None;
            });
        }
    });
    let vault = bench.folder.path().join("Home.kdbx");
    fs::write(&vault, [0x03, 0xD9, 0xA2, 0x9A, 0x67]).expect("written");
    let news = format!("“Contract.pdf” was not saved. {IS_A_VAULT}");
    type Way = fn(&Bench, &mut TestAppContext);
    let ways: [(&str, Way); 4] = [
        ("another entry", |bench, cx| {
            bench.app.pick(cx, "Garden");
        }),
        ("a version", |bench, cx| {
            bench.open_the_version(cx);
        }),
        ("the form", |bench, cx| {
            bench.app.keys(cx, "cmd-e");
            assert!(bench.app.is_editing(cx));
        }),
        ("the page about a version", |bench, cx| {
            bench.app.dispatch(cx, &OpenWhatsNew);
            assert!(bench.app.news_pane(cx).is_some());
        }),
    ];
    for (name, way) in ways {
        bench.app.pick(cx, "Garden");
        bench.app.pick(cx, "Bicycle");
        bench.app.wait(cx, A_MOMENT);
        let lines = bench.lines(cx);
        bench.press(cx, None, &lines[0]);
        way(&bench, cx);
        bench.choose(cx, "Home.kdbx");
        assert_eq!(bench.says(cx).1.as_ref(), Some(&news), "{name}");
        assert!(bench.app.news_pane(cx).is_none(), "nothing lies over it");
    }
}

/// The head of the list has a few lines. What went wrong is what somebody has
/// to read there, so a long name is cut in its middle. VoiceOver has all of it.
#[gpui::test]
fn a_long_name_leaves_room_for_the_reason(cx: &mut TestAppContext) {
    const LONG: &str = "Photos and receipts of the bicycle with its number 2026-03-14.jpeg";
    let bench = bench(cx);
    bench.app.the_sync_does(cx, |database| {
        change_entry(database, "Bicycle", |mut entry| put(&mut entry, LONG, "x"));
    });
    let lines = bench.lines(cx);
    let vault = bench.folder.path().join("Home.kdbx");
    fs::write(&vault, [0x03, 0xD9, 0xA2, 0x9A, 0x67]).expect("written");
    let drawn = |cx: &mut TestAppContext| {
        bench
            .app
            .view
            .read_with(cx, |view, cx| match view.says(cx) {
                Some(Says::News(words, says)) => (words.to_string(), says.to_string()),
                _ => panic!("it says nothing"),
            })
    };
    for (name, short) in [
        (LONG, "Photos and receipt…er 2026-03-14.jpeg"),
        ("Contract.pdf", "Contract.pdf"),
    ] {
        bench.app.pick(cx, "Bicycle");
        bench.app.wait(cx, A_MOMENT);
        let line = lines.iter().find(|line| line.name == name);
        bench.press(cx, None, line.expect("its line"));
        bench.app.pick(cx, "Garden");
        bench.choose(cx, "Home.kdbx");
        let expected = [short, name].map(|name| format!("“{name}” was not saved. {IS_A_VAULT}"));
        let (words, says) = drawn(cx);
        assert_eq!([words, says], expected);
        let all = heard::again(&mut bench.app.see(cx));
        assert!(heard::read_out(&all).contains(&(expected[1].as_str(), Live::Polite)));
    }
    // Both go together with the next press.
    let left = bench.app.with(cx, |view, window, cx| {
        view.acted(window, cx);
        (view.news.clone(), view.news_in_short.clone())
    });
    assert_eq!(left, (None, None));
    // What is said after that has its own words.
    bench
        .app
        .with(cx, |view, _, cx| view.say("Something else", cx));
    assert_eq!(drawn(cx).0, "Something else");
}

/// Another Mac puts another contract into the entry.
fn a_new_contract(database: &mut Database) {
    change_entry(database, "Bicycle", |mut entry| {
        put(&mut entry, "Contract.pdf", "the newest contract");
        let later = chrono::Utc::now() + chrono::TimeDelta::minutes(1);
        entry.times.last_modification = Some(later.naive_utc());
    });
}

/// "Saved" is about the file that was there, not about the one that has its
/// name now, whether that comes before the end or after it.
#[gpui::test]
fn a_change_takes_back_what_the_line_says(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let lines = bench.lines(cx);
    bench.press(cx, None, &lines[0]);
    bench.choose(cx, "Contract.pdf");
    assert_eq!(bench.says(cx).0.len(), 1);
    bench.app.the_sync_does(cx, a_new_contract);
    assert_eq!(bench.says(cx).0, [""; 0]);

    bench.press(cx, None, &lines[0]);
    bench.app.the_sync_does(cx, |database| {
        change_entry(database, "Bicycle", |mut entry| {
            entry.times.last_modification = None;
        });
    });
    bench.choose(cx, "Contract.pdf");
    assert_eq!(bench.saved("Contract.pdf"), "the newest contract");
    assert_eq!(
        bench.says(cx).0,
        [""; 0],
        "nor of what changed before the end"
    );
}

/// A refusal is never without a word, also when the entry has changed.
#[gpui::test]
fn a_refusal_is_said_after_a_change(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let lines = bench.lines(cx);
    let vault = bench.folder.path().join("Home.kdbx");
    fs::write(&vault, [0x03, 0xD9, 0xA2, 0x9A, 0x67]).expect("written");
    bench.press(cx, None, &lines[0]);
    bench.app.the_sync_does(cx, a_new_contract);
    bench.choose(cx, "Home.kdbx");
    let news = format!("“Contract.pdf” was not saved. {IS_A_VAULT}");
    assert_eq!(bench.says(cx).1, Some(news));
}

/// Without an entry there is no list, and the slip says it. It names a file out
/// of the vault, so a lock takes it along, whichever of the two came first.
#[gpui::test]
fn no_lock_screen_names_a_file(cx: &mut TestAppContext) {
    for fails_first in [true, false] {
        let mut cx = cx.new_app();
        let cx = &mut cx;
        let bench = bench(cx);
        let lines = bench.lines(cx);
        let vault = bench.folder.path().join("Home.kdbx");
        fs::write(&vault, [0x03, 0xD9, 0xA2, 0x9A, 0x67]).expect("written");
        let the_last_entry_goes = |cx: &mut TestAppContext| {
            bench.app.the_sync_does(cx, |database| {
                change_entry(database, "Bicycle", |entry| entry.remove());
                change_entry(database, "Garden", |entry| entry.remove());
            });
        };
        bench.press(cx, None, &lines[0]);
        bench.app.pick(cx, "Garden");
        if fails_first {
            bench.choose(cx, "Home.kdbx");
            the_last_entry_goes(cx);
        } else {
            the_last_entry_goes(cx);
            bench.choose(cx, "Home.kdbx");
        }
        let names_it = |cx: &mut TestAppContext| {
            let all = heard::again(&mut bench.app.see(cx));
            let mut texts = all.iter().flat_map(heard::Heard::texts);
            texts.any(|text| text.contains("Contract"))
        };
        assert!(bench.app.at(cx, "fp-slip").is_some() && names_it(cx));
        bench.app.lock(cx);
        assert!(!names_it(cx), "fails first: {fails_first}");
        assert!(bench.app.at(cx, "fp-slip").is_none());
    }
}

/// A lock closes the panel, and nothing of it is there behind the lock.
#[gpui::test]
fn a_lock_ends_it(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let lines = bench.lines(cx);
    bench.press(cx, None, &lines[0]);
    let up = panel().expect("the panel");
    bench.app.lock(cx);
    assert!(panel().is_none());
    assert_eq!(up.name, "Contract.pdf");
    let left = bench.app.view.read_with(cx, |view, _| view.files.len());
    assert_eq!((left, bench.files()), (0, 0));
    bench.app.unlock(cx, "Work", with_files());
    bench.app.lock_screen_is_gone(cx);
    bench.app.pick(cx, "Bicycle");
    assert_eq!(bench.says(cx), (vec![], None));
}

/// The lines after the fifth are folded again once somebody comes back, and one
/// that is not there says nothing.
#[gpui::test]
fn a_refusal_needs_its_line(cx: &mut TestAppContext) {
    let bench = bench(cx);
    bench.app.the_sync_does(cx, |database| {
        change_entry(database, "Bicycle", |mut entry| {
            for number in 0..9 {
                put(&mut entry, &format!("Bill {number}.txt"), "paid");
            }
        });
    });
    let vault = bench.folder.path().join("Home.kdbx");
    fs::write(&vault, [0x03, 0xD9, 0xA2, 0x9A, 0x67]).expect("written");
    bench.app.wait(cx, A_MOMENT);
    bench.app.with(cx, |view, window, cx| {
        view.more_files(&by_key(), &bench.key, None, window, cx);
    });
    let folded = bench.lines(cx)[7].clone();
    bench.press(cx, None, &folded);
    bench.app.pick(cx, "Garden");
    bench.app.pick(cx, "Bicycle");
    assert_eq!(bench.lines(cx).len(), 5);
    bench.choose(cx, "Home.kdbx");
    let news = format!("“{}” was not saved. {IS_A_VAULT}", folded.name);
    assert_eq!(bench.says(cx).1, Some(news));
}

/// The button is gray until the file is saved or the panel is closed, also when
/// a sync changes the entry meanwhile.
#[gpui::test]
fn the_button_waits_with_its_file(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let lines = bench.lines(cx);
    let takes_a_press = |cx: &mut TestAppContext| {
        let all = heard::again(&mut bench.app.see(cx));
        let verbs = all.iter().filter(|node| node.name.starts_with("Save “"));
        verbs.map(|node| node.pressable).collect::<Vec<_>>()
    };
    assert_eq!(takes_a_press(cx), [true; 3]);
    bench.press(cx, None, &lines[0]);
    assert_eq!(takes_a_press(cx), [false, true, true]);
    bench.app.the_sync_does(cx, a_new_contract);
    assert_eq!(takes_a_press(cx), [false, true, true]);
    panel().expect("the panel").answer(None);
    cx.run_until_parked();
    assert_eq!(takes_a_press(cx), [true; 3]);
}

/// "Files" stands once, beside the first of them.
#[gpui::test]
fn the_files_have_one_label(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let all = heard::again(&mut bench.app.see(cx));
    let values = all.iter().map(|node| node.value.as_str());
    let files: Vec<&str> = values
        .filter(|it| [".pdf", ".jpg"].iter().any(|end| it.contains(end)))
        .collect();
    assert_eq!(
        files,
        ["Files, Contract.pdf", "Picture.jpg, empty", "Receipt.pdf"]
    );
}

/// The answer to a press goes with the next one, and what became of a sign-in
/// stays. It stands on the page of its entry alone.
#[gpui::test]
fn an_answer_stands_with_its_entry(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let other = bench.app.id(cx, "Garden");
    bench.app.with(cx, |view, window, cx| {
        let failed = Told::Failed("It did not work.".into());
        view.tell(&bench.key, failed.clone(), cx);
        view.acted(window, cx);
        assert!(view.told.as_ref().is_some_and(|told| told.1 == failed));
        view.tell(&bench.key, Told::HasChanged, cx);
    });
    assert!(bench.has_changed(cx));
    bench.app.with(cx, |view, window, cx| {
        view.acted(window, cx);
        assert!(view.told.is_none());
        view.tell(&other, Told::HasChanged, cx);
    });
    assert!(!bench.has_changed(cx));
}

/// The file of the line is gone, and its button with it.
#[gpui::test]
fn the_keyboard_does_not_stay_on_a_line_that_is_gone(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let gone = bench.lines(cx)[0].clone();
    bench.app.keys(cx, "tab");
    assert!(!bench.app.list_has_the_keyboard(cx));
    bench.app.with(cx, |view, window, cx| {
        view.state.update(cx, |state, _| {
            state.document_for_test().synced_for_test(|database| {
                change_entry(database, "Bicycle", |mut entry| {
                    entry.remove_attachment_by_name("Contract.pdf");
                });
            });
        });
        view.save_file(&by_key(), &bench.key, None, &gone, window, cx);
        // Not only with the next frame, when the window looks for a lost one.
        assert!(view.list_focus.is_focused(window));
    });
    assert!(bench.has_changed(cx));
}

/// Each page shows the rest of its own files, and a press that was drawn for
/// another one shows none.
#[gpui::test]
fn the_rest_belongs_to_one_page(cx: &mut TestAppContext) {
    let bench = bench(cx);
    bench.app.the_sync_does(cx, |database| {
        change_entry(database, "Bicycle", |mut entry| {
            for number in 0..9 {
                put(&mut entry, &format!("Bill {number}.txt"), "paid");
            }
            append_version(&mut entry);
        });
    });
    bench.app.wait(cx, A_MOMENT);
    let other = bench.app.id(cx, "Garden");
    for (key, count) in [(&other, 5), (&bench.key, 12)] {
        bench.app.with(cx, |view, window, cx| {
            view.more_files(&by_key(), key, None, window, cx);
        });
        assert_eq!(bench.lines(cx).len(), count);
    }
    bench.open_the_version(cx);
    assert_eq!(bench.lines(cx).len(), 5);
}

/// Which files somebody has saved is not for whoever sits here next.
#[gpui::test]
fn a_lock_forgets_the_files(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let lines = bench.lines(cx);
    bench.press(cx, None, &lines[0]);
    bench.choose(cx, "Mine.pdf");
    let kept = |cx: &mut TestAppContext| {
        let view = &bench.app.view;
        view.read_with(cx, |view, _| view.files.len())
    };
    assert_eq!(kept(cx), 1);
    bench.app.lock(cx);
    assert_eq!(kept(cx), 0);
}

/// The rest of the files comes with a press, and the keyboard goes on with
/// the first of them.
#[gpui::test]
fn the_keyboard_goes_on_with_the_rest(cx: &mut TestAppContext) {
    let bench = bench(cx);
    bench.app.the_sync_does(cx, |database| {
        change_entry(database, "Bicycle", |mut entry| {
            for number in 0..9 {
                put(&mut entry, &format!("Bill {number}.txt"), "paid");
            }
        });
    });
    assert_eq!(bench.lines(cx).len(), 5);
    for by_mouse in [false, true] {
        bench.app.keys(cx, "tab");
        bench.app.wait(cx, A_MOMENT);
        let click = match by_mouse {
            true => ClickEvent::Mouse(MouseClickEvent::default()),
            false => by_key(),
        };
        bench.app.with(cx, |view, window, cx| {
            view.more_files(&click, &bench.key, None, window, cx);
        });
        assert_eq!(bench.lines(cx).len(), 12);
        assert_eq!(bench.app.list_has_the_keyboard(cx), by_mouse);
        if by_mouse {
            // The second half of a double click.
            let sixth = bench.lines(cx)[5].clone();
            bench.press(cx, None, &sixth);
            assert!(panel().is_none());
        }
        if !by_mouse {
            bench.app.tap(cx, "enter");
            assert_eq!(panel().expect("the panel").name, "Bill 5.txt");
            panel().expect("the panel").answer(None);
            cx.run_until_parked();
        }
        let first_new = |cx: &mut TestAppContext| {
            let view = &bench.app.view;
            view.read_with(cx, |view, cx| view.page_pane.read(cx).new_file.0)
        };
        assert_eq!(first_new(cx), Some(bench.lines(cx)[5].id.number()));
        bench.app.pick(cx, "Garden");
        // It can have a file of the same name.
        assert_eq!(first_new(cx), None);
        bench.app.pick(cx, "Bicycle");
        assert_eq!(bench.lines(cx).len(), 5);
    }
}

/// A sync takes the other files away between the frame and the press. There is
/// no new line, and the button is gone, so the keyboard goes back to the list.
#[gpui::test]
fn the_keyboard_does_not_stay_where_nothing_is(cx: &mut TestAppContext) {
    let bench = bench(cx);
    bench.app.the_sync_does(cx, |database| {
        change_entry(database, "Bicycle", |mut entry| {
            for number in 0..9 {
                put(&mut entry, &format!("Bill {number}.txt"), "paid");
            }
        });
    });
    bench.app.wait(cx, A_MOMENT);
    bench.app.keys(cx, "tab");
    assert!(!bench.app.list_has_the_keyboard(cx));
    bench.app.with(cx, |view, window, cx| {
        view.state.update(cx, |state, _| {
            state.document_for_test().synced_for_test(|database| {
                change_entry(database, "Bicycle", |mut entry| {
                    for number in 0..9 {
                        entry.remove_attachment_by_name(&format!("Bill {number}.txt"));
                    }
                });
            });
        });
        view.more_files(&by_key(), &bench.key, None, window, cx);
        // Not only with the next frame, when the window looks for a lost one.
        assert!(view.list_focus.is_focused(window));
    });
    assert_eq!(bench.lines(cx).len(), 3);
    assert!(bench.app.list_has_the_keyboard(cx));
}
