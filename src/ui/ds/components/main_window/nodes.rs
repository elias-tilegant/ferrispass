//! What the parts of the main window tell VoiceOver, in one place.
//!
//! Every element that writes a node goes through [`spoken`]. In the app that
//! changes nothing. In a test it keeps a copy of the node, so that a test can
//! read what a whole part says, in the order it is drawn, although the
//! elements inside it have lost their types by then.
//!
//! A line that comes up by itself goes through [`announced`], and VoiceOver
//! reads it without being moved to it. The words of such a line must not
//! count down: "on the clipboard for 10 seconds" stays as it is while the
//! seconds beside it run.

use gpui::{
    App, Div, ElementId, InteractiveElement as _, IntoElement, RenderOnce, SharedString, Stateful,
    Styled as _, Window, accesskit::Live, div,
};

use super::super::announced::{self, Announced};

/// `element`, which has its role and everything it says.
#[cfg(not(test))]
pub(in crate::ui::ds::components) fn spoken(
    element: gpui::Stateful<gpui::Div>,
) -> gpui::Stateful<gpui::Div> {
    element
}

#[cfg(test)]
pub(in crate::ui::ds::components) use heard::spoken;

/// [`announced::announced`], which a test can read as well.
pub(in crate::ui::ds::components) fn announced(
    line: Stateful<Div>,
    says: impl Into<SharedString>,
    live: Live,
) -> Announced {
    let line = announced::announced(line, says, live);
    #[cfg(test)]
    heard::note(&line);
    line
}

/// Something only VoiceOver is told, once: what the screen shows in a way
/// that needs no words. "Saved", when the editor closes, or how much a search
/// has found, once somebody pauses while typing. It draws nothing.
///
/// The window keeps it in one place and gives it other words when there is
/// something new to say. The words never hold a secret.
#[derive(IntoElement)]
pub struct Announcement {
    id: ElementId,
    words: SharedString,
    live: Live,
}

impl Announcement {
    /// It waits until VoiceOver is done with what it says.
    pub fn new(id: impl Into<ElementId>, words: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            words: words.into(),
            live: Live::Polite,
        }
    }

    /// It does not wait: something needs somebody now, such as a vault that
    /// no longer syncs until they sign in.
    pub fn at_once(mut self) -> Self {
        self.live = Live::Assertive;
        self
    }
}

impl RenderOnce for Announcement {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let nothing = div().id(self.id).absolute().size_0();
        announced(nothing, self.words, self.live)
    }
}

#[cfg(test)]
pub(crate) mod heard {
    use std::cell::RefCell;
    use std::time::Duration;

    use gpui::{
        AnyElement, App, Bounds, Div, Element, ElementId, KeyUpEvent, Keystroke, Modifiers, Pixels,
        Point, Role, Stateful, TestAppContext, VisualTestContext, Window, accesskit,
    };

    use super::super::super::probe;

