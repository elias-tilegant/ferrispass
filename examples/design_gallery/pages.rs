//! The pages of the gallery: one for each component of the design system,
//! with every state it offers side by side, then the glyphs, the four
//! status shapes, and the Kit's glyphs that the app draws again.
//!
//! A page calls the components and draws nothing of its own but frames and
//! captions; the glyph pages draw the glyphs as the design system and the
//! Kit do. A caption names a component, a state or a glyph, in English, as
//! the code names it. What the components show comes from the text keys where
//! the app has one, so it follows the language; the rest is made-up sample
//! data. The one secret-looking value is [`SECRET`], and the codes of the
//! one-time code ring are [`CODE`] and [`NEXT_CODE`]: none of them opens
//! anything.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use ferrispass::app::assets::AppAssets;
use ferrispass::app::kinds::Sid;
use ferrispass::app::registry::{
    self, CommandCtx, CommandId, SelectedKind, Selection, Surface, UrlKind,
};
use ferrispass::custom_icon;
use ferrispass::domain::FaviconImage;
use ferrispass::ui::ds::ActiveTokens as _;
use ferrispass::ui::ds::components::{
    ActionBar, ActionKey, ActionList, Actions, BarNotice, BarStatus, Button, ButtonKind,
    ButtonSize, CapsuleField, Chip, ChipTone, CopyState, CopyThread, FieldCard, GivesWay,
    IconButton, NoteTone, OtpRing, OtpSize, PageRow, PageRows, ResultList, Row, RowDensity,
    RowParts, SearchGroup, SearchLine, SecretField, Shortcut, Switch, TextField, ThreadState, Tile,
    VaultBadge, field_note, initial_for,
};
// What the page "Ferris" shows.
use ferrispass::ui::ds::components::{
    BreathPhase, Chest, DieFace, Ferris, FerrisMoment, Holds, LOCK_SCREEN_WIDTH, LockButton, No,
    Ride, RollButton, Snag, WakeUp,
};
use ferrispass::ui::ds::icons::{self, FpIcon, IconSize, glyph};
use ferrispass::ui::ds::motion::{HOLD_COPY_CHECK, HOLD_COPY_FLASH, Moment, input_of, note_input};
use ferrispass::ui::ds::tokens::{ColorSet, dimension};
use ferrispass::ui::ds::typography::{TextStyle, TextStyled as _, u};
use ferrispass::ui::widgets::secret_input::SecretInput;
use ferrispass::{tp, tr};
use gpui::{
    AnyElement, App, AppContext as _, AssetSource as _, ClickEvent, Div, ElementId, Entity,
    FocusHandle, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    SharedString, Styled as _, Task, Window, div, px,
};
use gpui_component::Icon;
use gpui_component::input::InputState;
use zeroize::Zeroizing;

use crate::about;
use crate::hud;
use crate::main_window::editor::Moment as Editing;
use crate::main_window::{self, Scene};
use crate::news;
use crate::settings;
use crate::start;

/// The gallery's test secret. It looks like a password and is none.
pub const SECRET: &str = "gallery-9Qz!2026";

/// The one-time code the ring shows, and the one after it. Neither is a
/// code of any account.
pub const CODE: &str = "123456";
pub const NEXT_CODE: &str = "654321";

/// The vault the sample entries are in.
const VAULT: &str = "Team Beratung";

/// How wide the capsule field is on the lock screen, in points at text
/// size 13.
const CAPSULE_WIDTH: f32 = 360.0;

/// The size the status shapes are drawn at to compare them, in points at
/// text size 13.
const SHAPE_SIZE: f32 = 64.0;

/// The sizes the Kit's glyphs are drawn at, in points at text size 13: the
/// size of a glyph in a Kit control, and twice that.
const KIT_SIZES: [f32; 2] = [16.0, 32.0];

/// One page of the gallery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Button,
    IconButton,
    Shortcut,
    TextField,
    Switch,
    Tile,
    Chip,
    VaultBadge,
    Row,
    ResultList,
    SecretField,
    OneTimeCode,
    FieldCard,
    CopyThread,
    ActionBar,
    ActionList,
    Ferris,
    MainWindowParts,
    MainWindow,
    MainWindowSmall,
    MainWindowManyFolders,
    MainWindowPrivate,
    MainWindowNoFolders,
    MainWindowEditor,
    MainWindowHardCases,
    WhatsNew,
    AnUpdate,
    Security,
    Settings,
    /// The editor of an entry in one of its states, in both sizes of the
    /// window.
    Editor(Editing),
    FirstStart,
    FirstStartShared,
    About,
    TypingDisplay,
    Glyphs,
    StatusShapes,
    KitGlyphs,
}

impl Page {
    /// The pages in the order of the list, the states of the editor after its
    /// parts.
    pub const ALL: &'static [Page] = &{
        let mut all = [Page::Button; Self::FIRST.len() + Editing::ALL.len() + Self::LAST.len()];
        let mut at = 0;
        while at < all.len() {
            let editor = Self::FIRST.len();
            let last = editor + Editing::ALL.len();
            all[at] = if at < editor {
                Self::FIRST[at]
            } else if at < last {
                Page::Editor(Editing::ALL[at - editor])
            } else {
                Self::LAST[at - last]
            };
            at += 1;
        }
        all
    };

    const FIRST: [Page; 24] = [
        Page::Button,
        Page::IconButton,
        Page::Shortcut,
        Page::TextField,
        Page::Switch,
        Page::Tile,
        Page::Chip,
        Page::VaultBadge,
        Page::Row,
        Page::ResultList,
        Page::SecretField,
        Page::OneTimeCode,
        Page::FieldCard,
        Page::CopyThread,
        Page::ActionBar,
        Page::ActionList,
        Page::Ferris,
        Page::MainWindowParts,
        Page::MainWindow,
        Page::MainWindowSmall,
        Page::MainWindowManyFolders,
        Page::MainWindowPrivate,
        Page::MainWindowNoFolders,
        Page::MainWindowEditor,
    ];

    const LAST: [Page; 12] = [
        Page::MainWindowHardCases,
        Page::WhatsNew,
        Page::AnUpdate,
        Page::Security,
        Page::Settings,
        Page::FirstStart,
        Page::FirstStartShared,
        Page::About,
        Page::TypingDisplay,
        Page::Glyphs,
        Page::StatusShapes,
        Page::KitGlyphs,
    ];

    /// The page's name in the list.
    pub fn name(self) -> &'static str {
        match self {
            Page::Button => "button",
            Page::IconButton => "icon button",
            Page::Shortcut => "shortcut pair",
            Page::TextField => "text field",
            Page::Switch => "switch",
            Page::Tile => "type tile",
            Page::Chip => "chip",
            Page::VaultBadge => "vault badge",
            Page::Row => "row",
            Page::ResultList => "result list",
            Page::SecretField => "secret field",
            Page::OneTimeCode => "one-time code ring",
            Page::FieldCard => "field card",
            Page::CopyThread => "copy thread",
            Page::ActionBar => "action bar",
            Page::ActionList => "action list",
            Page::Ferris => "Ferris",
            Page::MainWindowParts => "Main window parts",
            Page::MainWindow => "Main window, 1180 by 760",
            Page::MainWindowSmall => "Main window, 900 by 600",
            Page::MainWindowManyFolders => "Main window, many folders",
            Page::MainWindowPrivate => "Main window, a private vault",
            Page::MainWindowNoFolders => "Main window, no folders",
            Page::MainWindowEditor => "Editor parts",
            Page::Editor(moment) => moment.named().0,
            Page::MainWindowHardCases => "Main window, long names",
            Page::WhatsNew => "What's new",
            Page::AnUpdate => "An update",
            Page::Security => "Security",
            Page::Settings => "Settings parts",
            Page::FirstStart => "First start, a vault of one's own",
            Page::FirstStartShared => "First start, a shared vault",
            Page::About => "About FerrisPass",
            Page::TypingDisplay => "The display after typing",
            Page::Glyphs => "glyphs",
            Page::StatusShapes => "status shapes",
            Page::KitGlyphs => "Kit glyphs",
        }
    }

    /// The modules under `src/ui/ds/components/` whose components the page
    /// shows. The glyph pages show none.
    pub fn modules(self) -> &'static [&'static str] {
        match self {
            Page::Button | Page::IconButton => &["button"],
            Page::Shortcut => &["shortcut"],
            Page::TextField => &["text_field"],
            Page::Switch => &["switch"],
            Page::Tile => &["tile"],
            Page::Chip => &["chip"],
            Page::VaultBadge => &["vault_badge"],
            Page::Row => &["row"],
            Page::ResultList => &["result_list", "search_group", "search_line", "page_rows"],
            Page::SecretField => &["secret_field"],
            Page::OneTimeCode => &["otp"],
            Page::FieldCard => &["field_card"],
            Page::CopyThread => &["copy_thread"],
            Page::ActionBar => &["action_bar"],
            Page::ActionList => &["action_list"],
            Page::Ferris => &["ferris", "chest", "die"],
            Page::MainWindowParts
            | Page::MainWindow
            | Page::MainWindowSmall
            | Page::MainWindowManyFolders
            | Page::MainWindowPrivate
            | Page::MainWindowNoFolders
            | Page::MainWindowEditor
            | Page::Editor(_)
            | Page::MainWindowHardCases => &["main_window"],
            Page::WhatsNew | Page::AnUpdate => &["news"],
            Page::Security => &["security"],
            Page::Settings => &["settings"],
            Page::FirstStart | Page::FirstStartShared => &["start"],
            Page::About => &["about"],
            Page::TypingDisplay => &["hud"],
            Page::Glyphs | Page::StatusShapes | Page::KitGlyphs => &[],
        }
    }

    /// Where what the page shows comes from, under its heading.
    fn sources(self) -> Vec<String> {
        match self {
            Page::Glyphs | Page::StatusShapes => {
                vec!["src/ui/ds/icons.rs".into(), "assets/icons/fp/".into()]
            }
            Page::KitGlyphs => vec!["assets/icons/".into()],
            _ => self
                .modules()
                .iter()
                .map(|module| format!("src/ui/ds/components/{module}.rs"))
                .collect(),
        }
    }

    /// The debug selector of the page's outer element, by which a test
    /// finds the page in a drawn frame.
    pub fn selector(self) -> &'static str {
        match self {
            Page::Button => "gallery-button",
            Page::IconButton => "gallery-icon-button",
            Page::Shortcut => "gallery-shortcut",
            Page::TextField => "gallery-text-field",
            Page::Switch => "gallery-switch",
            Page::Tile => "gallery-tile",
            Page::Chip => "gallery-chip",
            Page::VaultBadge => "gallery-vault-badge",
            Page::Row => "gallery-row",
            Page::ResultList => "gallery-result-list",
            Page::SecretField => "gallery-secret-field",
            Page::OneTimeCode => "gallery-one-time-code",
            Page::FieldCard => "gallery-field-card",
            Page::CopyThread => "gallery-copy-thread",
            Page::ActionBar => "gallery-action-bar",
            Page::ActionList => "gallery-action-list",
            Page::Ferris => "gallery-ferris",
            Page::MainWindowParts => "gallery-main-window-parts",
            Page::MainWindow => "gallery-main-window",
            Page::MainWindowSmall => "gallery-main-window-small",
            Page::MainWindowManyFolders => "gallery-main-window-many-folders",
            Page::MainWindowPrivate => "gallery-main-window-private",
            Page::MainWindowNoFolders => "gallery-main-window-no-folders",
            Page::MainWindowEditor => "gallery-main-window-editor",
            Page::Editor(moment) => moment.named().1,
            Page::MainWindowHardCases => "gallery-main-window-hard-cases",
            Page::WhatsNew => "gallery-whats-new",
            Page::AnUpdate => "gallery-an-update",
            Page::Security => "gallery-security",
            Page::Settings => "gallery-settings",
            Page::FirstStart => "gallery-first-start",
            Page::FirstStartShared => "gallery-first-start-shared",
            Page::About => "gallery-about",
            Page::TypingDisplay => "gallery-typing-display",
            Page::Glyphs => "gallery-glyphs",
            Page::StatusShapes => "gallery-status-shapes",
            Page::KitGlyphs => "gallery-kit-glyphs",
        }
    }
}

