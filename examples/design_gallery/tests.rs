//! The gallery's tests.
//!
//! `cargo test` builds every example, and runs the tests inside this one
//! because its `[[example]]` entry in `Cargo.toml` says `test = true`. They
//! draw the same view the gallery window shows, headless. They hold that
//! the pages name every component module, that every page draws in every
//! mode, at both text sizes and in both languages, that the keys switch
//! them, that the Kit page holds every glyph the app draws again, that a
//! copy or a cut leaves the sample secret in its masked field, that the
//! pictures are those the words ask for and the same in every run, and, by
//! reading the gallery's source, that it builds no component of its own and
//! reads nothing.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use ferrispass::app::settings::TextSize;
use ferrispass::i18n::Language;
use ferrispass::tr;
use ferrispass::ui::ds::components::main_window::{
    EntryColumn, EntryShape, FieldLine, LiveLine, WindowGround,
};
use ferrispass::ui::ds::tokens::dimension;
use ferrispass::ui::ds::{self, ActiveTokens as _, Mode};
use gpui::{
    AnyElement, AnyView, App, AppContext as _, Context, Entity, Focusable as _, IntoElement,
    KeyContext, Keystroke, ParentElement as _, Render, StyleRefinement, Styled as _,
    TestAppContext, VisualTestContext, Window, div, px,
};
use gpui_component::Root;
use gpui_component::input::InputState;

use crate::gallery::{self, Gallery, Ground, Look};
use crate::main_window::editor::Moment;
use crate::main_window::{self, Scene};
use crate::pages::{self, Page, SECRET};
use crate::pictures;

/// This file, which the scans of the gallery's source leave out: it names
/// what they look for.
const THIS_FILE: &str = "tests.rs";

/// The mode of the old screens' colors and the language are one setting
/// for the whole process. The tests that change them hold this.
fn lock() -> MutexGuard<'static, ()> {
    static LOOK: Mutex<()> = Mutex::new(());
    LOOK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The gallery as its window shows it: started as `main` starts it, under
/// the Kit's `Root`.
fn open(cx: &mut TestAppContext) -> (Entity<Gallery>, &mut VisualTestContext) {
    cx.update(gallery::init);
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| Gallery::new(window, cx));
        made = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.run_until_parked();
    (made.expect("the gallery view"), cx)
}

/// Draws a frame and says whether `page` is in it, in `look`: its outer
/// element laid out, the tokens and the window's text size those of the
/// look, the catalogues read in its language.
fn assert_shows(cx: &mut VisualTestContext, page: Page, look: Look) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds(page.selector()).is_some(),
        "{page:?} is not drawn in {look:?}"
    );
    let points = ds::text_size_points(look.text_size);
    let (mode, text_size, rem) = cx.update(|window, cx| {
        (
            cx.ds().mode,
            cx.ds().text_size,
            f32::from(window.rem_size()),
        )
    });
    assert_eq!(mode, look.mode, "{page:?} in {look:?}");
    assert_eq!(text_size, points, "{page:?} in {look:?}");
    assert_eq!(rem, points, "{page:?} in {look:?}");
    assert_eq!(&*rust_i18n::locale(), look.language.code(), "{page:?}");
}

/// The looks a page is drawn in: all of them. The states of the editor are
/// many windows made of the same parts, so four looks do for each, which have
/// every mode and both text sizes in both languages between them.
fn looks_of(page: Page) -> Vec<Look> {
    let mut looks = Vec::new();
    for (at, mode) in Mode::ALL.into_iter().enumerate() {
        for text_size in [TextSize::Standard, TextSize::Large] {
            for language in Language::ALL {
                let large = text_size == TextSize::Large;
                let german = language == Language::German;
                if !matches!(page, Page::Editor(_))
                    || at == 2 * usize::from(large) + usize::from(german)
                {
                    looks.push(Look {
                        mode,
                        text_size,
                        language,
                        ground: Ground::Patina,
                    });
                }
            }
        }
    }
    looks
}

#[gpui::test]
fn every_page_renders_in_every_mode_size_and_language(cx: &mut TestAppContext) {
    let _lock = lock();
    let (gallery, cx) = open(cx);
    let mut cancel = BTreeMap::new();
    for page in Page::ALL.iter().copied() {
        for look in looks_of(page) {
            cx.update(|window, cx| {
                gallery.update(cx, |gallery, cx| {
                    gallery.show(page, cx);
                    gallery.set_look(look, window, cx);
                })
            });
            assert_shows(cx, page, look);
            cancel.insert(look.language.code(), tr!("common.cancel"));
        }
    }
    // The text keys follow the language the gallery sets, although the app
    // itself shows English only for now.
    assert_eq!(&*cancel["en"], "Cancel");
    assert_eq!(&*cancel["de"], "Abbrechen");
}

/// What a window put together from the parts shows.
#[derive(Clone, Copy, Debug)]
enum Shown {
    /// An entry of the vault of a page.
    Open(Scene),
    /// The editor in one of its states, or the entry before and after.
    Edited(Moment),
}

/// Both sizes of the design, with everything a window shows.
fn composed() -> impl Iterator<Item = ((f32, f32), Shown)> {
    let scenes = [
        Scene::Work,
        Scene::ManyFolders,
        Scene::Private,
        Scene::NoFolders,
    ];
    let shown: Vec<_> = scenes
        .map(Shown::Open)
        .into_iter()
        .chain(Moment::ALL.map(Shown::Edited))
        .collect();
    SIZES
        .into_iter()
        .flat_map(move |size| shown.clone().into_iter().map(move |shown| (size, shown)))
}