    /// What VoiceOver gets of one element.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Heard {
        pub role: Role,
        /// What GPUI tells the node apart by. A second one with the same key
        /// in the same part never reaches VoiceOver.
        pub key: Option<ElementId>,
        /// The id for UI tests, or nothing.
        pub id: String,
        pub name: String,
        pub description: String,
        pub value: String,
        pub keys: String,
        pub selected: Option<bool>,
        pub expanded: Option<bool>,
        pub toggled: Option<accesskit::Toggled>,
        pub place: Option<(usize, usize)>,
        pub level: Option<usize>,
        pub pressable: bool,
        /// Whether VoiceOver reads it out by itself, and how soon.
        pub live: Option<accesskit::Live>,
    }

    impl Heard {
        /// Every text of the node, for a search in all of them.
        pub fn texts(&self) -> [&str; 4] {
            [&self.name, &self.description, &self.value, &self.keys]
        }
    }

    thread_local! {
        static HEARD: RefCell<Vec<Heard>> = const { RefCell::new(Vec::new()) };
    }

    pub fn spoken(element: Stateful<Div>) -> Stateful<Div> {
        note(&element);
        element
    }

    /// Keeps a copy of what `element` says.
    pub fn note(element: &impl Element) {
        let (role, node) = probe::node_of(element);
        let text = |text: Option<&str>| text.unwrap_or_default().to_string();
        let heard = Heard {
            role: role.expect("an element that speaks has a role"),
            key: element.id(),
            id: text(node.author_id()),
            name: text(node.label()),
            description: text(node.description()),
            value: text(node.value()),
            keys: text(node.keyboard_shortcut()),
            selected: node.is_selected(),
            expanded: node.is_expanded(),
            toggled: node.toggled(),
            place: node.position_in_set().zip(node.size_of_set()),
            level: node.level(),
            pressable: node.supports_action(accesskit::Action::Click),
            live: node.live(),
        };
        HEARD.with_borrow_mut(|all| all.push(heard));
    }

    /// Everything `build` says in one frame, in the order it is built.
    pub fn of(
        cx: &mut TestAppContext,
        build: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    ) -> Vec<Heard> {
        again(probe::window(cx, build))
    }

    /// The same of the window `cx` belongs to.
    pub fn again(cx: &mut VisualTestContext) -> Vec<Heard> {
        HEARD.take();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        HEARD.take()
    }

    /// Presses and lets go `key`: a control acts when the key comes up.
    pub fn press(cx: &mut VisualTestContext, key: &str) {
        cx.simulate_keystrokes(key);
        let keystroke = Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac).expect("a key");
        cx.simulate_event(KeyUpEvent { keystroke });
    }

    /// Where the tooltip with a whole text stands once the pointer has rested
    /// at `at`, or none.
    pub fn tooltip_at(cx: &mut VisualTestContext, at: Point<Pixels>) -> Option<Bounds<Pixels>> {
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.debug_bounds("fp-whole-text")
    }

    /// The names of `heard`, in order.
    pub fn names(heard: &[Heard]) -> Vec<&str> {
        heard.iter().map(|node| node.name.as_str()).collect()
    }

    /// What VoiceOver reads out by itself of `heard`, and how soon.
    pub fn read_out(heard: &[Heard]) -> Vec<(&str, accesskit::Live)> {
        heard
            .iter()
            .filter_map(|node| Some((node.value.as_str(), node.live?)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use gpui::{ParentElement as _, TestAppContext};

    use super::super::super::probe;
    use super::*;

    /// What only VoiceOver is told takes no room and draws nothing, and is
    /// read out politely or at once.
    #[gpui::test]
    fn an_announcement_is_only_heard(cx: &mut TestAppContext) {
        let both = || {
            div()
                .debug_selector(|| "around".into())
                .flex()
                .child(Announcement::new("found", "3 results"))
                .child(Announcement::new("sync", "Sign-in needed").at_once())
                .into_any_element()
        };
        let said = heard::of(cx, move |_, _| both());
        assert_eq!(
            heard::read_out(&said),
            [
                ("3 results", Live::Polite),
                ("Sign-in needed", Live::Assertive)
            ]
        );
        let cx = probe::window(cx, move |_, _| both());
        let around = cx.debug_bounds("around").expect("what is around it");
        assert_eq!(around.size.height, gpui::px(0.));
    }

    /// A role that does not go through `spoken` would be missing from what
    /// the tests of the parts read. An element gets its role where it is
    /// built or by being made a control through `Press::make`, so each file
    /// has as many calls of `spoken` as of these two. The one role
    /// `Press::make` itself sets is passed on, and `announced` sets and keeps
    /// its own.
    #[test]
    fn every_node_of_the_parts_can_be_heard_by_a_test() {
        let parts = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/ds/components");
        let mut files = Vec::new();
        for folder in ["main_window", "security", "settings"] {
            let before = files.len();
            probe::rust_files(&parts.join(folder), &mut files);
            assert!(files.len() > before + 7, "{files:?}");
        }
        for path in files {
            if path.ends_with("main_window/nodes.rs") || path.ends_with("tests.rs") {
                continue;
            }
            let file = path.strip_prefix(&parts).expect("a part");
            let file = file.to_str().expect("a plain name");
            let mut roles = probe::calls_in(file, ".role(").len();
            roles += probe::calls_in(file, ".make(").len();
            roles -= probe::calls_in(file, ".role(self.role)").len();
            let heard = probe::calls_in(file, "spoken(").len();
            assert_eq!(roles, heard, "{file}");
        }
    }

    /// The editor lies on the sheet: with another ground nothing in it
    /// changes, so its files know no color of the ground.
    #[test]
    fn the_editor_takes_nothing_from_the_ground() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/ds/components/main_window");
        let mut files = Vec::new();
        probe::rust_files(&folder, &mut files);
        files.retain(|path| {
            let name = path.file_name().expect("a name").to_string_lossy();
            name.starts_with("edit") || name == "drop_list.rs"
        });
        assert_eq!(files.len(), 10, "{files:?}");
        for path in files {
            let source = std::fs::read_to_string(&path).expect("the source");
            for color in ["ground_", "Underlay::Ground", "MarkOn::Ground"] {
                assert!(!source.contains(color), "{path:?}: {color}");
            }
        }
    }
}