/// What the pages keep between frames: the text of the text fields, which
/// the Kit's inputs hold, the states the components that answer clicks are
/// in, and the Kit's glyphs that the app draws again.
pub struct Samples {
    empty: Entity<InputState>,
    placeholder: Entity<InputState>,
    filled: Entity<InputState>,
    wrong: Entity<InputState>,
    disabled: Entity<InputState>,
    capsules: [Entity<InputState>; 4],
    search: Entity<InputState>,
    search_empty: Entity<InputState>,
    switch_on: Rc<Cell<bool>>,
    copied: Rc<Cell<CopyState>>,
    copy_timer: Rc<RefCell<Option<Task<()>>>>,
    revealed: Rc<Cell<bool>>,
    /// The icon of a web login, as a vault holds one.
    own_icon: Option<FaviconImage>,
    card_copied: Rc<Cell<CopyState>>,
    card_timer: Rc<RefCell<Option<Task<()>>>>,
    /// The action list that takes the arrow keys, its focus, and what ran
    /// last.
    actions: Rc<RefCell<Actions>>,
    actions_focus: FocusHandle,
    last_run: Rc<RefCell<String>>,
    kit_glyphs: Vec<KitGlyph>,
    /// What the pages of the main window keep, and what a second, smaller
    /// window beside the first one does.
    pub window: main_window::Samples,
    pub small_window: main_window::Samples,
    pub news: news::Samples,
    settings: settings::Samples,
    /// The same for the pages of the first start.
    pub start: start::Samples,
    about: about::Samples,
    /// What the lock screen on the page "Ferris" shows, and how many vaults
    /// were made there.
    night: Night,
    new_vaults: Rc<Cell<usize>>,
}

impl Samples {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        let samples = Self {
            empty: cx.new(|cx| InputState::new(window, cx)),
            placeholder: cx.new(|cx| InputState::new(window, cx)),
            filled: cx.new(|cx| InputState::new(window, cx).default_value("N.WEISS")),
            wrong: cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .default_value(SECRET)
            }),
            disabled: cx.new(|cx| InputState::new(window, cx).default_value("100")),
            capsules: std::array::from_fn(|_| {
                cx.new(|cx| InputState::new(window, cx).masked(true))
            }),
            search: cx.new(|cx| InputState::new(window, cx).default_value("nhp")),
            search_empty: cx.new(|cx| InputState::new(window, cx).default_value("xyz")),
            switch_on: Rc::new(Cell::new(true)),
            copied: Rc::new(Cell::new(CopyState::Idle)),
            copy_timer: Rc::new(RefCell::new(None)),
            revealed: Rc::new(Cell::new(false)),
            own_icon: custom_icon::decode(&sample_icon()),
            card_copied: Rc::new(Cell::new(CopyState::Idle)),
            card_timer: Rc::new(RefCell::new(None)),
            actions: Rc::new(RefCell::new(actions_for(Some(system())))),
            actions_focus: cx.focus_handle(),
            last_run: Rc::new(RefCell::new("nothing yet".into())),
            kit_glyphs: kit_glyphs(),
            window: main_window::Samples::new(false, window, cx),
            small_window: main_window::Samples::new(true, window, cx),
            news: news::Samples::new(),
            settings: settings::Samples::new(cx),
            start: start::Samples::new(window, cx),
            about: about::Samples::new(),
            night: Night::default(),
            new_vaults: Rc::default(),
        };
        samples.follow_language(window, cx);
        samples
    }

    /// Puts the placeholder, which the input keeps as it was given, into
    /// the current language.
    pub fn follow_language(&self, window: &mut Window, cx: &mut App) {
        self.placeholder.update(cx, |state, cx| {
            state.set_placeholder(tr!("quick.search.placeholder"), window, cx)
        });
        for capsule in &self.capsules {
            capsule.update(cx, |state, cx| {
                state.set_placeholder(tr!("glossary.password.master"), window, cx)
            });
        }
        *self.actions.borrow_mut() = actions_for(Some(system()));
        self.window.follow_language(window, cx);
        self.small_window.follow_language(window, cx);
        self.start.follow_language(window, cx);
    }

    /// The inputs of the text field with text and of the masked one that
    /// holds [`SECRET`], for the test of what a copy takes out of them.
    #[cfg(test)]
    pub fn text_and_secret(&self) -> [Entity<InputState>; 2] {
        [self.filled.clone(), self.wrong.clone()]
    }
}

fn whole_window(samples: &Samples, scene: Scene, width: f32, height: f32, cx: &App) -> Div {
    main_window::window(&samples.window, scene, width, height, cx)
}

/// The editor in one of its states, in a window of the standard size and in
/// the smallest one.
fn editor_windows(samples: &Samples, moment: Editing, cx: &App) -> Div {
    let windows = [
        ("editor", &samples.window, (1180., 760.)),
        ("editor-small", &samples.small_window, (900., 600.)),
    ];
    div()
        .flex()
        .flex_col()
        .gap(u(dimension::SPACE_24))
        .children(windows.map(|(id, samples, size)| {
            div()
                .id(id)
                .child(main_window::editor::window(samples, moment, size, cx))
        }))
}