const SIZES: [(f32, f32); 2] = [(1180., 760.), (900., 600.)];

/// A window put together from the parts, as one of its pages shows it, and
/// how often it was drawn.
struct Composed {
    samples: main_window::Samples,
    size: (f32, f32),
    shown: Shown,
    draws: Rc<Cell<usize>>,
}

impl Render for Composed {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draws.set(self.draws.get() + 1);
        let (width, height) = self.size;
        match self.shown {
            Shown::Open(scene) => main_window::window(&self.samples, scene, width, height, cx),
            Shown::Edited(moment) => {
                main_window::editor::window(&self.samples, moment, self.size, cx)
            }
        }
    }
}

fn compose(
    cx: &mut TestAppContext,
    (size, shown): ((f32, f32), Shown),
) -> (Rc<Cell<usize>>, &mut VisualTestContext) {
    let draws = Rc::new(Cell::new(0));
    let count = draws.clone();
    let cx = shown_in_a_window(cx, |window, cx| {
        let mut samples = main_window::Samples::new(size.0 < 1000., window, cx);
        samples.rings = false;
        cx.new(|_| Composed {
            samples,
            size,
            shown,
            draws: count,
        })
    });
    (draws, cx)
}

/// A window with `view`, in the look the gallery starts with.
fn shown_in_a_window<V: Render>(
    cx: &mut TestAppContext,
    view: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> &mut VisualTestContext {
    cx.update(|cx| {
        if !cx.has_global::<gpui_component::Theme>() {
            gallery::init(cx);
        }
    });
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = view(window, cx);
        Root::new(view, window, cx)
    });
    cx.run_until_parked();
    cx
}

/// A window has one copper surface: the main action, or in the editor the
/// button that saves, also while the bar asks, and none while that waits for
/// something. Selection, focus and the thread of a copy do not count
/// themselves.
#[cfg(debug_assertions)]
#[gpui::test]
fn a_composed_window_has_one_copper_surface(cx: &mut TestAppContext) {
    let _lock = lock();
    for composed in composed() {
        let (_, cx) = compose(cx, composed);
        let surfaces = cx.update(|window, cx| ds::components::copper::surfaces(window, cx));
        let waits = matches!(composed.1, Shown::Edited(moment) if moment.is_calm());
        assert_eq!(surfaces, usize::from(!waits), "{composed:?}");
    }
}

/// Nothing in a window draws again while nothing changes.
#[gpui::test]
fn a_composed_window_rests(cx: &mut TestAppContext) {
    let _lock = lock();
    for composed in composed() {
        let (draws, cx) = compose(cx, composed);
        let before = draws.get();
        assert!(before > 0, "it was drawn");
        for _ in 0..60 {
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
        }
        assert_eq!(draws.get(), before, "{composed:?} drew again");
    }
}

/// One part of a window in a view of its own, and how often it was drawn.
struct Counted {
    draws: Rc<Cell<usize>>,
    build: Box<dyn Fn(&App) -> AnyElement>,
}

impl Render for Counted {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draws.set(self.draws.get() + 1);
        (self.build)(cx)
    }
}

/// While a copy counts down in an entry, the sidebar and the list are not
/// drawn, given that the window keeps each in a view and caches it. The entry
/// around the line is, once a second: GPUI draws the views a changed one
/// stands in.
#[gpui::test]
fn a_countdown_leaves_the_sidebar_and_the_list_alone(cx: &mut TestAppContext) {
    struct Whole([Entity<Counted>; 3]);
    impl Render for Whole {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let [sidebar, list, entry] = self
                .0
                .clone()
                .map(|part| AnyView::from(part).cached(StyleRefinement::default().size_full()));
            div().w(px(1180.)).h(px(760.)).child(
                WindowGround::new(entry)
                    .list(px(320.), list)
                    .sidebar(px(224.), sidebar),
            )
        }
    }

    let _lock = lock();
    let draws: [Rc<Cell<usize>>; 3] = Default::default();
    let counts = draws.clone();
    let cx = shown_in_a_window(cx, |window, cx| {
        let samples = Rc::new(main_window::Samples::new(false, window, cx));
        let until = cx.background_executor().now() + Duration::from_secs(10);
        let line = LiveLine::seconds(
            until,
            |left, _, _| {
                let left = format!("{} s", left.as_secs());
                FieldLine::secret("password", EntryShape::default(), "Password")
                    .copied(left.clone(), left, "Password copied")
                    .into_any_element()
            },
            cx,
        );
        let (places, rows) = (samples.clone(), samples);
        type Build = Box<dyn Fn(&App) -> AnyElement>;
        let builds: [Build; 3] = [
            Box::new(move |cx| main_window::sidebar(&places, Scene::Work, cx).into_any_element()),
            Box::new(move |cx| {
                main_window::entries(&rows, Scene::Work, true, cx).into_any_element()
            }),
            Box::new(move |_| {
                EntryColumn::new("entry", "Entry", EntryShape::default())
                    .child(line.clone())
                    .into_any_element()
            }),
        ];
        let mut parts = builds
            .into_iter()
            .zip(counts)
            .map(|(build, draws)| cx.new(|_| Counted { draws, build }));
        let parts = std::array::from_fn(|_| parts.next().expect("three parts"));
        cx.new(|_| Whole(parts))
    });
    let before = draws.each_ref().map(|draws| draws.get());
    for _ in 0..20 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
    let after = draws.each_ref().map(|draws| draws.get());
    let [sidebar, list, entry] = std::array::from_fn(|at| after[at] - before[at]);
    assert_eq!((sidebar, list), (0, 0), "sidebar and list");
    assert_eq!(entry, 10, "once for each of the ten seconds, then never");
}