/// `page` with its heading.
pub fn page(page: Page, samples: &Samples, cx: &App) -> AnyElement {
    let body = match page {
        Page::Button => buttons(),
        Page::IconButton => icon_buttons(),
        Page::Shortcut => shortcuts(),
        Page::TextField => text_fields(samples, cx),
        Page::Switch => switches(samples),
        Page::Tile => tiles(samples, cx),
        Page::Chip => chips(),
        Page::VaultBadge => vault_badges(cx),
        Page::Row => rows(cx),
        Page::ResultList => result_lists(samples),
        Page::SecretField => secret_fields(samples),
        Page::OneTimeCode => one_time_codes(),
        Page::FieldCard => field_cards(samples),
        Page::CopyThread => copy_threads(),
        Page::ActionBar => action_bars(),
        Page::ActionList => action_lists(samples, cx),
        Page::Ferris => ferris(samples),
        Page::MainWindowParts => main_window::parts(&samples.window, cx),
        Page::MainWindow => whole_window(samples, Scene::Work, 1180., 760., cx),
        Page::MainWindowSmall => whole_window(samples, Scene::Work, 900., 600., cx),
        Page::MainWindowManyFolders => whole_window(samples, Scene::ManyFolders, 900., 600., cx),
        Page::MainWindowPrivate => whole_window(samples, Scene::Private, 1180., 760., cx),
        Page::MainWindowNoFolders => whole_window(samples, Scene::NoFolders, 900., 600., cx),
        Page::MainWindowEditor => {
            main_window::editor_parts::page(&samples.window, &samples.small_window, cx)
        }
        Page::Editor(moment) => editor_windows(samples, moment, cx),
        Page::MainWindowHardCases => main_window::hard_cases::page(&samples.window, cx),
        Page::WhatsNew => news::page(&samples.news, &samples.window, news::RUNNING, cx),
        Page::AnUpdate => news::page(&samples.news, &samples.window, news::OFFERED, cx),
        Page::Security => main_window::security::page(&samples.window, cx),
        Page::Settings => settings::page(&samples.settings, cx),
        Page::FirstStart => start::page(&samples.start, start::MAKE, cx),
        Page::FirstStartShared => start::page(&samples.start, start::JOIN, cx),
        Page::About => about::page(&samples.about),
        Page::TypingDisplay => hud::page(cx),
        Page::Glyphs => glyphs(cx),
        Page::StatusShapes => status_shapes(cx),
        Page::KitGlyphs => kit_glyph_page(samples, cx),
    };
    let sources = page.sources().into_iter().map(caption);
    div()
        .debug_selector(|| page.selector().to_string())
        .flex()
        .flex_col()
        .gap(u(dimension::SPACE_24))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(u(dimension::SPACE_4))
                .child(div().text_style(TextStyle::Display).child(page.name()))
                .children(sources),
        )
        .child(body)
        .into_any_element()
}

/// A caption: the name of a component or a state.
pub fn caption(text: impl Into<SharedString>) -> Caption {
    Caption(text.into())
}

/// The text of a caption, in `Caption` and `text_secondary`.
#[derive(IntoElement)]
pub struct Caption(SharedString);

impl RenderOnce for Caption {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .text_style(TextStyle::Caption)
            .text_color(cx.ds().colors.text_secondary.hsla)
            .child(self.0)
    }
}

// ------------------------------------------------------------- frames --

/// A component above its caption.
fn cell(name: impl Into<SharedString>, element: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(u(dimension::SPACE_4))
        .child(element)
        .child(caption(name))
}

/// Cells side by side under a heading, wrapping where the page ends.
fn section(heading: impl Into<SharedString>, cells: impl IntoIterator<Item = Div>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(u(dimension::SPACE_8))
        .child(div().text_style(TextStyle::Headline).child(heading.into()))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(u(dimension::SPACE_16))
                .children(cells),
        )
}

/// Sections one below the other.
fn sections(sections: impl IntoIterator<Item = Div>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(u(dimension::SPACE_24))
        .children(sections)
}

/// A component in a box `width` points wide, for components that take the
/// width they are given.
fn wide(width: f32, element: impl IntoElement) -> Div {
    div().w(u(width)).child(element)
}

/// A component in a box `width` by `height` points, for components that
/// fill the box they are in.
fn boxed(width: f32, height: f32, element: impl IntoElement) -> Div {
    div().w(u(width)).h(u(height)).child(element)
}

/// A wide component below its caption.
fn titled(name: impl Into<SharedString>, element: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(u(dimension::SPACE_4))
        .child(caption(name))
        .child(element)
}

/// An element id from a name.
fn id(name: impl std::fmt::Display) -> ElementId {
    ElementId::Name(name.to_string().into())
}

/// A name from a variant, as the code writes it, in small letters.
fn named(variant: impl std::fmt::Debug) -> String {
    format!("{variant:?}").to_lowercase()
}

// ------------------------------------------------------------ buttons --

/// What a button of each kind says.
fn button_label(kind: ButtonKind) -> SharedString {
    match kind {
        ButtonKind::Primary => tr!("action.sap_login.label"),
        ButtonKind::Secondary => tr!("common.cancel"),
        ButtonKind::Quiet => tr!("common.back"),
        ButtonKind::Ghost => tr!("action.copy_password.label"),
        ButtonKind::Danger => tr!("action.quit.label"),
        ButtonKind::Large => tr!("quick.locked.unlock_touch_id"),
    }
}

/// Every kind in every size, then disabled, loading, with a shortcut and as
/// the default button, which a danger button never is.
fn buttons() -> Div {
    sections(ButtonKind::ALL.map(|kind| {
        let kind_name = named(kind);
        let button = |state: &str| {
            Button::new(
                id(format_args!("button-{kind_name}-{state}")),
                kind,
                button_label(kind),
            )
        };
        let sizes = ButtonSize::ALL.map(|size| {
            let size_name = format!("{size:?}");
            cell(size_name.clone(), button(&size_name).size(size))
        });
        let default = if kind == ButtonKind::Danger {
            div().child(caption("never the default button"))
        } else {
            cell("default button", button("default").default_button())
        };
        section(
            kind_name.clone(),
            sizes
                .into_iter()
                .chain([
                    cell("disabled", button("disabled").disabled(true)),
                    cell("loading", button("loading").loading(true)),
                    cell("shortcut", button("shortcut").shortcut("cmd-c")),
                    cell("glyph", button("glyph").icon(FpIcon::Fingerprint)),
                    cell(
                        "shortcut, disabled",
                        button("shortcut-disabled").shortcut("cmd-c").disabled(true),
                    ),
                    default,
                ])
                .chain((kind == ButtonKind::Secondary).then(|| {
                    cell(
                        "with a line, for an empty page",
                        button("edged").shortcut("cmd-n").edged(),
                    )
                })),
        )
    }))
}

/// The icon button as it is, disabled, as a switch and as a menu button.
fn icon_buttons() -> Div {
    section(
        "icon button",
        [
            cell(
                "normal",
                IconButton::new("icon-normal", FpIcon::Copy, tr!("a11y.copy_password")),
            ),
            cell(
                "disabled",
                IconButton::new("icon-disabled", FpIcon::Copy, tr!("a11y.copy_password"))
                    .disabled(true),
            ),
            cell(
                "toggled off",
                IconButton::new("icon-off", FpIcon::Eye, tr!("a11y.reveal_password"))
                    .toggled(false),
            ),
            cell(
                "toggled on",
                IconButton::new("icon-on", FpIcon::EyeOff, tr!("a11y.reveal_password"))
                    .toggled(true),
            ),
            cell(
                "menu closed",
                IconButton::new("icon-closed", FpIcon::More, tr!("quick.footer.actions"))
                    .expanded(false),
            ),
            cell(
                "menu open",
                IconButton::new("icon-open", FpIcon::More, tr!("quick.footer.actions"))
                    .expanded(true),
            ),
        ],
    )
}

// ----------------------------------------------------------- shortcuts --

/// The pair of every command in the command table, keys and word from the
/// table, and one in the style of a heading.
fn shortcuts() -> Div {
    sections([
        section(
            "from the command table",
            registry::commands()
                .iter()
                .map(|command| cell(command.id.as_str(), Shortcut::for_command(command.id))),
        ),
        section(
            "styled by the caller",
            [cell(
                "headline",
                Shortcut::for_command(CommandId::ENTRY_PRIMARY).text_style(TextStyle::Headline),
            )],
        ),
    ])
}

// --------------------------------------------------- fields and switches --

/// Empty, with a placeholder, with text, with an error, disabled. The Kit
/// input keeps the text, so each field can be typed into. Then the capsule
/// of the lock screen, whose focus the screen tells it, and the sentences
/// that stand below a field.
fn text_fields(samples: &Samples, cx: &App) -> Div {
    let capsule = |at: usize| {
        CapsuleField::new(
            SecretInput::new(&samples.capsules[at], true, None)
                .name(tr!("glossary.password.master"))
                .framed_elsewhere(),
        )
    };
    let unlock = |name: &'static str| Button::large(name, tr!("lock.unlock")).default_button();
    let capsules = section(
        "capsule field",
        [
            (
                "with its button",
                capsule(0).action(unlock("capsule-plain")),
            ),
            (
                "focused",
                capsule(1).action(unlock("capsule-focused")).focused(true),
            ),
            (
                "error, focused",
                capsule(2)
                    .action(unlock("capsule-error"))
                    .focused(true)
                    .error(true),
            ),
            ("without a button", capsule(3)),
        ]
        .map(|(name, field)| cell(name, wide(CAPSULE_WIDTH, field))),
    );
    let notes = section(
        "sentence below a field",
        [
            (NoteTone::Error, tr!("msg.wrong_master_password")),
            (NoteTone::Reason, tr!("save.why.no_room")),
            (NoteTone::Attention, tr!("lock.caps_lock")),
            (NoteTone::Hint, tr!("lock.written_down")),
        ]
        .map(|(tone, sentence)| {
            let name = named(tone);
            let note = field_note(id(format_args!("note-{name}")), tone, sentence, cx);
            cell(name, wide(dimension::WIDTH_LIST, note))
        }),
    );
    sections([plain_fields(samples), capsules, notes])
}

fn plain_fields(samples: &Samples) -> Div {
    section(
        "text field",
        [
            cell(
                "empty",
                wide(
                    dimension::WIDTH_LIST,
                    TextField::new(
                        "field-empty",
                        &samples.empty,
                        tr!("quick.preview.user_name"),
                    ),
                ),
            ),
            cell(
                "empty, placeholder",
                wide(
                    dimension::WIDTH_LIST,
                    TextField::new(
                        "field-placeholder",
                        &samples.placeholder,
                        tr!("quick.header.searching_vault", vault = VAULT),
                    ),
                ),
            ),
            cell(
                "text",
                wide(
                    dimension::WIDTH_LIST,
                    TextField::new(
                        "field-text",
                        &samples.filled,
                        tr!("quick.preview.user_name"),
                    ),
                ),
            ),
            cell(
                "error",
                wide(
                    dimension::WIDTH_LIST,
                    TextField::new(
                        "field-error",
                        &samples.wrong,
                        tr!("glossary.password.master"),
                    )
                    .error(tr!("msg.wrong_master_password")),
                ),
            ),
            cell(
                "disabled",
                wide(
                    dimension::WIDTH_LIST,
                    TextField::new(
                        "field-disabled",
                        &samples.disabled,
                        tr!("glossary.sap_client"),
                    )
                    .disabled(true),
                ),
            ),
        ],
    )
}

/// Off, on, disabled both ways, with a note, and one that answers clicks.
fn switches(samples: &Samples) -> Div {
    let label = tr!("action.quick_access.label");
    let switch_on = samples.switch_on.clone();
    section(
        "switch",
        [
            cell("off", Switch::new("switch-off", label.clone())),
            cell("on", Switch::new("switch-on", label.clone()).checked(true)),
            cell(
                "disabled, off",
                Switch::new("switch-disabled-off", label.clone()).disabled(true),
            ),
            cell(
                "disabled, on",
                Switch::new("switch-disabled-on", label.clone())
                    .checked(true)
                    .disabled(true),
            ),
            cell(
                "with a note",
                wide(
                    dimension::WIDTH_LIST,
                    Switch::new("switch-note", label.clone())
                        .checked(true)
                        .note(tr!("msg.concurrent_change")),
                ),
            ),
            cell(
                "answers clicks",
                Switch::new("switch-live", label)
                    .checked(samples.switch_on.get())
                    .on_change(move |on, window, _| {
                        switch_on.set(*on);
                        window.refresh();
                    }),
            ),
        ],
    )
}

// --------------------------------------------- tiles, chips and badges --