/// Somebody who starts to edit finds the tile and the name at the height they had.
/// The room of the main action is gone, so what is below the head comes up, all of
/// it by the same amount: the user, the password and its dots stay as far apart as
/// they were. Nothing goes down, and nothing moves sideways, except that the tile
/// and the labels go to the left where the narrow entry has less room for them.
#[gpui::test]
fn only_the_fields_come_up_when_somebody_starts_to_edit(cx: &mut TestAppContext) {
    let _lock = lock();
    let looks = [
        (SIZES[0], TextSize::Standard, 0.),
        (SIZES[0], TextSize::Large, 0.),
        (SIZES[1], TextSize::Standard, dimension::SPACE_8),
    ];
    for language in Language::ALL {
        for (size, text_size, left) in looks {
            let at = format!("{size:?} {text_size:?} {language:?}");
            let look = Look {
                text_size,
                language,
                ..Look::FIRST
            };
            let place = |cx: &mut TestAppContext, moment: Moment| {
                let mut name = None;
                let cx = shown_in_a_window(cx, |window, cx| {
                    look.apply(cx);
                    let narrow = size.0 < 1000.;
                    let samples = main_window::Samples::new(narrow, window, cx);
                    name = Some(samples.field("city-name").clone());
                    let draws = Rc::default();
                    let shown = Shown::Edited(moment);
                    cx.new(|_| Composed {
                        samples,
                        size,
                        shown,
                        draws,
                    })
                });
                let [user, password] = [tr!("editor.label.user"), tr!("editor.label.password")]
                    .map(|label| &*format!("fp-label {label}").leak());
                let part = |cx: &mut VisualTestContext, part| {
                    let bounds = cx.debug_bounds(part);
                    bounds.unwrap_or_else(|| panic!("{at}: {part}"))
                };
                let title = if moment.reads() {
                    part(cx, "fp-entry-title")
                } else {
                    let name = name.expect("the field");
                    let bounds = cx.update(|_, cx| name.read(cx).range_to_bounds(&(0..4)));
                    bounds.expect("the name")
                };
                let tile = part(cx, "fp-entry-tile");
                let dots = part(cx, "fp-field-dots");
                let labels = [user, password].map(|label| part(cx, label));
                let [user, password] = labels;
                (
                    [title.left(), dots.left()],
                    [user.right(), password.right(), tile.right()],
                    [tile.center().y, title.center().y],
                    // The box of a label that is read may be taller.
                    [user.top(), password.top(), dots.center().y],
                )
            };
            let read = place(cx, Moment::Read);
            for moment in [Moment::EditHidden, Moment::Edit] {
                let edited = place(cx, moment);
                for (read, edited) in read.0.iter().zip(&edited.0) {
                    let off = (*read - *edited).abs();
                    assert!(off <= px(0.5), "{at} {moment:?}: {read:?} {edited:?}");
                }
                for (read, edited) in read.1.iter().zip(&edited.1) {
                    let off = *read - *edited - px(left * ds::text_size_points(text_size) / 13.);
                    assert!(off.abs() <= px(0.5), "{at} {moment:?}: {read:?} {edited:?}");
                }
                for (read, edited) in read.2.iter().zip(&edited.2) {
                    let off = (*read - *edited).abs();
                    assert!(off <= px(0.5), "{at} {moment:?}: {read:?} {edited:?}");
                }
                let up: [_; 3] = std::array::from_fn(|part| read.3[part] - edited.3[part]);
                assert!(up[0] > px(0.5), "{at} {moment:?}: they come up, {up:?}");
                for part in up {
                    let apart = (part - up[0]).abs();
                    assert!(apart <= px(0.5), "{at} {moment:?}: together, {up:?}");
                }
            }
        }
    }
    cx.update(|cx| Look::FIRST.apply(cx));
}