/// The kinds of entry, with their glyph, their word and a sample title.
fn kinds() -> [(FpIcon, SharedString, &'static str); 5] {
    [
        (FpIcon::TypeSap, tr!("glossary.type.sap_system"), "NHP 100"),
        (
            FpIcon::TypeRemote,
            tr!("glossary.type.remote_access"),
            "Nordhafen GP",
        ),
        (
            FpIcon::TypeWeb,
            tr!("glossary.type.web_login"),
            "portal.nordhafen.example",
        ),
        (
            FpIcon::TypeServer,
            tr!("glossary.type.server"),
            "nhp-app-01",
        ),
        (
            FpIcon::TypeNote,
            tr!("glossary.type.secure_note"),
            "Recovery codes",
        ),
    ]
}

/// A made-up icon as a vault can hold one: a PNG of 64 by 64 pixels, a light
/// ring on slate.
fn sample_icon() -> Vec<u8> {
    const SIDE: u32 = 64;
    let mut picture = tiny_skia::Pixmap::new(SIDE, SIDE).expect("a picture with a size");
    let middle = (SIDE as f32 - 1.) / 2.;
    for (index, pixel) in picture.pixels_mut().iter_mut().enumerate() {
        let (x, y) = (index as u32 % SIDE, index as u32 / SIDE);
        let from_middle = (x as f32 - middle).hypot(y as f32 - middle);
        let color = match from_middle {
            r if r > 31. => tiny_skia::ColorU8::from_rgba(0, 0, 0, 0),
            r if (12. ..=20.).contains(&r) => tiny_skia::ColorU8::from_rgba(240, 244, 248, 255),
            _ => tiny_skia::ColorU8::from_rgba(52, 96, 148, 255),
        };
        *pixel = color.premultiply();
    }
    picture.encode_png().expect("a PNG")
}

/// The tile of a sample SAP system: its id, which is a system id, or the
/// glyph.
fn sid_tile(sid: &str) -> Tile {
    match Sid::parse(sid) {
        Some(sid) => Tile::monogram(&sid),
        None => Tile::new(FpIcon::TypeSap),
    }
}

/// What a tile can show: its name here, the kind and a title for its row,
/// the letters of the chip, and the tile.
type TileSample = (
    &'static str,
    SharedString,
    &'static str,
    Option<(ChipTone, &'static str)>,
    Tile,
);

fn tile_samples(samples: &Samples) -> Vec<TileSample> {
    let system = tr!("glossary.type.sap_system");
    let own_icon = samples.own_icon.clone();
    let mut tiles = vec![
        (
            "production system",
            system.clone(),
            "NHP 100",
            Some((ChipTone::Production, "PRD")),
            sid_tile("NHP").production(true),
        ),
        (
            "system",
            system.clone(),
            "NHQ 200",
            Some((ChipTone::Neutral, "QAS")),
            sid_tile("NHQ"),
        ),
        (
            "production system without an id",
            system,
            "Nordhafen",
            Some((ChipTone::Production, "PRD")),
            Tile::new(FpIcon::TypeSap).production(true),
        ),
        (
            "web login with its own icon",
            tr!("glossary.type.web_login"),
            "portal.nordhafen.example",
            None,
            Tile::website(own_icon),
        ),
    ];
    tiles.extend(
        kinds()
            .into_iter()
            .map(|(icon, word, title)| (icon.name(), word, title, None, Tile::new(icon))),
    );
    tiles
}

/// Every face of the tile on its own, in a selected row of the panel, and
/// in a row of one line, where the glyph stands without its square.
fn tiles(samples: &Samples, cx: &App) -> Div {
    let rows = |heading: &'static str, density: RowDensity, selected: bool| {
        let samples = tile_samples(samples);
        let count = samples.len();
        section(
            heading,
            samples
                .into_iter()
                .enumerate()
                .map(|(index, (_, word, title, chip, tile))| {
                    let row = Row::new(
                        id(format_args!("tile-{heading}-{index}")),
                        index,
                        count,
                        RowParts::new(word, title).user("N.WEISS"),
                        tile,
                        team_badge(cx),
                    )
                    .density(density)
                    .selected(selected);
                    let row = match chip {
                        Some((tone, letters)) => row.chip(Chip::new(tone, letters)),
                        None => row,
                    };
                    wide(dimension::WIDTH_LIST, row)
                })
                .collect::<Vec<_>>(),
        )
    };
    sections([
        section(
            "on its own",
            tile_samples(samples)
                .into_iter()
                .map(|(name, word, _, _, tile)| {
                    cell(name, tile.standalone(id(format_args!("tile-{name}")), word))
                })
                .collect::<Vec<_>>(),
        ),
        rows("in a selected row", RowDensity::Panel48, true),
        rows("in a row of one line", RowDensity::Compact28, false),
    ])
}

/// What each tone of chip says, and its name for VoiceOver.
fn chip_samples() -> [(ChipTone, SharedString, SharedString, FpIcon); 6] {
    [
        (
            ChipTone::Neutral,
            "QAS".into(),
            tr!("glossary.role.quality_system"),
            FpIcon::Tag,
        ),
        (
            ChipTone::Production,
            "PRD".into(),
            tr!("glossary.role.production_system"),
            FpIcon::Security,
        ),
        (
            ChipTone::Attention,
            tr!("glossary.one_time_code"),
            tr!("glossary.one_time_code"),
            FpIcon::Clock,
        ),
        (
            ChipTone::Decision,
            tr!("glossary.earlier_versions"),
            tr!("glossary.earlier_versions"),
            FpIcon::StatusDecision,
        ),
        (
            ChipTone::Danger,
            tr!("glossary.trash"),
            tr!("glossary.trash"),
            FpIcon::StatusDanger,
        ),
        (
            ChipTone::Patina,
            tr!("quick.footer.copied.password"),
            tr!("quick.footer.copied.password"),
            FpIcon::StatusOk,
        ),
    ]
}

/// Every tone, without and with a glyph.
fn chips() -> Div {
    sections(chip_samples().map(|(tone, text, name, glyph)| {
        let tone_name = named(tone);
        section(
            tone_name.clone(),
            [
                cell(
                    "text",
                    Chip::standalone(
                        id(format_args!("chip-{tone_name}")),
                        tone,
                        text.clone(),
                        name,
                    ),
                ),
                cell("text and glyph", Chip::new(tone, text).glyph(glyph)),
            ],
        )
    }))
}

/// A team's badge in the first team color.
fn team_badge(cx: &App) -> VaultBadge {
    VaultBadge::team(initial_for(VAULT, &[]), cx.ds().colors.team_moss.hsla)
}

/// The personal vault, a team vault in each team color, and any other
/// vault. Two teams whose words start alike take two letters.
fn vault_badges(cx: &App) -> Div {
    let colors = cx.ds().colors;
    let teams = [
        (VAULT, "moss", colors.team_moss.hsla),
        ("Team Vertrieb", "plum", colors.team_plum.hsla),
        ("Team Verwaltung", "slate", colors.team_slate.hsla),
        ("Team Technik", "teal", colors.team_teal.hsla),
    ];
    let names: Vec<String> = teams.iter().map(|(name, _, _)| name.to_string()).collect();
    let team_cells = teams.map(|(name, color_name, color)| {
        let others: Vec<String> = names
            .iter()
            .filter(|other| *other != name)
            .cloned()
            .collect();
        cell(
            format!("team, {color_name}, {name}"),
            VaultBadge::team(initial_for(name, &others), color)
                .standalone(id(format_args!("badge-{name}")), name),
        )
    });
    section(
        "vault badge",
        [cell(
            "personal",
            VaultBadge::Personal.standalone("badge-personal", tr!("glossary.vault.personal")),
        )]
        .into_iter()
        .chain(team_cells)
        .chain([cell(
            "other, kunden-alt",
            VaultBadge::other(initial_for("kunden-alt", &[]))
                .standalone("badge-other", tr!("glossary.vault.other_vault")),
        )]),
    )
}

// --------------------------------------------------------------- rows --

/// The sample SAP system, as a row names it.
fn sap_parts() -> RowParts {
    RowParts::new(tr!("glossary.type.sap_system"), "NHP 100")
        .role_word(tr!("glossary.role.production_system"))
        .customer("Nordhafen AG")
        .client(format!("{} 100", tr!("glossary.sap_client")))
        .user("N.WEISS")
        .vault(VAULT)
}

/// The states of a row, each with what makes it so.
const ROW_STATES: [&str; 6] = [
    "normal, verb under the pointer",
    "selected",
    "selected, list without focus",
    "discreet",
    "selected, with its verb",
    "selected, right after a copy",
];

/// The row of the sample SAP system at `index` of the states, in `density`.
fn state_row(density: RowDensity, index: usize, cx: &App) -> Row {
    let density_name = named(density);
    let verb = || {
        Button::ghost(
            id(format_args!("row-verb-{density_name}-{index}")),
            tr!("action.sap_login.label"),
        )
    };
    let row = Row::new(
        id(format_args!("row-{density_name}-{index}")),
        index,
        ROW_STATES.len(),
        sap_parts(),
        sid_tile("NHP").production(true),
        team_badge(cx),
    )
    .chip(Chip::new(ChipTone::Production, "PRD"))
    .density(density)
    .shortcut_index(u8::try_from(index + 1).unwrap_or(9));
    match index {
        0 => row.verb(verb()),
        1 => row.selected(true),
        2 => row.selected(true).focused(false),
        3 => row.discreet(true),
        4 => row.selected(true).verb(verb()),
        _ => row.selected(true).copied(true),
    }
}

/// Every density, each in every state.
fn rows(cx: &App) -> Div {
    sections(RowDensity::ALL.map(|density| {
        div()
            .flex()
            .flex_col()
            .gap(u(dimension::SPACE_12))
            .child(div().text_style(TextStyle::Headline).child(named(density)))
            .children(ROW_STATES.iter().enumerate().map(|(index, state)| {
                titled(
                    *state,
                    wide(dimension::WIDTH_PANEL, state_row(density, index, cx)),
                )
            }))
    }))
}

// -------------------------------------------------------- result list --

/// Five sample entries of different kinds, the first a production system.
fn result_row(
    list: &'static str,
    index: usize,
    count: usize,
    own_icon: Option<FaviconImage>,
    cx: &App,
) -> Row {
    let (parts, tile, chip) = match index % 5 {
        0 => (
            sap_parts(),
            sid_tile("NHP").production(true),
            Some(("PRD", ChipTone::Production)),
        ),
        1 => (
            RowParts::new(tr!("glossary.type.sap_system"), "NHQ 200")
                .role_word(tr!("glossary.role.quality_system"))
                .customer("Nordhafen AG")
                .client(format!("{} 200", tr!("glossary.sap_client")))
                .user("N.WEISS")
                .vault(VAULT),
            sid_tile("NHQ"),
            Some(("QAS", ChipTone::Neutral)),
        ),
        2 => (
            RowParts::new(tr!("glossary.type.remote_access"), "Nordhafen GP")
                .customer("Nordhafen AG")
                .user("n.weiss")
                .vault(VAULT),
            Tile::new(FpIcon::TypeRemote),
            None,
        ),
        3 => (
            RowParts::new(tr!("glossary.type.web_login"), "portal.nordhafen.example")
                .customer("Nordhafen AG")
                .user("n.weiss@nordhafen.example")
                .vault(VAULT),
            Tile::website(own_icon),
            None,
        ),
        _ => (
            RowParts::new(tr!("glossary.type.server"), "nhp-app-01")
                .customer("Nordhafen AG")
                .user("root")
                .vault(VAULT),
            Tile::new(FpIcon::TypeServer),
            None,
        ),
    };
    let row = Row::new((list, index), index, count, parts, tile, team_badge(cx))
        .density(RowDensity::Panel48)
        .shortcut_index(u8::try_from(index + 1).unwrap_or(9));
    match chip {
        Some((letters, tone)) => row.chip(Chip::new(tone, letters)),
        None => row,
    }
}

/// Rows for two other vaults, one with a name that is too long.
fn page_rows(id: &'static str, covered: bool) -> PageRows {
    let vaults = ["Club", "The shared vault of everybody at 14 Linden Street"];
    let rows = vaults.iter().enumerate().map(|(at, vault)| {
        let label = tr!("quick.no_match.search_in", vault = vault);
        let begins = label.find(vault).unwrap_or_default();
        PageRow {
            id: (id, at).into(),
            icon: FpIcon::Search,
            gives: vec![GivesWay::name(begins..begins + vault.len())],
            label,
        }
    });
    let name = tr!("quick.no_match.other_vaults");
    PageRows::new(id, name, rows.collect(), |_, _, _, _| {})
        .selected(Some(1), tr!("quick.no_match.text", vault = VAULT))
        .covered(covered)
}

/// The list in the search group with five rows and the second selected, the
/// group with an empty list, and the list on its own with nothing selected.
/// The group with the empty list shows the field over an empty box. It
/// takes the no-match sentence as its description, which VoiceOver reads
/// after the group's name; the group draws no sentence of its own.
fn result_lists(samples: &Samples) -> Div {
    const ROWS: usize = 5;
    let searching = tr!("quick.header.searching_vault", vault = VAULT);
    let own_icon = samples.own_icon.clone();
    let five = ResultList::new("results", tr!("a11y.results"), ROWS, move |index, _, cx| {
        result_row("results-row", index, ROWS, own_icon.clone(), cx)
    })
    .selected(Some(1));
    let none = ResultList::new("empty-results", tr!("a11y.results"), 0, |index, _, cx| {
        result_row("empty-row", index, 1, None, cx)
    });
    let plain = ResultList::new(
        "plain-results",
        tr!("a11y.results"),
        ROWS,
        |index, _, cx| result_row("plain-row", index, ROWS, None, cx),
    );
    let line_and_rows = dimension::HEIGHT_PANEL_SEARCH + ROWS as f32 * dimension::HEIGHT_ROW_PANEL;
    sections([
        section(
            "search group, five rows, the second selected",
            [boxed(
                dimension::WIDTH_PANEL,
                line_and_rows,
                SearchGroup::new(
                    "results-group",
                    tr!("a11y.search"),
                    SearchLine::new("results-search", &samples.search, searching.clone()),
                    five,
                ),
            )],
        ),
        section(
            "search group, no match",
            [boxed(
                dimension::WIDTH_PANEL,
                96.,
                SearchGroup::new(
                    "empty-group",
                    tr!("a11y.search"),
                    SearchLine::new("empty-search", &samples.search_empty, searching),
                    none,
                )
                .description(tr!("quick.no_match.text", vault = VAULT)),
            )],
        ),
        section(
            "rows on a page, the second selected, and under the action list",
            [
                boxed(dimension::WIDTH_PANEL, 96., page_rows("page-rows", false)),
                boxed(dimension::WIDTH_PANEL, 96., page_rows("covered-rows", true)),
            ],
        ),
        section(
            "list on its own, nothing selected",
            [boxed(
                dimension::WIDTH_PANEL,
                ROWS as f32 * dimension::HEIGHT_ROW_PANEL,
                plain,
            )],
        ),
    ])
}

// ------------------------------------------------------- secret field --

fn secret() -> Zeroizing<String> {
    Zeroizing::new(SECRET.to_string())
}

/// A field with `make` applied, named after the preview's password.
fn secret_field(name: &str, make: impl FnOnce(SecretField) -> SecretField) -> Div {
    cell(
        name.to_string(),
        wide(
            dimension::WIDTH_LIST,
            make(SecretField::new(
                id(format_args!("secret-{name}")),
                tr!("quick.preview.password"),
            )),
        ),
    )
}

/// What a click does in the samples that answer clicks: the flash and then
/// the tick, for as long as the app shows them. It copies nothing.
fn flash_then_tick(
    copied: Rc<Cell<CopyState>>,
    timer: Rc<RefCell<Option<Task<()>>>>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window, cx| {
        copied.set(CopyState::Flash);
        window.refresh();
        let copied = copied.clone();
        // A new copy starts over: dropping the last task stops it.
        *timer.borrow_mut() = Some(window.spawn(cx, async move |cx| {
            cx.background_executor().timer(HOLD_COPY_FLASH).await;
            copied.set(CopyState::Check);
            cx.update(|window, _| window.refresh()).ok();
            cx.background_executor().timer(HOLD_COPY_CHECK).await;
            copied.set(CopyState::Idle);
            cx.update(|window, _| window.refresh()).ok();
        }));
    }
}

/// Hidden with and without its buttons, right after a copy and after the
/// flash, revealed, without a value, and one that answers clicks.
fn secret_fields(samples: &Samples) -> Div {
    let nothing = |_: &ClickEvent, _: &mut Window, _: &mut App| {};
    let revealed = samples.revealed.clone();
    section(
        "secret field",
        [
            secret_field("hidden", |field| field.value(secret())),
            secret_field("hidden, copy button", |field| {
                field.value(secret()).on_copy(nothing)
            }),
            secret_field("hidden, copy and reveal buttons", |field| {
                field
                    .value(secret())
                    .on_copy(nothing)
                    .on_toggle_reveal(nothing)
            }),
            secret_field("flash", |field| {
                field
                    .value(secret())
                    .copied(CopyState::Flash)
                    .on_copy(nothing)
            }),
            secret_field("tick", |field| {
                field
                    .value(secret())
                    .copied(CopyState::Check)
                    .on_copy(nothing)
            }),
            secret_field("revealed", |field| {
                field
                    .value(secret())
                    .revealed(true)
                    .on_copy(nothing)
                    .on_toggle_reveal(nothing)
            }),
            secret_field("revealed, no buttons", |field| {
                field.value(secret()).revealed(true)
            }),
            secret_field("no value", |field| field),
            secret_field("answers clicks", |field| {
                field
                    .value(secret())
                    .revealed(samples.revealed.get())
                    .copied(samples.copied.get())
                    .on_copy(flash_then_tick(
                        samples.copied.clone(),
                        samples.copy_timer.clone(),
                    ))
                    .on_toggle_reveal(move |_, window, _| {
                        revealed.set(!revealed.get());
                        window.refresh();
                    })
            }),
        ],
    )
}

// --------------------------------------------------- one-time code ring --

fn code() -> Zeroizing<String> {
    Zeroizing::new(CODE.to_string())
}

/// Both sizes: masked, shown, in the last seconds with the next code, masked
/// in the last seconds, and without a code.
fn one_time_codes() -> Div {
    let period = Duration::from_secs(30);
    let plenty = Duration::from_secs(25);
    let last = Duration::from_secs(4);
    sections([OtpSize::Row16, OtpSize::Detail18].map(|size| {
        let size_name = named(size);
        let ring = |state: &str, remaining: Duration| {
            OtpRing::new(
                id(format_args!("otp-{size_name}-{state}")),
                remaining,
                period,
            )
            .size(size)
        };
        section(
            size_name.clone(),
            [
                cell("masked, 25 s", ring("masked", plenty).code(code())),
                cell(
                    "shown, 25 s",
                    ring("shown", plenty).code(code()).masked(false),
                ),
                cell(
                    "shown, 4 s, next code",
                    ring("next", last)
                        .code(code())
                        .next_code(Zeroizing::new(NEXT_CODE.to_string()))
                        .masked(false),
                ),
                cell("masked, 4 s", ring("masked-last", last).code(code())),
                cell("no code, 25 s", ring("none", plenty)),
            ],
        )
    }))
}

// --------------------------------------------------------- field card --

/// The four cards of the preview with the keys of the command table, in
/// every state, one below the other as the preview shows them.
fn field_cards(samples: &Samples) -> Div {
    let keys = |command: CommandId| {
        registry::command(command)
            .and_then(|spec| spec.keys.first().copied())
            .unwrap_or_default()
    };
    let period = Duration::from_secs(30);
    let cards = |state: &str, remaining: u64| {
        let card_id = |name: &str| id(format_args!("card-{state}-{name}"));
        [
            FieldCard::user(card_id("user"), "n.weiss@nordhafen.example")
                .shortcut(keys(CommandId::ENTRY_COPY_USERNAME)),
            FieldCard::password(card_id("password")).shortcut(keys(CommandId::ENTRY_COPY_PASSWORD)),
            FieldCard::code(card_id("code"), Duration::from_secs(remaining), period)
                .shortcut(keys(CommandId::ENTRY_COPY_CODE)),
            FieldCard::address(
                card_id("address"),
                "https://portal.nordhafen.example/login?next=%2Fdashboard",
            )
            .shortcut(keys(CommandId::ENTRY_COPY_URL)),
        ]
    };
    let column = |cards: Vec<FieldCard>| {
        wide(dimension::WIDTH_PANEL_PREVIEW, div())
            .flex()
            .flex_col()
            .gap(u(dimension::SPACE_8))
            .children(cards)
    };
    let nothing = |_: &ClickEvent, _: &mut Window, _: &mut App| {};
    section(
        "field card",
        [
            cell(
                "normal",
                column(cards("normal", 12).map(|c| c.on_copy(nothing)).into()),
            ),
            cell(
                "flash, last seconds",
                column(
                    cards("flash", 4)
                        .map(|c| c.copied(CopyState::Flash).on_copy(nothing))
                        .into(),
                ),
            ),
            cell(
                "tick",
                column(
                    cards("tick", 25)
                        .map(|c| c.copied(CopyState::Check).on_copy(nothing))
                        .into(),
                ),
            ),
            cell("without a handler", column(cards("plain", 12).into())),
            cell(
                "answers clicks",
                column(vec![
                    FieldCard::password("card-live")
                        .shortcut(keys(CommandId::ENTRY_COPY_PASSWORD))
                        .copied(samples.card_copied.get())
                        .on_copy(flash_then_tick(
                            samples.card_copied.clone(),
                            samples.card_timer.clone(),
                        )),
                ]),
            ),
        ],
    )
}

// -------------------------------------------------------- copy thread --

/// The thread with all of the time left, with half and a tenth of it, once
/// the copy is cleared, and with nothing copied.
fn copy_threads() -> Div {
    let states = [
        (
            "just copied",
            ThreadState::Running {
                share: 1.,
                seconds: 10,
            },
        ),
        (
            "half the time left",
            ThreadState::Running {
                share: 0.5,
                seconds: 5,
            },
        ),
        (
            "a second left",
            ThreadState::Running {
                share: 0.1,
                seconds: 1,
            },
        ),
        ("cleared", ThreadState::Cleared),
        ("nothing copied", ThreadState::Idle),
    ];
    sections(states.map(|(name, state)| {
        titled(
            name,
            wide(
                dimension::WIDTH_PANEL,
                CopyThread::new(id(format_args!("thread-{name}")), state).on_clear(|_, _, _| {}),
            ),
        )
    }))
}

// --------------------------------------------------------- action bar --

/// The bar with its action, with what can stand in its place, with each
/// status, with a list open, and in a narrow box.
fn action_bars() -> Div {
    let bar =
        |name: &str| ActionBar::new(id(format_args!("bar-{name}"))).actions("cmd-k", |_, _, _| {});
    let copied = |seconds| BarStatus::copied(tr!("quick.footer.copied.password"), seconds);
    let nothing = |_: &ClickEvent, _: &mut Window, _: &mut App| {};
    let open_website = || Shortcut::from_keystroke("enter", tr!("quick.footer.open_website"));
    let bars = [
        ("one action", bar("normal").primary(sign_in())),
        ("a web login", bar("website").primary(open_website())),
        (
            "after a copy",
            bar("copied")
                .primary(open_website())
                .status(copied(Some(10)))
                .news(true)
                .on_clear(nothing),
        ),
        (
            "after a copy, a long action gives way",
            bar("copied-tight")
                .primary(sign_in())
                .status(copied(Some(10)))
                .news(true)
                .on_clear(nothing),
        ),
        (
            "a status that gives way itself, no room for the seconds",
            bar("status-tight")
                .primary(sign_in())
                .status(copied(Some(10)))
                .on_clear(nothing),
        ),
        (
            "after a copy that is kept",
            bar("kept")
                .primary(sign_in())
                .status(copied(None))
                .news(true)
                .on_clear(nothing),
        ),
        (
            "cleared",
            bar("cleared")
                .primary(sign_in())
                .status(BarStatus::cleared())
                .news(true),
        ),
        (
            "production, asks first",
            bar("asks").notice(BarNotice::Asks {
                question: tr!("quick.question.sign_in", keys = "\u{23ce}"),
                about: tr!("quick.question.about", target = "NHP 100", user = "N.WEISS"),
                gives: Vec::new(),
            }),
        ),
        (
            "decision",
            bar("decision")
                .primary(sign_in())
                .notice(BarNotice::Decision {
                    text: tr!("msg.decision_needed", vault = VAULT),
                    stale: false,
                }),
        ),
        (
            "decision, a day old",
            bar("stale").primary(sign_in()).notice(BarNotice::Decision {
                text: tr!("msg.decision_needed", vault = VAULT),
                stale: true,
            }),
        ),
        (
            "failed",
            bar("failed")
                .primary(sign_in())
                .notice(BarNotice::Failed(tr!("quick.error.sign_in_failed"))),
        ),
        (
            "matches that look the same",
            bar("tie")
                .primary(sign_in())
                .status(BarStatus::Note(tp!("quick.results.same_matches", 2))),
        ),
        (
            "offline",
            bar("offline")
                .primary(sign_in())
                .status(BarStatus::Mind("As of 13:40".into())),
        ),
        ("list open", bar("open").primary(sign_in()).open(true)),
        ("nothing selected", bar("empty")),
    ];
    let narrow = titled(
        "too narrow for everything",
        wide(
            dimension::WIDTH_DETAIL_MIN,
            bar("narrow")
                .primary(sign_in())
                .status(copied(Some(10)))
                .on_clear(nothing),
        ),
    );
    sections(
        bars.into_iter()
            .map(|(name, bar)| titled(name, wide(dimension::WIDTH_PANEL, bar)))
            .chain([narrow]),
    )
}

// -------------------------------------------------------- action list --

/// A sample SAP system with everything an entry can have.
fn system() -> Selection {
    Selection {
        kind: SelectedKind::Sap { production: false },
        explicit: true,
        url: UrlKind::Empty,
        has_password: true,
        sap_connection: true,
        has_otp: true,
        has_username: true,
    }
}

/// What the panel offers for `selection`, by the command table.
fn actions_for(selection: Option<Selection>) -> Actions {
    let ctx = CommandCtx {
        locked: false,
        query_empty: true,
        selection,
    };
    Actions::on(Surface::Panel, &ctx)
}

/// The list for a system, for a web login and with nothing selected, and one
/// that takes the arrow keys and Return once it was clicked.
fn action_lists(samples: &Samples, cx: &App) -> Div {
    let website = Selection {
        kind: SelectedKind::Web,
        url: UrlKind::Web,
        sap_connection: false,
        ..system()
    };
    let list = |name: &str, selection: Option<Selection>| {
        let list_id = id(format_args!("actions-{name}"));
        cell(
            name.to_string(),
            ActionList::new(list_id, &actions_for(selection), |_, _, _, _| {}),
        )
    };
    let ran = |last: &Rc<RefCell<String>>, command: CommandId, window: &mut Window| {
        *last.borrow_mut() = command.as_str().to_string();
        window.refresh();
    };
    let (actions, last) = (samples.actions.clone(), samples.last_run.clone());
    let clicked = samples.last_run.clone();
    let live = div()
        .id("actions-live-box")
        .track_focus(&samples.actions_focus)
        .p(u(dimension::SPACE_4))
        .border_1()
        .border_color(cx.ds().colors.border_separator.hsla)
        .on_key_down(move |event, window, _| {
            if let ActionKey::Run(command) = actions.borrow_mut().press(&event.keystroke) {
                ran(&last, command, window);
            }
            window.refresh();
        })
        .child(ActionList::new(
            "actions-live",
            &samples.actions.borrow(),
            move |command, _, window, _| ran(&clicked, command, window),
        ));
    section(
        "action list",
        [
            list("a system", Some(system())),
            list("a web login", Some(website)),
            list("nothing selected", None),
            cell(
                format!("arrow keys and Return, ran: {}", samples.last_run.borrow()),
                live,
            ),
        ],
    )
}

/// The first line for an SAP system: Return and what it does.
fn sign_in() -> Shortcut {
    Shortcut::from_keystroke(
        "enter",
        tr!(
            "quick.footer.sap_login",
            target = tr!("quick.footer.sap_system", sid = "NHP", client = "100"),
            user = "N.WEISS"
        ),
    )
}

// ------------------------------------------------------------- Ferris --

/// A small lock screen, and what plays on it.
#[derive(Clone, Default)]
struct Night {
    open: Rc<Cell<bool>>,
    ride: Ride,
    breath: BreathPhase,
    wakes: Rc<Cell<Option<WakeUp>>>,
    no: Rc<RefCell<Option<No>>>,
}

impl Night {
    /// A wrong password, or somebody who types again.
    fn answer(&self, no: Option<No>, window: &mut Window) {
        self.no.replace(no);
        window.refresh();
    }

    fn lock(&self, click: &ClickEvent, window: &mut Window, cx: &mut App) {
        self.open.set(false);
        self.wakes.set(None);
        self.no.replace(None);
        self.ride.begin(input_of(click), cx);
        window.refresh();
    }

    fn unlock(&self, click: &ClickEvent, window: &mut Window, cx: &mut App) {
        if !self.open.replace(true) {
            let wakes = WakeUp::begin(&mut Moment::new(), input_of(click), &self.breath, cx);
            self.wakes.set(wakes);
        }
        window.refresh();
    }
}

/// The lock screen, or the vault that has opened with the lock screen
/// leaving on top of it.
#[derive(IntoElement)]
struct Stage(Night);

impl RenderOnce for Stage {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ground = cx.ds().colors.bg_window.hsla;
        let middle = |figure: AnyElement| {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(figure)
        };
        let sheet = sheet(300.0, 180.0, cx);
        let night = self.0;
        if !night.open.get() {
            let figure = Ferris::breathing("ferris-night")
                .noting(&night.breath)
                .after(&night.ride)
                .saying(night.no.borrow().clone());
            return sheet.child(middle(figure.into_any_element()));
        }
        sheet
            .child(middle(caption("the vault").into_any_element()))
            .children(night.wakes.get().map(|wakes| {
                let figure = wakes.figure(LOCK_SCREEN_WIDTH, cx).into_any_element();
                wakes.over(ground, middle(figure), window, cx)
            }))
    }
}

/// A piece of a page, `width` by `height` points: his eyes follow the
/// pointer as far as its edges.
fn sheet(width: f32, height: f32, cx: &App) -> Div {
    div()
        .relative()
        .flex_none()
        .w(u(width))
        .h(u(height))
        .overflow_hidden()
        .rounded(px(dimension::RADIUS_LG))
        .border_1()
        .border_color(cx.ds().colors.border_separator.hsla)
}

/// One of his moments in the main window, in the middle of a sheet of its
/// own.
#[derive(IntoElement)]
struct OnASheet(FerrisMoment, f32);

impl RenderOnce for OnASheet {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        sheet(self.1, 180.0, cx).child(
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(self.0),
        )
    }
}

/// Every scene as it plays, with what sets it off in its caption, then the
/// steps of each motion as pictures that stay as they are, and the chest and
/// the die, the two small ones beside him.
fn ferris(samples: &Samples) -> Div {
    let night = &samples.night;
    let locks = night.clone();
    let unlocks = night.clone();
    let (wrong, types) = (night.clone(), night.clone());
    let vaults = samples.new_vaults.clone();
    let lock_screen = section(
        "lock screen",
        [cell(
            "click the chest: he rides the lid down. Click the button: he wakes up. \
             With Space both are over at once. A wrong password: he says no, and \
             keeps an eye open until somebody types",
            div()
                .flex()
                .flex_col()
                .gap(u(dimension::SPACE_8))
                .child(Stage(night.clone()))
                .child(
                    div()
                        .flex()
                        .gap(u(dimension::SPACE_8))
                        .child(
                            LockButton::new("ferris-lock")
                                .shortcut("cmd-l")
                                .on_click(move |click, window, cx| locks.lock(click, window, cx)),
                        )
                        .child(
                            Button::new(
                                "ferris-unlock",
                                ButtonKind::Secondary,
                                tr!("quick.locked.unlock_touch_id"),
                            )
                            .on_click(move |click, window, cx| unlocks.unlock(click, window, cx)),
                        )
                        .child(
                            Button::new("ferris-no", ButtonKind::Secondary, "Wrong password")
                                .on_click(move |_, window, cx| {
                                    wrong.answer(Some(No::begin(cx)), window)
                                }),
                        )
                        .child(
                            Button::new("ferris-types", ButtonKind::Secondary, "Types again")
                                .on_click(move |_, window, _| types.answer(None, window)),
                        ),
                ),
        )],
    );
    let holds = [
        ("plug", Holds::Plug),
        ("globe", Holds::Globe),
        ("key", Holds::Key),
    ];
    let waits = holds.map(|(name, holds)| {
        let moment = FerrisMoment::back_to_where_you_were(id(format_args!("ferris-{name}")), holds);
        cell(
            format!("{name}: point anywhere, click him"),
            OnASheet(moment, 240.0),
        )
    });
    let made = vaults.get();
    let main_window = section(
        "main window",
        waits.into_iter().chain([
            cell(
                "late evening: point at him",
                OnASheet(FerrisMoment::turned_in("ferris-evening"), 240.0),
            ),
            cell(
                "nothing found: point at him",
                OnASheet(FerrisMoment::upside_down("ferris-search"), 240.0),
            ),
            cell(
                "no favorites: point at him",
                OnASheet(FerrisMoment::star_is_taken("ferris-star"), 240.0),
            ),
            cell(
                "a version that has moved things: click him",
                OnASheet(FerrisMoment::moved_house("ferris-moved"), 240.0),
            ),
            cell(
                "a version with small corrections: click him",
                OnASheet(FerrisMoment::swept("ferris-swept"), 240.0),
            ),
            cell(
                "a new vault: he waves once by himself, then point at him",
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(u(dimension::SPACE_8))
                    .child(OnASheet(
                        FerrisMoment::made_room(id(format_args!("ferris-room-{made}"))),
                        340.0,
                    ))
                    .child(
                        Button::new("ferris-new-vault", ButtonKind::Secondary, "New vault")
                            .on_click(move |click, window, cx| {
                                // The app's windows note this at their root.
                                note_input(input_of(click), cx);
                                vaults.set(vaults.get() + 1);
                                window.refresh();
                            }),
                    ),
            ),
        ]),
    );
    let snags = [
        ("nothing is there", Snag::Nothing),
        ("nobody answers", Snag::NoConnection),
        ("a file does not open", Snag::Shut),
        ("somebody may not", Snag::NoAccess),
    ];
    let went_wrong = section(
        "beside what did not work",
        snags.map(|(name, snag)| {
            let moment = FerrisMoment::beside(id(format_args!("ferris-{snag:?}")), snag);
            cell(format!("{name}: point at him"), OnASheet(moment, 240.0))
        }),
    );
    let steps = |name: &str, times: &[u64], draw: &dyn Fn(Duration) -> AnyElement| {
        section(
            name.to_string(),
            times.iter().map(|ms| {
                let at = Duration::from_millis(*ms);
                cell(format!("{ms} ms"), draw(at))
            }),
        )
    };
    let moment = |moment: FerrisMoment, at| moment.frame(at).into_any_element();
    sections([
        lock_screen,
        main_window,
        went_wrong,
        section(
            "the chest and the die",
            [
                cell(
                    "lock button",
                    LockButton::new("chest-lock")
                        .shortcut("cmd-l")
                        .on_click(|_, _, _| {}),
                ),
                cell("open", Chest::new("chest-open").frame(0.0)),
                cell("half way", Chest::new("chest-half").frame(0.5)),
                cell("shut", Chest::new("chest-shut").frame(1.0)),
                cell(
                    "rolls on a click",
                    RollButton::new("die-rolls", "Roll", "Roll a new password")
                        .on_click(|_, _, _| {}),
                ),
                cell(
                    "production: only the side changes",
                    RollButton::new("die-still", "Roll", "Roll a new password")
                        .still(true)
                        .on_click(|_, _, _| {}),
                ),
            ],
        ),
        steps(
            "the die rolls",
            &[0, 40, 80, 120, 160, 200, 240, 280, 320],
            &|at| DieFace::frame([5, 3, 6], at).into_any_element(),
        ),
        section(
            "still pictures",
            [
                cell("asleep", Ferris::asleep()),
                cell("awake", Ferris::awake()),
                cell("asleep, 64 wide", Ferris::asleep().width(64.0)),
                cell(
                    "waiting",
                    FerrisMoment::back_to_where_you_were("", Holds::Plug).frame(Duration::ZERO),
                ),
                cell(
                    "late evening",
                    FerrisMoment::turned_in("").frame(Duration::ZERO),
                ),
            ],
        ),
        steps(
            "riding the lid down",
            &[0, 60, 130, 180, 240, 300, 380, 460, 520, 640],
            &|at| Ferris::riding(at).into_any_element(),
        ),
        steps(
            "waking up",
            &[0, 40, 80, 120, 160, 200, 240, 280, 320],
            &|at| Ferris::waking(at).into_any_element(),
        ),
        steps(
            "saying no",
            &[0, 40, 80, 120, 160, 200, 240, 280, 320],
            &|at| Ferris::says_no(at).into_any_element(),
        ),
        steps(
            "nobody answers",
            &[0, 80, 160, 240, 320, 400, 480, 560, 640],
            &|at| moment(FerrisMoment::beside("", Snag::NoConnection), at),
        ),
        steps(
            "a file does not open",
            &[0, 100, 200, 300, 400, 500, 600, 700, 820],
            &|at| moment(FerrisMoment::beside("", Snag::Shut), at),
        ),
        steps(
            "somebody may not",
            &[0, 90, 180, 270, 360, 450, 540, 630, 720],
            &|at| moment(FerrisMoment::beside("", Snag::NoAccess), at),
        ),
        steps("waving", &[0, 80, 160, 240, 320, 480, 640], &|at| {
            moment(FerrisMoment::back_to_where_you_were("", Holds::Globe), at)
        }),
        steps(
            "nothing found, nothing is there",
            &[0, 40, 120, 200, 320, 420, 620, 860, 1200],
            &|at| moment(FerrisMoment::upside_down(""), at),
        ),
        steps("no favorites", &[0, 80, 160, 240, 320, 480, 640], &|at| {
            moment(FerrisMoment::star_is_taken(""), at)
        }),
        steps("a new vault", &[0, 120, 200, 320, 420, 640], &|at| {
            moment(FerrisMoment::made_room(""), at)
        }),
    ])
}