/// Tab goes through every control of a window and back to the first, and
/// each shows one ring: inside its edge in the rows, the search and the
/// values, outside it everywhere else. An open list marks a row instead. Each
/// stop is a drawing of the whole window, so the states of the editor take
/// turns with the two sizes.
#[gpui::test]
fn every_control_of_a_composed_window_shows_its_ring(cx: &mut TestAppContext) {
    let _lock = lock();
    let turn = |(size, shown): &((f32, f32), Shown)| match shown {
        Shown::Open(_) => true,
        Shown::Edited(moment) => {
            let at = Moment::ALL.iter().position(|known| known == moment);
            *size == SIZES[at.expect("a state") % 2]
        }
    };
    for composed in composed().filter(turn) {
        // Three zones, the search and the list, and then the values.
        let inside = 5 + match composed.1 {
            Shown::Open(Scene::Work | Scene::ManyFolders | Scene::NoFolders) => 2,
            Shown::Open(Scene::Private) => 4,
            Shown::Edited(Moment::Read | Moment::After | Moment::AfterUnsaved) => 3,
            Shown::Edited(Moment::WorkAfter) => 2,
            // The ring of a field is outside its edge.
            Shown::Edited(_) => 0,
        };
        let (_, cx) = compose(cx, composed);
        cx.simulate_keystrokes("tab");
        let mut stops = Vec::new();
        let (mut inner, mut outer, mut marks) = (0, 0, 0);
        let lists = cx.debug_bounds("fp-drop-list").iter().count();
        loop {
            cx.update(|window, cx| {
                window.focus_next(cx);
                window.refresh();
                window.draw(cx).clear(cx);
            });
            let focus = cx.update(|window, cx| window.focused(cx)).expect("a stop");
            if stops.contains(&focus) {
                break;
            }
            stops.push(focus);
            let rings = ["fp-focus-ring-inside", "fp-focus-ring"]
                .map(|ring| cx.debug_bounds(ring).is_some());
            match rings {
                [true, false] => inner += 1,
                [false, true] => outer += 1,
                [false, false] if marks < lists => marks += 1,
                _ => panic!("{composed:?}: stop {} has {rings:?}", stops.len()),
            }
        }
        assert_eq!(inner, inside, "{composed:?}, and {outer} outside");
        assert_eq!(marks, lists, "{composed:?}");
        assert!(outer > 5, "{composed:?}: {outer} outside");
    }
}

/// The samples of a private person say nothing about work: no SAP, customer,
/// company or team, and no VPN. The consultant's entry shows that the words
/// are found.
#[test]
fn a_private_vault_says_nothing_about_work() {
    let sources = gallery_sources();
    let words = |file: &str, name: &str| {
        let (_, source) = sources
            .iter()
            .find(|(known, _)| known.ends_with(file))
            .expect("the samples");
        let start = source.find(&format!("fn {name}(")).expect("the function");
        let end = source[start..].find("\n}\n").expect("its end");
        // Everybody is the customer of somebody.
        let source = source[start..start + end]
            .replace("Kundennummer", "")
            .replace("customer number", "");
        let work = regex::Regex::new(
            r"(?i)\bsap|mandant|\bclient|kunde|customer|team|firma|company|vpn|nordhafen|sharepoint",
        )
        .expect("a pattern");
        work.find_iter(&source)
            .map(|word| word.as_str().to_string())
            .collect::<Vec<_>>()
    };
    let window = ["private_groups", "films_entry", "wifi_entry", "mine"];
    let editor = [
        "holiday",
        "city_note",
        "city_note_and_more",
        "papers",
        "all_mine",
        "few",
        "one_folder",
    ];
    let private = window.map(|name| ("main_window.rs", name));
    let private = private
        .into_iter()
        .chain(editor.map(|name| ("editor.rs", name)));
    for (file, name) in private {
        let found = words(file, name);
        assert!(found.is_empty(), "{name}: {found:?}");
    }
    assert!(words("main_window.rs", "sap_entry").len() > 2);
    assert!(words("editor.rs", "nordhafen").len() > 1);
}

/// ↑ and ↓ move through the pages and stop at the first, 1 to 4 pick the
/// mode, + and - the text size, L the language, G the ground.
#[gpui::test]
fn the_keys_switch_the_page_the_mode_the_text_size_and_the_language(cx: &mut TestAppContext) {
    let _lock = lock();
    let (_, cx) = open(cx);
    let mut look = Look::FIRST;
    assert_shows(cx, Page::ALL[0], look);
    cx.simulate_keystrokes("down");
    assert_shows(cx, Page::ALL[1], look);
    cx.simulate_keystrokes("up up");
    assert_shows(cx, Page::ALL[0], look);
    for (key, mode) in [("4", Mode::DarkHc), ("3", Mode::LightHc), ("2", Mode::Dark)] {
        cx.simulate_keystrokes(key);
        look.mode = mode;
        assert_shows(cx, Page::ALL[0], look);
    }
    cx.simulate_keystrokes("+");
    look.text_size = TextSize::Large;
    assert_shows(cx, Page::ALL[0], look);
    cx.simulate_keystrokes("-");
    look.text_size = TextSize::Standard;
    assert_shows(cx, Page::ALL[0], look);
    cx.simulate_keystrokes("l");
    look.language = Language::German;
    assert_shows(cx, Page::ALL[0], look);
    cx.simulate_keystrokes("l 1");
    look.language = Language::English;
    look.mode = Mode::Light;
    assert_shows(cx, Page::ALL[0], look);
    // The other ground changes what the sheet lies on and nothing on it.
    let colors = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.ds().colors);
    let patina = colors(cx);
    cx.simulate_keystrokes("g");
    let neutral = colors(cx);
    assert_ne!(patina.ground_bg, neutral.ground_bg);
    assert_eq!(patina.bg_entry, neutral.bg_entry);
    assert_eq!(patina.accent_fill, neutral.accent_fill);
    cx.simulate_keystrokes("g");
    assert_eq!(colors(cx).ground_bg, patina.ground_bg);
}

/// A text field takes the same keys as text, so the gallery's keys are off
/// while one has focus.
#[gpui::test]
fn the_keys_stay_off_while_a_text_field_has_focus(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gallery::bind_keys(cx);
        let gallery = [KeyContext::parse(gallery::CONTEXT).expect("context")];
        let typing = [
            KeyContext::parse(gallery::CONTEXT).expect("context"),
            KeyContext::parse("Input").expect("context"),
        ];
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        for keys in ["up", "down", "1", "2", "3", "4", "+", "=", "-", "l"] {
            let keystroke =
                Keystroke::parse_with_os(keys, gpui::OperatingSystem::Mac).expect("a keystroke");
            let (bindings, _) =
                keymap.bindings_for_input(std::slice::from_ref(&keystroke), &gallery);
            assert_eq!(bindings.len(), 1, "{keys} in the gallery");
            let (bindings, _) = keymap.bindings_for_input(&[keystroke], &typing);
            assert!(bindings.is_empty(), "{keys} in a text field");
        }
    });
}