// ------------------------------------------------------------- glyphs --

/// Every glyph of the design system at 12, 16 and 20 points, with its name
/// under it.
fn glyphs(cx: &App) -> Div {
    let color = cx.ds().colors.text_primary.hsla;
    let sizes = [IconSize::Chip12, IconSize::Standard16, IconSize::Large20];
    section(
        "12, 16 and 20 points",
        icons::all().iter().map(|icon| {
            cell(
                icon.name(),
                div()
                    .flex()
                    .items_end()
                    .gap(u(dimension::SPACE_8))
                    .children(sizes.map(|size| glyph(*icon, size).text_color(color))),
            )
        }),
    )
}

/// The four status glyphs and the color each stands with.
fn statuses(colors: &ColorSet) -> [(FpIcon, Hsla); 4] {
    [
        (FpIcon::StatusOk, colors.status_ok_text.hsla),
        (FpIcon::StatusAttention, colors.status_attention_text.hsla),
        (FpIcon::StatusDecision, colors.status_decision_text.hsla),
        (FpIcon::StatusDanger, colors.status_danger_text.hsla),
    ]
}

/// The four status shapes side by side, large in the text color, so that
/// the shape alone tells them apart, then at 20 points in their colors.
fn status_shapes(cx: &App) -> Div {
    let colors = cx.ds().colors;
    let text = colors.text_primary.hsla;
    sections([
        section(
            "64 points, in the text color",
            statuses(colors).map(|(icon, _)| {
                cell(
                    icon.name(),
                    glyph(icon, IconSize::Large20)
                        .size(u(SHAPE_SIZE))
                        .text_color(text),
                )
            }),
        ),
        section(
            "20 points, in the color of the status",
            statuses(colors).map(|(icon, color)| {
                cell(
                    icon.name(),
                    glyph(icon, IconSize::Large20).text_color(color),
                )
            }),
        ),
    ])
}

/// A glyph of the Kit's that the app draws again: the path the Kit loads
/// it from, which the app's file answers, and the Kit's own drawing.
pub struct KitGlyph {
    pub path: SharedString,
    pub kit: Cow<'static, [u8]>,
}

impl KitGlyph {
    /// The glyph's name, the file without its folder and extension.
    fn name(&self) -> &str {
        self.path
            .trim_start_matches("icons/")
            .trim_end_matches(".svg")
    }
}

/// The glyphs of the Kit's own bundle for which the app hands out a file of
/// its own, in the order of their paths. The app asks its own files before
/// the Kit's, so these are the ones every Kit control draws differently.
pub fn kit_glyphs() -> Vec<KitGlyph> {
    let app = AppAssets::new();
    let kit = gpui_kit_assets::Assets;
    let mut paths = kit.list("icons/").unwrap_or_default();
    paths.sort();
    paths
        .into_iter()
        .filter_map(|path| {
            let original = kit.load(&path).ok().flatten()?;
            let drawn = app.load(&path).ok().flatten()?;
            (drawn != original).then_some(KitGlyph {
                path,
                kit: original,
            })
        })
        .collect()
}

/// Each of the Kit's glyphs that the app draws again: the app's drawing,
/// which every Kit control shows, next to the Kit's own, at 16 and 32
/// points.
fn kit_glyph_page(samples: &Samples, cx: &App) -> Div {
    let color = cx.ds().colors.text_primary.hsla;
    let pair = |glyph: &KitGlyph, size: f32| {
        div()
            .flex()
            .items_end()
            .gap(u(dimension::SPACE_8))
            .child(
                Icon::empty()
                    .path(glyph.path.clone())
                    .size(u(size))
                    .text_color(color),
            )
            .child(
                Icon::empty()
                    .data(&glyph.kit)
                    .size(u(size))
                    .text_color(color),
            )
    };
    section(
        "the app's drawing, then the Kit's",
        samples.kit_glyphs.iter().map(|glyph| {
            cell(
                glyph.name().to_string(),
                div()
                    .flex()
                    .items_end()
                    .gap(u(dimension::SPACE_16))
                    .children(KIT_SIZES.map(|size| pair(glyph, size))),
            )
        }),
    )
}