// -------------------------------------------------------- clipboard --

/// The text on the clipboard of the test platform, which is not the
/// system's.
fn clipboard_text(cx: &VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

/// Gives `field` the keyboard focus, as a click into it does.
fn focus(cx: &mut VisualTestContext, field: &Entity<InputState>) {
    cx.update(|window, cx| field.update(cx, |state, cx| state.focus(window, cx)));
    cx.run_until_parked();
}

fn focused(cx: &mut VisualTestContext, field: &Entity<InputState>) -> bool {
    cx.update(|window, cx| field.read(cx).focus_handle(cx).is_focused(window))
}

/// The text fields are the Kit's inputs and keep the Kit's copy, cut and
/// paste: Cmd-C in the field with text puts its text on the clipboard. The
/// field that holds the sample secret is masked, and the Kit copies and
/// cuts nothing out of a masked field, so the secret stays in its field
/// and off the clipboard.
#[gpui::test]
fn the_sample_secret_stays_in_its_masked_field(cx: &mut TestAppContext) {
    let _lock = lock();
    let (gallery, cx) = open(cx);
    cx.update(|_, cx| gallery.update(cx, |gallery, cx| gallery.show(Page::TextField, cx)));
    assert_shows(cx, Page::TextField, Look::FIRST);
    let [text, secret] = cx.update(|_, cx| gallery.read(cx).samples().text_and_secret());

    // The keys reach a field, so an unchanged clipboard below means the
    // mask held, not that the keys went nowhere.
    let shown = cx.update(|_, cx| text.read(cx).value().to_string());
    assert!(!shown.is_empty(), "the field with text is empty");
    focus(cx, &text);
    cx.simulate_keystrokes("cmd-a cmd-c");
    assert!(focused(cx, &text), "the copy moved the focus away");
    assert_eq!(clipboard_text(cx), Some(shown.clone()), "a copy in a field");

    focus(cx, &secret);
    for keys in ["cmd-a cmd-c", "cmd-a cmd-x"] {
        cx.simulate_keystrokes(keys);
        assert!(focused(cx, &secret), "{keys} moved the focus away");
        assert_eq!(
            clipboard_text(cx),
            Some(shown.clone()),
            "{keys} in the masked field"
        );
        let value = cx.update(|_, cx| secret.read(cx).value().to_string());
        assert_eq!(value, SECRET, "{keys} took the secret out of its field");
    }
}

// ------------------------------------------------------------ scans --

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// Every `.rs` file under `examples/design_gallery/` but this one, by its
/// path from the repository, with its text.
fn gallery_sources() -> Vec<(String, String)> {
    let gallery = root().join("examples/design_gallery");
    let mut files = Vec::new();
    let mut pending = vec![gallery.clone()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("read the gallery's folder") {
            let path: PathBuf = entry.expect("a directory entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path == gallery.join(THIS_FILE) {
                continue;
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let name = path
                    .strip_prefix(root())
                    .expect("inside the repository")
                    .display()
                    .to_string();
                let text = std::fs::read_to_string(&path).expect("read a gallery file");
                files.push((name, text));
            }
        }
    }
    files.sort();
    let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    for expected in ["main.rs", "gallery.rs", "pages.rs"] {
        assert!(
            names
                .iter()
                .any(|name| name.ends_with(&format!("design_gallery/{expected}"))),
            "the scan does not see {expected}: {names:?}"
        );
    }
    files
}

/// `source` with its comments and the insides of its string and character
/// literals blanked out, line breaks kept, so that a scan reads code alone
/// and finds it on its line.
fn code_only(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                out.push(' ');
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            let mut depth = 0;
            while i < chars.len() {
                let pair = (chars[i], chars.get(i + 1).copied());
                if pair == ('/', Some('*')) {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if pair == ('*', Some('/')) {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    out.push(blank(chars[i]));
                    i += 1;
                }
            }
        } else if c == 'r'
            && (i == 0 || !ident(chars[i - 1]))
            && let Some(quote) = (i + 1..chars.len()).find(|&at| chars[at] != '#')
            && chars[quote] == '"'
        {
            // A raw string: r"..." or r#"..."#.
            let hashes = quote - i - 1;
            out.extend(&chars[i..=quote]);
            i = quote + 1;
            while i < chars.len() {
                let closes =
                    chars[i] == '"' && (1..=hashes).all(|at| chars.get(i + at) == Some(&'#'));
                if closes {
                    out.extend(&chars[i..=i + hashes]);
                    i += hashes + 1;
                    break;
                }
                out.push(blank(chars[i]));
                i += 1;
            }
        } else if c == '"' {
            out.push('"');
            i += 1;
            while i < chars.len() {
                match chars[i] {
                    '\\' => {
                        out.push(' ');
                        out.extend(chars.get(i + 1).map(|&c| blank(c)));
                        i += 2;
                    }
                    '"' => {
                        out.push('"');
                        i += 1;
                        break;
                    }
                    other => {
                        out.push(blank(other));
                        i += 1;
                    }
                }
            }
        } else if c == '\'' && (next == Some('\\') || chars.get(i + 2) == Some(&'\'')) {
            // A character literal, not a lifetime.
            let end = (i + 2..chars.len())
                .find(|&at| chars[at] == '\'')
                .unwrap_or(chars.len() - 1);
            out.push('\'');
            out.extend((i + 1..end).map(|_| ' '));
            out.push('\'');
            i = end + 1;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// The identifiers on each line of `code`, with the line's number.
fn identifiers(code: &str) -> impl Iterator<Item = (usize, &str)> {
    code.lines().enumerate().flat_map(|(at, line)| {
        line.split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .filter(|word| !word.is_empty())
            .map(move |word| (at + 1, word))
    })
}

/// The color tokens that belong to a component rather than to the screen:
/// the aliases, the brand tokens and the component tokens of `ColorSet`.
/// Frames and captions may take the semantic tokens above them.
fn component_tokens() -> BTreeSet<String> {
    let source = std::fs::read_to_string(root().join("src/ui/ds/tokens/generated.rs"))
        .expect("read the tokens");
    let body = source
        .split_once("pub struct ColorSet {")
        .and_then(|(_, rest)| rest.split_once("\n}"))
        .map(|(body, _)| body)
        .expect("the ColorSet struct");
    let mut tokens = BTreeSet::new();
    let mut semantic = true;
    for line in body.lines().map(str::trim) {
        if let Some(heading) = line.strip_prefix("// ") {
            semantic = heading.starts_with("Semantic tokens");
            continue;
        }
        if !semantic
            && let Some(name) = line
                .strip_prefix("pub ")
                .and_then(|rest| rest.split_once(": Color,"))
                .map(|(name, _)| name)
        {
            tokens.insert(name.to_string());
        }
    }
    tokens
}

/// What the components draw on, which the gallery must leave to them: the
/// keycap, the unstyled controls under the button, the list, the canvas of
/// the ring, the spinner, and the Kit's input, switch and button.
const COMPONENT_PARTS: &[&str] = &[
    "Keycap",
    "gpui_base",
    "uniform_list",
    "canvas",
    "Spinner",
    "Input",
];

/// The same, as paths into the Kit.
const KIT_CONTROLS: &[&str] = &[
    "gpui_component::switch",
    "gpui_component::button",
    "gpui_component::spinner",
];

/// Every place in `code`, from `file`, that draws with a component's token
/// or builds what a component draws on.
fn components_built(file: &str, source: &str, component_tokens: &BTreeSet<String>) -> Vec<String> {
    let code = code_only(source);
    let mut found: Vec<String> = identifiers(&code)
        .filter(|(_, word)| component_tokens.contains(*word) || COMPONENT_PARTS.contains(word))
        .map(|(line, word)| format!("{file}:{line}: {word}"))
        .collect();
    for (at, line) in code.lines().enumerate() {
        let squeezed: String = line.split_whitespace().collect();
        for path in KIT_CONTROLS {
            if squeezed.contains(path) {
                found.push(format!("{file}:{}: {path}", at + 1));
            }
        }
    }
    found
}

/// The gallery calls the components and draws frames and captions around
/// them: no color token of a component, so no surface, edge or text in a
/// component's color, and nothing a component draws on, the keycap above
/// all, which the compiler keeps out as well. A frame in a semantic token
/// that copies a component is past this scan.
#[test]
fn the_gallery_builds_no_component_of_its_own() {
    let tokens = component_tokens();
    for token in [
        "button_primary_bg",
        "keycap_bg",
        "row_selected_bg",
        "otp_ring",
    ] {
        assert!(tokens.contains(token), "{token} is a component's token");
    }
    for token in ["bg_window", "text_secondary", "border_separator"] {
        assert!(!tokens.contains(token), "{token} is for frames too");
    }
    let found: Vec<String> = gallery_sources()
        .iter()
        .flat_map(|(file, source)| components_built(file, source, &tokens))
        .collect();
    assert!(
        found.is_empty(),
        "the gallery builds what a component draws:\n{}",
        found.join("\n")
    );

    // The scan sees a token and a part in code, and not in a comment or a
    // string. The keycap's name is built from pieces, so that the scan for
    // keycaps outside the design system does not find this file.
    let keycap = concat!("Key", "cap");
    let sample = format!(
        "div().bg(cx.ds().colors.button_primary_bg.hsla)\n\
         // a keycap_bg in a comment\n\
         .child(\"uniform_list\")\n\
         .child({keycap}::new(&keystroke))\n\
         .child(gpui_component :: switch::Switch::new(\"s\"))"
    );
    assert_eq!(
        components_built("sample.rs", &sample, &tokens),
        [
            "sample.rs:1: button_primary_bg",
            "sample.rs:4: Keycap",
            "sample.rs:5: gpui_component::switch",
        ]
    );
}

/// What the gallery must not read, as it appears in code: settings, the
/// app's state, a vault, files, the environment, the clipboard, and the
/// accessibility settings of macOS, which `ds::apply` takes from the
/// gallery instead.
const READS: &[&str] = &[
    "settings::load",
    "AppSettings",
    "AppState",
    "keepass",
    "KeePass",
    "fs::",
    "File::",
    "env::var",
    "a11y_prefs",
    "Appearance::current",
    "apply_choice",
];

/// The same, in any case.
const READS_ANY_CASE: &[&str] = &["clipboard", "pasteboard"];

fn reads_in(file: &str, source: &str) -> Vec<String> {
    let code = code_only(source);
    let mut found = Vec::new();
    for (at, line) in code.lines().enumerate() {
        let squeezed: String = line.split_whitespace().collect();
        // Makes the folder for the pictures.
        let squeezed = squeezed.replace("std::fs::create_dir_all(folder)", "");
        let lower = squeezed.to_lowercase();
        for read in READS {
            if squeezed.contains(read) {
                found.push(format!("{file}:{}: {read}", at + 1));
            }
        }
        for read in READS_ANY_CASE {
            if lower.contains(read) {
                found.push(format!("{file}:{}: {read}", at + 1));
            }
        }
    }
    found
}

/// The gallery's own code reads no settings, no vault and no clipboard, and
/// leaves the accessibility settings of macOS to `ds::init`, which the app
/// runs the same way at start. A read hidden behind a function of the app
/// that the gallery calls is past this scan, and so are the copy, cut and
/// paste the Kit's inputs keep in the text fields.
#[test]
fn the_gallery_reads_nothing() {
    let found: Vec<String> = gallery_sources()
        .iter()
        .flat_map(|(file, source)| reads_in(file, source))
        .collect();
    assert!(
        found.is_empty(),
        "the gallery reads something:\n{}",
        found.join("\n")
    );

    let sample = "let settings = ferrispass::app::settings::load();\n\
                  /* AppState */ let text = std::fs::read_to_string(path);\n\
                  let label = \"clipboard\";\n\
                  ClipboardService::write_secret(value);";
    assert_eq!(
        reads_in("sample.rs", sample),
        [
            "sample.rs:1: settings::load",
            "sample.rs:2: fs::",
            "sample.rs:4: clipboard",
        ]
    );
}

/// Each page says in `Page::modules` which component modules it shows. Every
/// module in a file of its own that `src/ui/ds/components/mod.rs` declares
/// `pub mod` is named there by some page, and no page names a module that
/// is not there. The test reads those lists, not what a page draws: which
/// component a page shows is for the eye. The keycap is no `pub mod`: it
/// lives inside a shortcut pair or a button and shows on their pages. The
/// copper count, a `pub mod` written inline, is no component.
#[test]
fn every_component_module_has_a_page() {
    let source = std::fs::read_to_string(root().join("src/ui/ds/components/mod.rs"))
        .expect("read the component modules");
    let modules: BTreeSet<String> = code_only(&source)
        .lines()
        .filter_map(|line| line.trim().strip_prefix("pub mod ")?.strip_suffix(';'))
        .map(|name| name.trim().to_string())
        .collect();
    for expected in ["button", "search_line", "vault_badge"] {
        assert!(modules.contains(expected), "the scan reads {expected}");
    }
    assert!(!modules.contains("keycap"), "the keycap is not public");

    let shown: BTreeSet<&str> = Page::ALL
        .iter()
        .flat_map(|page| page.modules())
        .copied()
        .collect();
    let missing: Vec<&String> = modules
        .iter()
        .filter(|module| !shown.contains(module.as_str()))
        .collect();
    assert!(missing.is_empty(), "no page shows {missing:?}");
    let unknown: Vec<&&str> = shown
        .iter()
        .filter(|module| !modules.contains(**module))
        .collect();
    assert!(
        unknown.is_empty(),
        "pages name modules that are gone: {unknown:?}"
    );
}

/// The Kit page holds the glyphs the app draws again in place of the Kit's,
/// which are the files directly under `assets/icons/`, and next to each the
/// Kit's own drawing, not the app's.
#[test]
fn the_kit_page_holds_every_glyph_the_app_draws_again() {
    let mut files: Vec<String> = std::fs::read_dir(root().join("assets/icons"))
        .expect("read assets/icons")
        .map(|entry| entry.expect("a directory entry").path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "svg"))
        .map(|path| {
            let name = path.file_name().expect("a file name").to_string_lossy();
            format!("icons/{name}")
        })
        .collect();
    files.sort();
    assert!(
        files.iter().any(|file| file == "icons/eye.svg"),
        "the scan reads the app's eye: {files:?}"
    );

    let glyphs = pages::kit_glyphs();
    let shown: Vec<&str> = glyphs.iter().map(|glyph| &*glyph.path).collect();
    assert_eq!(
        shown, files,
        "the Kit page and the files under assets/icons/"
    );
    for glyph in &glyphs {
        let app =
            std::fs::read(root().join("assets").join(&*glyph.path)).expect("the app's drawing");
        assert_ne!(app, glyph.kit.as_ref(), "{} beside itself", glyph.path);
    }
}

fn pictures_of(words: &[&str]) -> Vec<String> {
    let words: Vec<String> = words.iter().map(|word| word.to_string()).collect();
    let chosen = pictures::chosen(&words).expect("known words");
    chosen.into_iter().map(|picture| picture.name).collect()
}

#[test]
fn a_page_is_drawn_in_the_two_usual_looks() {
    assert_eq!(
        pictures_of(&["typing-display"]),
        ["typing-display_light_13_en", "typing-display_dark_15_de"]
    );
    assert_eq!(pictures_of(&[]).len(), 2 * Page::ALL.len());
}

#[test]
fn what_nobody_names_is_drawn_both_ways() {
    assert_eq!(
        pictures_of(&["typing-display", "dark-contrast"]),
        [
            "typing-display_dark-contrast_13_en",
            "typing-display_dark-contrast_13_de",
            "typing-display_dark-contrast_15_en",
            "typing-display_dark-contrast_15_de",
        ]
    );
    assert_eq!(
        pictures_of(&["de", "typing-display", "15"]),
        ["typing-display_light_15_de", "typing-display_dark_15_de"]
    );
}

#[test]
fn a_picture_has_the_look_its_name_says() {
    let look = |mode, text_size, language| Look {
        mode,
        text_size,
        language,
        ground: Ground::Patina,
    };
    let (small, large) = (TextSize::Standard, TextSize::Large);
    for (words, expected) in [
        (
            ["light", "13", "en"],
            look(Mode::Light, small, Language::English),
        ),
        (
            ["dark", "15", "de"],
            look(Mode::Dark, large, Language::German),
        ),
        (
            ["light-contrast", "15", "en"],
            look(Mode::LightHc, large, Language::English),
        ),
        (
            ["dark-contrast", "13", "de"],
            look(Mode::DarkHc, small, Language::German),
        ),
    ] {
        let words = ["about"].into_iter().chain(words).map(String::from);
        let chosen = pictures::chosen(&words.collect::<Vec<_>>()).expect("known words");
        let [picture] = &chosen[..] else {
            panic!("one page in one look: {chosen:?}");
        };
        assert_eq!((picture.page, picture.look), (Page::About, expected));
    }
}

#[test]
fn a_word_picks_every_page_with_it_in_its_name() {
    let found = pictures_of(&["glyphs", "light", "13", "en"]);
    assert_eq!(found, ["glyphs_light_13_en", "kit-glyphs_light_13_en"]);
}

#[test]
fn an_unknown_word_lists_the_pages() {
    for unknown in ["setings", ""] {
        let words = ["settings".to_string(), unknown.to_string()];
        let error = pictures::chosen(&words).expect_err("no such page");
        assert!(
            error.starts_with(&format!("no page is called \"{unknown}\"")),
            "{error}"
        );
        assert!(error.lines().any(|line| line == "settings"), "{error}");
    }
}

/// Most Mac disks treat `A.png` and `a.png` as the same file.
#[test]
fn every_picture_has_a_file_of_its_own() {
    let modes = ["light", "dark", "light-contrast", "dark-contrast"];
    let names = pictures_of(&modes);
    assert_eq!(names.len(), 16 * Page::ALL.len());
    let files: BTreeSet<String> = names.iter().map(|name| name.to_lowercase()).collect();
    assert_eq!(files.len(), names.len());
}

#[test]
fn the_pictures_of_a_tall_page_overlap_and_end_where_it_ends() {
    assert_eq!(pictures::tops(px(300.)), [px(0.)]);
    assert_eq!(pictures::tops(px(1600.)), [px(0.)]);
    assert_eq!(pictures::tops(px(1601.)), [px(0.), px(1.)]);
    assert_eq!(pictures::tops(px(4000.)), [px(0.), px(1480.), px(2400.)]);
}

/// Saves the pictures and returns their bytes by file name. They have no text:
/// the macOS text system starts on the main thread only, and a test has a
/// thread of its own.
fn saved(words: &[&str]) -> BTreeMap<String, Vec<u8>> {
    let words: Vec<String> = words.iter().map(|word| word.to_string()).collect();
    let chosen = pictures::chosen(&words).expect("known words");
    let folder = tempfile::tempdir().expect("a folder");
    let no_text = Arc::new(gpui::NoopTextSystem::new());
    pictures::save(&chosen, folder.path(), no_text).expect("the pictures");
    std::fs::read_dir(folder.path())
        .expect("the pictures")
        .map(|file| {
            let file = file.expect("a picture");
            let bytes = std::fs::read(file.path()).expect("a picture");
            (file.file_name().to_string_lossy().into_owned(), bytes)
        })
        .collect()
}

/// Two runs save the same bytes, so a difference between two folders comes
/// from a change in the code.
#[test]
fn the_same_page_gives_the_same_picture() {
    let _look = lock();
    let first = saved(&["switch"]);
    let names: Vec<&str> = first.keys().map(String::as_str).collect();
    assert_eq!(names, ["switch_dark_15_de.png", "switch_light_13_en.png"]);
    assert!(first == saved(&["switch"]), "the pictures differ");
}

/// The first picture of a tall page ends with what the second begins with. Only
/// the last picture may share more than that, so the page needs three.
#[test]
fn a_tall_page_goes_on_in_the_next_picture() {
    let _look = lock();
    let pictures = saved(&["ferris", "dark", "15", "de"]);
    assert!(pictures.len() > 2, "the page has become too short for this");
    let rows = |part: usize| -> Vec<Vec<u8>> {
        let bytes = &pictures[&format!("ferris_dark_15_de_{part}.png")];
        let picture = tiny_skia::Pixmap::decode_png(bytes).expect("a picture");
        let row = picture.width() as usize * 4;
        picture.data().chunks(row).map(<[u8]>::to_vec).collect()
    };
    let (first, second) = (rows(1), rows(2));
    let shared = (pictures::OVERLAP * pictures::SCALE) as usize;
    let end = &first[first.len() - shared..];
    let different: BTreeSet<&Vec<u8>> = end.iter().collect();
    assert!(different.len() > 1, "the page is empty at the edge");
    assert!(end == &second[..shared], "the pictures do not fit together");
}
