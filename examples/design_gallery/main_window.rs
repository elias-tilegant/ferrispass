//! The parts of the main window, and windows put together from them.
//!
//! The first page has every part in every state, on the surface it lies on.
//! The others put the parts together as the window will, each time around
//! another vault, [`Scene`]: a consultant's with an SAP system open, the same
//! with more folders than the sidebar has room for, a private person's, and
//! one without any folder. People, companies, systems and websites are made
//! up, and so are the icons of the websites.
//!
//! The words are samples. The window takes its words from the text keys; here
//! they stand beside each other in German and in English, [`say`].

use std::time::Duration;

use ferrispass::app::kinds::Sid;
use ferrispass::custom_icon;
use ferrispass::domain::FaviconImage;
use ferrispass::ui::ds::ActiveTokens as _;
use ferrispass::ui::ds::components::main_window::{
    EntryColumn, EntryList, EntryRow, EntryShape, EntryStep, EntryTile, EntryTitle, EntryTop, Fact,
    Facts, FieldLine, FirstStep, GroupHead, HangRoom, KindWord, LiesOn, ListHead, ListZone,
    MainAction, NoteText, Notice, NoticeTone, PlaceRow, PlaceZone, QuietVerb, RowName, RowWord,
    SearchCapsule, Sidebar, Slip, StateLine, SyncLine, SyncState, SystemLine, SystemRole,
    SystemStop, TileLetter, Tool, Underlay, VaultMark, VerbSize, Voice, WindowGround, WindowThread,
    entry_width, list_width, sidebar_width,
};
use ferrispass::ui::ds::components::{Chest, RowParts, ThreadState};
use ferrispass::ui::ds::icons::{FpIcon, IconSize, glyph};
use ferrispass::ui::ds::tokens::dimension;
use ferrispass::ui::ds::typography::{TextStyle, TextStyled as _, u};
use gpui::{
    AnyElement, App, AppContext as _, Div, Entity, FocusHandle, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, RenderOnce, ScrollHandle, SharedString, Styled as _, Window,
    div, px,
};
use gpui_component::input::InputState;
use zeroize::Zeroizing;

use crate::pages::{SECRET, caption};

pub mod editor;
pub mod editor_parts;
pub mod hard_cases;
pub mod security;

/// `de` while the gallery shows German, `en` otherwise.
pub fn say(de: &'static str, en: &'static str) -> SharedString {
    if &*rust_i18n::locale() == "de" {
        de
    } else {
        en
    }
    .into()
}

/// What a window of these pages keeps between frames: the inputs, the stops
/// for Tab, where each part is scrolled to, and the icons. Two windows on one
/// page have one of these each.
pub struct Samples {
    search: Entity<InputState>,
    searched: Entity<InputState>,
    /// The fields of the editor.
    fields: editor::Fields,
    focus: [FocusHandle; 5],
    scroll: [ScrollHandle; 3],
    lists: HangRoom,
    /// Whether a state of the editor shows a ring where the keyboard is in it.
    /// Not for somebody who goes through the window with Tab.
    pub rings: bool,
    icons: [Option<FaviconImage>; Site::ALL.len()],
    days: security::Days,
}

impl Samples {
    /// `narrow` is for a window whose entry is narrow: its fields have less
    /// room for what they say while they are empty.
    pub fn new(narrow: bool, window: &mut Window, cx: &mut App) -> Self {
        let mut input =
            |text: &'static str| cx.new(|cx| InputState::new(window, cx).default_value(text));
        let [search, searched] = ["", "mwp"].map(&mut input);
        Self {
            search,
            searched,
            fields: editor::Fields::new(narrow, window, cx),
            focus: std::array::from_fn(|_| cx.focus_handle()),
            scroll: std::array::from_fn(|_| ScrollHandle::new()),
            lists: HangRoom::default(),
            rings: true,
            icons: Site::ALL.map(|site| custom_icon::decode(&site_icon(site))),
            days: security::Days::new(cx),
        }
    }

    /// The input behind a field of the editor.
    #[cfg(test)]
    pub fn field(&self, key: &str) -> &Entity<InputState> {
        self.fields.line(key)
    }

    fn website(&self, site: Site) -> EntryTile {
        EntryTile::website(self.icons[site as usize].clone(), None)
    }

    /// Puts the texts an input keeps as it was given them into the current
    /// language.
    pub fn follow_language(&self, window: &mut Window, cx: &mut App) {
        for search in [&self.search, &self.searched] {
            search.update(cx, |state, cx| {
                let words = say("In allen Tresoren suchen", "Search all vaults");
                state.set_placeholder(words, window, cx)
            });
        }
        self.fields.follow_language(window, cx);
    }
}

// ------------------------------------------------------------- icons --

#[derive(Clone, Copy)]
enum Site {
    Supplier,
    Tickets,
    Mail,
    Films,
    Books,
    Bank,
    Service,
    Club,
    Doctor,
    Purchases,
}

impl Site {
    const ALL: [Site; 10] = [
        Site::Supplier,
        Site::Tickets,
        Site::Mail,
        Site::Films,
        Site::Books,
        Site::Bank,
        Site::Service,
        Site::Club,
        Site::Doctor,
        Site::Purchases,
    ];
}

/// A made-up website icon as a PNG: white lines on a color.
fn site_icon(site: Site) -> Vec<u8> {
    const SIDE: u32 = 128;
    // The icons are drawn on a square of 32.
    const UNIT: f32 = SIDE as f32 / 32.;
    let mut picture = tiny_skia::Pixmap::new(SIDE, SIDE).expect("a picture with a size");
    let (r, g, b) = match site {
        Site::Supplier => (91, 75, 168),
        Site::Tickets => (34, 68, 110),
        Site::Mail => (38, 101, 168),
        Site::Films => (150, 38, 62),
        Site::Books => (122, 82, 36),
        Site::Bank => (30, 110, 92),
        Site::Service => (42, 92, 168),
        Site::Club => (61, 122, 87),
        Site::Doctor => (45, 127, 140),
        Site::Purchases => (107, 78, 122),
    };
    picture.fill(tiny_skia::Color::from_rgba8(r, g, b, 255));
    let mut path = tiny_skia::PathBuilder::new();
    let mut line = |points: &[(f32, f32)]| {
        for (at, (x, y)) in points.iter().enumerate() {
            if at == 0 {
                path.move_to(*x, *y);
            } else {
                path.line_to(*x, *y);
            }
        }
    };
    match site {
        // A ring.
        Site::Supplier => path.push_circle(16., 16., 6.4),
        // Two waves.
        Site::Tickets => {
            for y in [13.2, 20.8] {
                path.move_to(7., y);
                path.cubic_to(10., y, 10., y - 2.8, 13., y - 2.8);
                path.cubic_to(16., y - 2.8, 16., y, 19., y);
                path.cubic_to(22., y, 22., y - 2.8, 25., y - 2.8);
            }
        }
        // An envelope.
        Site::Mail => {
            line(&[(8., 10.5), (24., 10.5), (24., 21.5), (8., 21.5), (8., 10.5)]);
            line(&[(8., 11.), (16., 17.), (24., 11.)]);
        }
        // What starts a film.
        Site::Films => line(&[(12.5, 9.5), (22.5, 16.), (12.5, 22.5), (12.5, 9.5)]),
        // An open book.
        Site::Books => {
            line(&[(16., 11.5), (8., 9.5), (8., 20.5), (16., 22.5)]);
            line(&[
                (16., 22.5),
                (24., 20.5),
                (24., 9.5),
                (16., 11.5),
                (16., 22.5),
            ]);
        }
        // A roof on three columns.
        Site::Bank => {
            line(&[(8., 14.), (16., 9.), (24., 14.), (8., 14.)]);
            for x in [10.5, 16., 21.5] {
                line(&[(x, 17.), (x, 22.5)]);
            }
        }
        // A flame.
        Site::Service => {
            path.move_to(16.6, 8.);
            path.cubic_to(17., 12., 21.6, 13.6, 21.6, 18.2);
            path.cubic_to(21.6, 21.4, 19.2, 23.6, 16., 23.6);
            path.cubic_to(12.800, 23.6, 10.4, 21.4, 10.4, 18.4);
            path.cubic_to(10.4, 16.4, 11.4, 15., 12.8, 14.);
            path.cubic_to(13., 15.4, 13.6, 16.2, 14.6, 16.4);
            path.cubic_to(14.300, 13.2, 14.800, 10.2, 16.6, 8.);
        }
        // Hills.
        Site::Club => line(&[
            (9., 20.5),
            (14., 12.5),
            (18., 18.5),
            (20., 15.5),
            (23., 20.5),
        ]),
        // A cross.
        Site::Doctor => {
            line(&[(16., 9.5), (16., 22.5)]);
            line(&[(9.5, 16.), (22.5, 16.)]);
        }
        // An M.
        Site::Purchases => line(&[
            (9.5, 22.),
            (9.5, 10.5),
            (16., 17.5),
            (22.5, 10.5),
            (22.5, 22.),
        ]),
    }
    let width = match site {
        Site::Supplier | Site::Doctor => 3.,
        _ => 2.4,
    };
    let mut white = tiny_skia::Paint::default();
    white.set_color_rgba8(255, 255, 255, 255);
    white.anti_alias = true;
    let stroke = tiny_skia::Stroke {
        width,
        line_cap: tiny_skia::LineCap::Round,
        line_join: tiny_skia::LineJoin::Round,
        ..tiny_skia::Stroke::default()
    };
    picture.stroke_path(
        &path.finish().expect("a path"),
        &white,
        &stroke,
        tiny_skia::Transform::from_scale(UNIT, UNIT),
        None,
    );
    picture.encode_png().expect("a PNG")
}

// -------------------------------------------------------------- data --

fn team() -> SharedString {
    "Team Beratung".into()
}

fn team_mark(cx: &App) -> VaultMark {
    VaultMark::team(cx.ds().colors.team_teal.hsla)
}

fn personal() -> SharedString {
    say("Persönlich", "Personal")
}

fn notes() -> SharedString {
    say(
        "Wartung sonntags von 2 bis 6 Uhr. Transporte nur nach Freigabe durch das Projektbüro.",
        "Maintenance on Sundays from 2 to 6. Transports only after the project office has approved them.",
    )
}

fn user() -> SharedString {
    say("Benutzer", "User")
}

fn password() -> SharedString {
    say("Passwort", "Password")
}

/// The role of a sample system.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    Development,
    Quality,
    Production,
}

impl Role {
    fn word(self) -> SharedString {
        match self {
            Self::Development => say("Entwicklung", "Development"),
            Self::Quality => say("Qualität", "Quality"),
            Self::Production => say("Produktion", "Production"),
        }
    }

    fn spoken(self) -> SharedString {
        match self {
            Self::Development => say("Entwicklungssystem", "Development system"),
            Self::Quality => say("Qualitätssystem", "Quality system"),
            Self::Production => say("Produktivsystem", "Production system"),
        }
    }
}

fn sid_tile(sid: &str, role: Role) -> EntryTile {
    match Sid::parse(sid) {
        Some(sid) => EntryTile::monogram(&sid),
        None => EntryTile::new(FpIcon::TypeSap),
    }
    .production(role == Role::Production)
}

/// The row of a sample system.
fn system(id: impl std::fmt::Display, sid: &str, role: Role) -> EntryRow {
    system_at(id, sid, "100", role, CUSTOMER)
}

fn system_at(
    id: impl std::fmt::Display,
    sid: &str,
    client: &str,
    role: Role,
    customer: &'static str,
) -> EntryRow {
    let name = format!("{sid} {client}");
    let parts = RowParts::new(say("SAP-System", "SAP system"), name.clone())
        .role_word(role.spoken())
        .customer(customer)
        .client(format!("{} {client}", say("Mandant", "Client")))
        .user("N.WEISS")
        .vault(team());
    EntryRow::new(
        SharedString::from(format!("{id}-{sid}")),
        sid_tile(sid, role),
        name,
        RowName::new(parts),
    )
    .second("N.WEISS")
    .role(role.word(), role == Role::Production)
    .on_click(|_, _, _| {})
}

/// The row of an entry of a private person. `kind` is empty for one whose
/// kind is not certain.
fn mine(name: SharedString, second: SharedString, kind: SharedString, tile: EntryTile) -> EntryRow {
    let parts = RowParts::new(kind, name.clone())
        .user(second.clone())
        .vault(personal());
    EntryRow::new(name.clone(), tile, name, RowName::new(parts))
        .second(second)
        .on_click(|_, _, _| {})
}

/// The row of an entry of the consultant's that is no SAP system.
fn other(
    name: SharedString,
    second: SharedString,
    kind: SharedString,
    tile: EntryTile,
) -> EntryRow {
    let parts = RowParts::new(kind, name.clone())
        .customer("Nordhafen AG")
        .user(second.clone())
        .vault(team());
    EntryRow::new(name.clone(), tile, name, RowName::new(parts))
        .second(second)
        .on_click(|_, _, _| {})
}

// ------------------------------------------------------------ window --

/// Whose vault a window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    /// A consultant's: customers as folders, a team, an SAP system open.
    Work,
    /// The same with fourteen folders, more than a window of 760 shows.
    ManyFolders,
    /// A private person's, with two folders and a website open.
    Private,
    /// A private person's without any folder and without a sync, with an entry
    /// open whose kind is not certain.
    NoFolders,
}

impl Scene {
    fn is_work(self) -> bool {
        matches!(self, Scene::Work | Scene::ManyFolders)
    }
}

/// The folder that is open in the consultant's vault.
const CUSTOMER: &str = "Nordhafen AG";

/// A window `width` by `height` pixels, with a row of the list and the entry
/// it belongs to open.
pub fn window(samples: &Samples, scene: Scene, width: f32, height: f32, cx: &App) -> Div {
    let entry = match scene {
        Scene::Work | Scene::ManyFolders => sap_entry,
        Scene::Private => films_entry,
        Scene::NoFolders => wifi_entry,
    };
    let list = entries(samples, scene, true, cx);
    let sidebar = sidebar(samples, scene, cx);
    around(samples, sidebar, list, (width, height), entry, cx)
}

/// `sidebar` and `entries` around an entry.
fn around(
    samples: &Samples,
    sidebar: Sidebar,
    entries: Div,
    (width, height): (f32, f32),
    entry: impl Fn(&Samples, EntryShape, &App) -> EntryColumn,
    cx: &App,
) -> Div {
    let list = list_width(px(width));
    let side = sidebar_width(px(width), px(cx.ds().text_size));
    let room = entry_width(px(width), list, Some(side));
    let shape = EntryShape::for_width(room, px(cx.ds().text_size));
    let ground = WindowGround::new(entry(samples, shape, cx))
        .list(list, entries)
        .sidebar(side, sidebar);
    framed(ground, (width, height), cx)
}

/// A window of this size, with the buttons macOS puts there.
pub fn framed(ground: WindowGround, (width, height): (f32, f32), cx: &App) -> Div {
    div()
        .flex_none()
        .relative()
        .w(px(width))
        .h(px(height))
        .child(ground)
        .child(window_buttons(cx))
}

/// Where macOS puts the buttons of the window.
fn window_buttons(cx: &App) -> Div {
    let colors = cx.ds().colors;
    div()
        .absolute()
        // In the middle of the sidebar's title zone, which is 44 high.
        .top(px(8. - 6. + 22. * cx.ds().text_size / 13.))
        .left(px(20.))
        .flex()
        .gap(px(8.))
        .children((0..3).map(|_| {
            div()
                .size(px(12.))
                .rounded_full()
                .bg(colors.ground_text_secondary.hsla)
        }))
}

/// The shut chest, the sign of a locked vault.
fn shut_chest(cx: &App) -> AnyElement {
    glyph(FpIcon::ChestShut, IconSize::Standard16)
        .text_color(cx.ds().colors.ground_text_secondary.hsla)
        .into_any_element()
}

/// The chest that locks everything. Its lid shuts under the pointer.
fn lock(id: &'static str, cx: &App) -> Tool {
    let colors = cx.ds().colors;
    let chest =
        Chest::new((id, 0_u64)).inks(colors.ground_text_secondary.hsla, colors.ground_text.hsla);
    Tool::drawn(id, chest, say("Alles sperren", "Lock everything"))
        .keys("cmd-l")
        .on_click(|_, _, _| {})
}

/// The folders of the consultant with many of them.
const MANY: [&str; 14] = [
    "Beispiel Medizintechnik GmbH",
    "Beispielbau Nord",
    "Brenner Antriebe",
    "Brenner Getriebe",
    "Musterhandel Verwaltungsgesellschaft mbH",
    "Musterkontor",
    "Musterlogistik Süd",
    "Musterwerk GmbH",
    CUSTOMER,
    "Nordhafen Logistik Beteiligungs AG",
    "Nordhafen Spedition",
    "Probeform Verpackungen",
    "Süderhafen Energie",
    "Westermuster Textil",
];

/// What the sidebar of a window says.
struct Places {
    /// The folders, each with an id.
    folders: Vec<(&'static str, SharedString)>,
    /// The id of the folder that is open. Without one it is all entries.
    open: Option<&'static str>,
    /// Whether there is the vault of a team beside one's own.
    team: bool,
    /// Whether "Security" has something to say.
    notices: bool,
    /// The sync, for a vault that has one.
    sync: Option<(SyncState, SharedString)>,
    /// Whether the window shows a page that is no place of the vault.
    elsewhere: bool,
}

fn up_to_date() -> Option<(SyncState, SharedString)> {
    let words = say("Aktuell, 10:42", "Up to date, 10:42");
    Some((SyncState::UpToDate, words))
}

pub fn sidebar(samples: &Samples, scene: Scene, cx: &App) -> Sidebar {
    let folders = match scene {
        Scene::Work => ["Brenner Antriebe", "Musterwerk GmbH", CUSTOMER]
            .map(|name| (name, name.into()))
            .to_vec(),
        Scene::ManyFolders => MANY.map(|name| (name, name.into())).to_vec(),
        Scene::Private => vec![
            ("family", say("Familie", "Family")),
            ("money", say("Finanzen", "Finances")),
        ],
        Scene::NoFolders => Vec::new(),
    };
    let places = Places {
        folders,
        open: scene.is_work().then_some(CUSTOMER),
        team: scene.is_work(),
        notices: true,
        sync: up_to_date().filter(|_| scene != Scene::NoFolders),
        elsewhere: false,
    };
    sidebar_of(samples, places, cx)
}

/// The sidebar of a private person beside a page that is no place in the
/// vault.
pub fn sidebar_beside_a_page(samples: &Samples, cx: &App) -> Sidebar {
    let places = Places {
        folders: vec![
            ("family", say("Familie", "Family")),
            ("money", say("Finanzen", "Finances")),
        ],
        open: None,
        team: false,
        notices: true,
        sync: up_to_date(),
        elsewhere: true,
    };
    sidebar_of(samples, places, cx)
}

fn sidebar_of(samples: &Samples, shown: Places, cx: &App) -> Sidebar {
    let place =
        |id: &'static str, name: SharedString| PlaceRow::new(id, name).on_open(|_, _, _| {});
    let [top, middle, bottom, ..] = &samples.focus;
    let open = shown.open;
    let cursor = shown.folders.iter().position(|(id, _)| Some(*id) == open);
    let folders: Vec<_> = shown
        .folders
        .into_iter()
        .map(|(id, name)| place(id, name).current(Some(id) == open))
        .collect();
    let mut places = PlaceZone::new(
        "middle",
        say("Ordner und Tresore", "Folders and vaults"),
        middle.clone(),
    )
    .scrolls(&samples.scroll[0]);
    if let Some(cursor) = cursor {
        places = places.cursor(cursor);
    }
    if !folders.is_empty() {
        places = places.group(say("Ordner", "Folders"), folders);
    }
    let mut own = place("own", personal()).vault(VaultMark::own());
    let mut vaults = Vec::new();
    let mut security = place("security", say("Sicherheit", "Security")).glyph(FpIcon::Security);
    if shown.team {
        own = own.shown(say("angezeigt", "shown")).chooses(say(
            "öffnet die Liste der Tresore",
            "opens the list of vaults",
        ));
        vaults.push(place("team", team()).shared_vault(say("geteilt", "shared")));
    } else {
        vaults.push(place("add", say("Tresor hinzufügen", "Add vault")).glyph(FpIcon::Plus));
    }
    if shown.notices {
        security = security.words(say("3 Hinweise", "3 notices"));
    }
    let bar = Sidebar::new("sidebar", say("Orte", "Places"))
        .tool(
            Tool::new(
                "hide-sidebar",
                FpIcon::Sidebar,
                say("Seitenleiste ausblenden", "Hide sidebar"),
            )
            .keys("ctrl-cmd-s")
            .on_click(|_, _, _| {}),
        )
        .top(
            PlaceZone::new("top", say("Übersicht", "Overview"), top.clone())
                .rows([own])
                .rows([
                    place("all", say("Alle Einträge", "All entries"))
                        .glyph(FpIcon::AllEntries)
                        .current(open.is_none() && !shown.elsewhere),
                    place("favorites", say("Favoriten", "Favorites")).glyph(FpIcon::Star),
                    place("recent", say("Zuletzt benutzt", "Recently used")).glyph(FpIcon::Clock),
                ]),
        )
        .middle(places.group(
            match shown.team {
                true => say("Weitere Tresore", "Other vaults"),
                false => say("Tresore", "Vaults"),
            },
            vaults,
        ))
        .bottom(
            PlaceZone::new(
                "bottom",
                say("Sicherheit und Papierkorb", "Security and trash"),
                bottom.clone(),
            )
            .rows([
                security,
                place("trash", say("Papierkorb", "Trash")).glyph(FpIcon::Trash),
            ]),
        )
        .settings(
            Tool::new(
                "settings",
                FpIcon::Settings,
                say("Einstellungen …", "Settings…"),
            )
            .keys("cmd-,")
            .on_click(|_, _, _| {}),
        )
        .lock(lock("lock", cx));
    match shown.sync {
        Some((state, words)) => {
            bar.sync(SyncLine::new("sync", state, words).on_click(|_, _, _| {}))
        }
        None => bar,
    }
}

fn search(id: &'static str, state: &Entity<InputState>) -> SearchCapsule {
    SearchCapsule::new(id, say("Suchen", "Search"), state)
        .keys("cmd-f")
        .on_clear(say("Suche leeren", "Clear search"), |_, _, _| {})
}

fn plus(id: &'static str) -> Tool {
    Tool::new(id, FpIcon::Plus, say("Neuer Eintrag", "New entry"))
        .keys("cmd-n")
        .on_click(|_, _, _| {})
}

fn legend(team_count: usize, own_count: usize, cx: &App) -> Voice {
    Voice::Legend(vec![
        (team_mark(cx), format!("{} {team_count}", team()).into()),
        (
            VaultMark::own(),
            format!("{} {own_count}", personal()).into(),
        ),
    ])
}

/// The groups of a private person's list with their rows. The website of
/// `Private` and the Wi-Fi of `NoFolders` are open.
fn private_groups(samples: &Samples, scene: Scene) -> Vec<(SharedString, Vec<EntryRow>)> {
    let account = SharedString::from("nora.weiss@hausboot.example");
    let web = |name, second: SharedString, site| {
        let kind = SharedString::from("Login");
        mine(name, second, kind, samples.website(site))
    };
    let mail = web(say("Postfach", "Mailbox"), account.clone(), Site::Mail);
    let films = web("Filmkiste".into(), account.clone(), Site::Films);
    let books = web(
        say("Buchladen am Deich", "Dike Street Books"),
        account,
        Site::Books,
    );
    let bank = web("Deichbank".into(), "3045 118 22".into(), Site::Bank);
    let wifi = mine(
        wifi_name(),
        "Hausboot-5G".into(),
        "".into(),
        EntryTile::new(FpIcon::TypeWifi),
    );
    let note = mine(
        say("Schließfach am Bahnhof", "Locker at the station"),
        say("Notiz", "Note"),
        say("Notiz", "Note"),
        EntryTile::new(FpIcon::TypeNote),
    );
    if scene == Scene::Private {
        vec![
            (say("Familie", "Family"), vec![films.selected(true), wifi]),
            (say("Finanzen", "Finances"), vec![bank]),
            (say("Ohne Ordner", "No folder"), vec![books, mail, note]),
        ]
    } else {
        vec![(
            SharedString::default(),
            vec![books, bank, films, mail, note, wifi.selected(true)],
        )]
    }
}

/// The groups of the consultant's list with their rows, the production system
/// `open` or nothing.
fn groups(samples: &Samples, open: bool) -> Vec<(SharedString, Vec<EntryRow>)> {
    let web = SharedString::from("Login");
    let account = SharedString::from("n.weiss@nordhafen.example");
    vec![
        (
            say("Weg ins Netz", "Remote access"),
            vec![other(
                "Nordhafen GP".into(),
                "GlobalProtect · n.weiss".into(),
                say("Fernzugang", "Remote access"),
                EntryTile::new(FpIcon::TypeRemote),
            )],
        ),
        (
            "EWM".into(),
            vec![
                system("row", "NHD", Role::Development)
                    .word(RowWord::Vault(VaultMark::own(), personal())),
                system("row", "NHQ", Role::Quality),
                system("row", "NHP", Role::Production).selected(open),
            ],
        ),
        (
            "S/4HANA".into(),
            vec![
                system("row", "N4D", Role::Development),
                system("row", "N4Q", Role::Quality),
                system("row", "N4P", Role::Production),
            ],
        ),
        (
            "Logins".into(),
            vec![
                other(
                    say("Lieferantenportal", "Supplier portal"),
                    account.clone(),
                    web.clone(),
                    samples.website(Site::Supplier),
                ),
                other(
                    "Nordhafen Tickets".into(),
                    account,
                    web,
                    samples.website(Site::Tickets),
                ),
            ],
        ),
        (
            say("Notizen", "Notes"),
            vec![other(
                say("Rufbereitschaft", "On-call duty"),
                say("Notiz", "Note"),
                say("Notiz", "Note"),
                EntryTile::new(FpIcon::TypeNote),
            )],
        ),
    ]
}

/// The list of a window. `focused` is false while the keyboard is in the
/// entry beside it.
pub fn entries(samples: &Samples, scene: Scene, focused: bool, cx: &App) -> Div {
    let work = scene.is_work();
    let groups = if work {
        groups(samples, true)
    } else {
        private_groups(samples, scene)
    };
    let count = groups.iter().map(|(_, rows)| rows.len()).sum();
    let head = if work {
        ListHead::new("list-name", CUSTOMER)
            .count(count)
            .voice(legend(9, 1, cx))
    } else {
        // One vault needs no legend.
        ListHead::new("list-name", say("Alle Einträge", "All entries"))
            .count(count)
            .pick(all_kinds("pick-kind"))
    };
    list_of(samples, head, groups, focused)
}

/// The first row of a list with none selected. It has the ring while the
/// keyboard is in the list, as in the app.
#[derive(IntoElement)]
struct FirstRow(EntryRow, FocusHandle);

impl RenderOnce for FirstRow {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let has_keys = self.1.is_focused(window) && window.last_input_was_keyboard();
        self.0.ringed(has_keys)
    }
}

/// A list of `groups` under `head`. A group without a name has no head.
fn list_of(
    samples: &Samples,
    head: ListHead,
    groups: Vec<(SharedString, Vec<EntryRow>)>,
    focused: bool,
) -> Div {
    let count = groups.iter().map(|(_, rows)| rows.len()).sum();
    let mut rows = groups.iter().flat_map(|(_, rows)| rows);
    let none_selected = !rows.any(EntryRow::is_selected);
    let mut at = 0;
    let mut list = EntryList::new(
        "entries",
        say("Einträge", "Entries"),
        samples.focus[3].clone(),
    )
    .scroll(&samples.scroll[1]);
    for (name, rows) in groups {
        if !name.is_empty() {
            list = list.child(GroupHead::new(name));
        }
        for row in rows {
            let row = row.place(at, count).in_list(&samples.focus[3]);
            let row = if focused {
                row
            } else {
                row.list_focused(false)
            };
            let row = if none_selected && at == 0 {
                FirstRow(row, samples.focus[3].clone()).into_any_element()
            } else {
                row.into_any_element()
            };
            // Rows of two lines stand 2 apart.
            list = list.child(
                div()
                    .pb(u(
                        ferrispass::ui::ds::components::main_window::ENTRY_ROW_GAP,
                    ))
                    .child(row),
            );
            at += 1;
        }
    }
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(ListZone::new(search("search", &samples.search)).plus(plus("new-entry")))
        .child(head)
        .child(list)
}

fn all_kinds(id: &'static str) -> QuietVerb {
    QuietVerb::new(id, say("Alle Arten", "All kinds"))
        .opens(false)
        .on_click(|_, _, _| {})
}

// ------------------------------------------------------------- entry --

fn verbs(favorite: bool) -> Vec<AnyElement> {
    let star = if favorite {
        FpIcon::StarFill
    } else {
        FpIcon::Star
    };
    vec![
        QuietVerb::new("edit", say("Bearbeiten", "Edit"))
            .on_click(|_, _, _| {})
            .into_any_element(),
        Tool::new("favorite", star, say("Favorit", "Favorite"))
            .toggled(favorite)
            .on_click(|_, _, _| {})
            .into_any_element(),
        Tool::new(
            "more",
            FpIcon::More,
            say("Weitere Aktionen", "More actions"),
        )
        .expanded(false)
        .on_click(|_, _, _| {})
        .into_any_element(),
    ]
}

fn sap_title(id: &'static str, shape: EntryShape, cx: &App) -> EntryTitle {
    EntryTitle::new(id, shape, sid_tile("NHP", Role::Production), "NHP 100")
        .production(Role::Production.spoken())
        .place("Nordhafen AG")
        .who(
            team_mark(cx),
            say(
                "Sehen alle in Team Beratung",
                "Visible to all in Team Beratung",
            ),
        )
}

fn first_step(id: &'static str, shape: EntryShape) -> FirstStep {
    FirstStep::new(
        id,
        shape,
        say("Erst verbinden", "Connect first"),
        "Nordhafen GP",
        say("Nordhafen GP öffnen", "Open Nordhafen GP"),
    )
    .on_open(|_, _, _| {})
}

fn type_there() -> QuietVerb {
    QuietVerb::new("type-there", say("Dort eintippen", "Type in there")).on_click(|_, _, _| {})
}

fn first_with_verbs(id: &'static str, shape: EntryShape) -> FirstStep {
    first_step(id, shape).verb(type_there()).copy(
        Tool::new(
            "copy-first",
            FpIcon::Copy,
            say(
                "Passwort von Nordhafen GP kopieren",
                "Copy password of Nordhafen GP",
            ),
        )
        .on_click(|_, _, _| {}),
    )
}

fn type_in() -> QuietVerb {
    QuietVerb::new("type-in", say("Eintippen …", "Type in…"))
        .keys("shift-enter")
        .on_click(|_, _, _| {})
}

fn sign_in(id: &'static str, shape: EntryShape) -> MainAction {
    MainAction::new(id, shape, say("In NHP 100 anmelden", "Sign in to NHP 100"))
        .second(type_in())
        .on_click(|_, _, _| {})
}

fn user_line(id: &'static str, shape: EntryShape) -> FieldLine {
    FieldLine::text(id, shape, user(), "N.WEISS")
        .on_copy(say("Benutzer kopieren", "Copy user"), |_, _, _| {})
}

fn password_line(id: &'static str, shape: EntryShape) -> FieldLine {
    FieldLine::secret(id, shape, password())
        .on_copy(say("Passwort kopieren", "Copy password"), |_, _, _| {})
        .on_clear(say("Jetzt leeren", "Clear now"), |_, _, _| {})
        .on_reveal(say("Passwort zeigen", "Show password"), |_, _, _| {})
}

fn stops(names: &[&'static str], open: &'static str) -> Vec<SystemStop> {
    names
        .iter()
        .map(|name| {
            SystemStop::new(*name)
                .open(*name == open)
                .on_open(|_, _, _| {})
        })
        .collect()
}

fn system_line(id: &'static str, shape: EntryShape) -> SystemLine {
    let role = |role: Role, name| {
        SystemRole::new(role.word(), stops(&[name], "NHP 100")).production(role == Role::Production)
    };
    SystemLine::new(
        id,
        shape,
        say("Systemlinie", "System line"),
        [
            role(Role::Development, "NHD 100"),
            role(Role::Quality, "NHQ 100"),
            role(Role::Production, "NHP 100"),
        ],
    )
    .landscape("EWM")
}

fn sap_facts(id: &'static str, shape: EntryShape) -> Facts {
    Facts::new(
        id,
        shape,
        [
            Fact::identifier(say("Mandant", "SAP client"), "100"),
            Fact::identifier("Server", "nhp-ci.nordhafen.example"),
            Fact::identifier(say("Systemnummer", "System number"), "00"),
        ],
    )
}

/// Files as an entry shows them, one for each thing a row can say.
fn files(id: &'static str, shape: EntryShape) -> Facts {
    let save = |id: &'static str| {
        QuietVerb::new(id, say("Sichern unter …", "Save As…"))
            .size(VerbSize::Field)
            .on_click(|_, _, _| {})
    };
    let long = say(
        "Fotos und Rechnungen vom Fahrrad mit Gutachten der Werkstatt.pdf",
        "Photos and receipts of the bicycle with the report of the workshop.pdf",
    );
    let not_saved = say(
        "Nicht gesichert. Das ist ein Tresor.",
        "Not saved. That is a vault.",
    );
    let saving = say("Wird gesichert …", "Saving…");
    let saved = say("Gesichert", "Saved");
    Facts::new(
        id,
        shape,
        [
            Fact::file(say("Dateien", "Files"), long).verb(save("save-long")),
            Fact::file("", say("Liste.txt", "List.txt"))
                .aside(say("leer", "empty"))
                .verb(save("save-empty")),
            Fact::file("", "Police 2026.pdf")
                .verb(save("save-saving").always_short(saving).busy(true)),
            Fact::file("", "Police 2025.pdf")
                .done("saved", saved.clone(), saved)
                .verb(save("save-saved")),
            Fact::file("", "Police 2024.pdf")
                .under(StateLine::asks("not-saved", not_saved))
                .verb(save("save-refused")),
            Fact::more(
                QuietVerb::new("more-files", say("Noch 7 Dateien", "7 more files"))
                    .size(VerbSize::Field)
                    .on_click(|_, _, _| {}),
            ),
        ],
    )
}

fn changed(id: &'static str, shape: EntryShape) -> Facts {
    Facts::new(
        id,
        shape,
        [
            Fact::new(say("Geändert", "Changed"), say("2. Oktober", "October 2")).verb(
                QuietVerb::new("versions", say("4 frühere Versionen", "4 earlier versions"))
                    .short(say("4 frühere", "4 earlier"))
                    .leads_on()
                    .on_click(|_, _, _| {}),
            ),
        ],
    )
}

fn sap_entry(samples: &Samples, shape: EntryShape, cx: &App) -> EntryColumn {
    EntryColumn::new("entry", say("Eintrag", "Entry"), shape)
        .verbs(verbs(true))
        .scroll(&samples.scroll[2])
        .child(
            EntryTop::new(sap_title("title", shape, cx))
                .first(first_with_verbs("first", shape))
                .action(sign_in("sign-in", shape)),
        )
        .child(
            div()
                .pt(u(if shape.narrow() { 8. } else { 12. }))
                .child(user_line("user", shape))
                .child(password_line("password", shape))
                .child(system_line("systems", shape))
                .child(sap_facts("facts", shape))
                .child(NoteText::notes(
                    "notes",
                    shape,
                    say("Notizen", "Notes"),
                    &notes(),
                ))
                .child(changed("changed", shape)),
        )
}

fn only_mine() -> SharedString {
    say("Persönlich, nur für dich", "Personal, only for you")
}

fn wifi_name() -> SharedString {
    say("WLAN zu Hause", "Wi-Fi at home")
}

/// What an entry of a private person has under its title: the lines with its
/// values and then `rest`.
fn values(shape: EntryShape, lines: Vec<FieldLine>, rest: Vec<AnyElement>) -> Div {
    div()
        .pt(u(if shape.narrow() { 8. } else { 12. }))
        .children(lines)
        .children(rest)
}

/// A website of a private person's: where films are watched.
fn films_entry(samples: &Samples, shape: EntryShape, _: &App) -> EntryColumn {
    let title = EntryTitle::new("title", shape, samples.website(Site::Films), "Filmkiste")
        .what("Login")
        .place(say("Familie", "Family"))
        .who(VaultMark::own(), only_mine());
    let open = MainAction::new("open", shape, say("Website öffnen", "Open website"))
        .second(type_in())
        .on_click(|_, _, _| {});
    let lines = vec![
        FieldLine::text("user", shape, user(), "nora.weiss@hausboot.example")
            .on_copy(say("Benutzer kopieren", "Copy user"), |_, _, _| {}),
        password_line("password", shape),
        code_line("code", shape, 18),
        FieldLine::text("website", shape, "Website", "filmkiste.example")
            .on_copy(say("Website kopieren", "Copy website"), |_, _, _| {}),
    ];
    let notes = NoteText::notes(
        "notes",
        shape,
        say("Notizen", "Notes"),
        &say(
            "Das Profil der Kinder hat eine eigene PIN, sie steht auf dem Zettel am Kühlschrank.",
            "The children's profile has a PIN of its own. It is on the slip on the fridge.",
        ),
    );
    EntryColumn::new("entry", say("Eintrag", "Entry"), shape)
        .verbs(verbs(true))
        .scroll(&samples.scroll[2])
        .child(EntryTop::new(title).action(open))
        .child(values(
            shape,
            lines,
            vec![
                notes.into_any_element(),
                changed("changed", shape).into_any_element(),
            ],
        ))
}

/// An entry whose kind is not certain, so that nothing says a kind.
fn wifi_entry(samples: &Samples, shape: EntryShape, _: &App) -> EntryColumn {
    let title = EntryTitle::new(
        "title",
        shape,
        EntryTile::new(FpIcon::TypeWifi),
        wifi_name(),
    )
    .who(VaultMark::own(), only_mine());
    let copy = MainAction::new("copy", shape, say("Passwort kopieren", "Copy password"))
        .second(type_in())
        .on_click(|_, _, _| {});
    let lines = vec![
        FieldLine::text(
            "network",
            shape,
            ferrispass::tr!("editor.label.network"),
            "Hausboot-5G",
        )
        .on_copy(say("Netzwerk kopieren", "Copy network"), |_, _, _| {}),
        password_line("password", shape),
    ];
    let notes = NoteText::notes(
        "notes",
        shape,
        say("Notizen", "Notes"),
        &say(
            "Der Router steht im Flur hinter der Garderobe.",
            "The router is in the hall, behind the coats.",
        ),
    );
    EntryColumn::new("entry", say("Eintrag", "Entry"), shape)
        .verbs(verbs(true))
        .scroll(&samples.scroll[2])
        .child(EntryTop::new(title).action(copy))
        .child(values(
            shape,
            lines,
            vec![
                notes.into_any_element(),
                changed("changed", shape).into_any_element(),
            ],
        ))
}

// ------------------------------------------------------------- parts --

/// Parts on the surface they lie on, `width` pixels wide.
fn on(surface: Hsla, width: f32, padding: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .p(px(padding))
        .rounded(px(dimension::RADIUS_LG))
        .bg(surface)
}

/// A part under its caption, on paper.
fn part(name: &'static str, part: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(u(dimension::SPACE_4))
        .pb(u(dimension::SPACE_12))
        .child(caption(name))
        .child(part)
}

/// The same on the ground, where a caption needs the ground's text color.
fn ground_part(name: &'static str, part: impl IntoElement, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .pb(u(dimension::SPACE_8))
        .child(
            div()
                .px(u(10.))
                .text_style(TextStyle::Caption)
                .text_color(cx.ds().colors.ground_text_secondary.hsla)
                .child(name),
        )
        .child(part)
}

/// Lines of the sidebar under their captions, as wide as they are there.
pub fn on_the_ground<const N: usize>(
    lines: [(&'static str, impl IntoElement); N],
    cx: &App,
) -> Div {
    on(cx.ds().colors.ground_bg.hsla, 224., 8.)
        .children(lines.map(|(name, line)| ground_part(name, line, cx)))
}

/// Every part in every state.
pub fn parts(samples: &Samples, cx: &App) -> Div {
    let wide = EntryShape::default();
    let narrow = EntryShape::of(EntryStep::Narrow);
    let stacked = EntryShape::of(EntryStep::Stacked);
    let entry = cx.ds().colors.bg_entry.hsla;
    let across = || {
        div()
            .flex()
            .flex_wrap()
            .items_start()
            .gap(u(dimension::SPACE_24))
    };
    div()
        .flex()
        .flex_col()
        .gap(u(dimension::SPACE_24))
        .child(
            across()
                .child(list_parts(samples, cx))
                .child(row_parts(samples, cx))
                .child(place_parts(cx))
                .child(sheet_parts(cx)),
        )
        .child(
            across()
                .child(
                    on(entry, 644., 32.)
                        .id("head")
                        .children(head_parts(wide, samples, cx)),
                )
                .child(
                    on(entry, 644., 32.)
                        .id("values")
                        .children(value_parts(wide)),
                ),
        )
        .child(
            across()
                .child(
                    on(entry, 360., 20.)
                        .id("head-narrow")
                        .children(head_parts(narrow, samples, cx)),
                )
                .child(
                    on(entry, 360., 20.)
                        .id("values-narrow")
                        .children(value_parts(narrow)),
                )
                .child(
                    on(entry, 340., 20.)
                        .id("values-stacked")
                        .children(value_parts(stacked)),
                ),
        )
}

/// The sheet on its ground, as small windows with nothing in them.
fn sheet_parts(cx: &App) -> Div {
    let secondary = cx.ds().colors.text_secondary.hsla;
    let word = |words: &'static str| {
        div()
            .p(px(dimension::SPACE_16))
            .text_style(TextStyle::Caption)
            .text_color(secondary)
            .child(words)
    };
    let cell = |name: &'static str, ground: WindowGround| {
        part(name, div().w_full().h(px(120.)).child(ground))
    };
    let list = || word("list");
    div()
        .flex_none()
        .w(px(400.))
        .child(cell(
            "the sheet in two tones, beside the sidebar",
            WindowGround::new(word("entry"))
                .list(px(90.), list())
                .sidebar(px(dimension::WIDTH_SIDEBAR), div()),
        ))
        .child(cell(
            "the sidebar hidden",
            WindowGround::new(word("entry")).list(px(140.), list()),
        ))
        .child(cell("one tone", WindowGround::new(word("entry"))))
        .child(part(
            "a notice under the sheet",
            div().w_full().h(px(220.)).child(
                WindowGround::new(word("entry"))
                    .list(px(140.), list())
                    .below(Some(slip("notice-ground", LiesOn::Ground))),
            ),
        ))
        .child(part(
            "and on the lock screen",
            slip("notice-paper", LiesOn::Paper),
        ))
}

fn slip(id: &'static str, on: LiesOn) -> Slip {
    let text = say(
        "Die neue Kopie von „Haushalt“ ließ sich nicht löschen. Sie liegt in iCloud Drive im \
         Ordner „FerrisPass“ und wird nicht abgeglichen.",
        "The new copy of “Household” could not be deleted. It is in the folder “FerrisPass” in \
         iCloud Drive and does not sync.",
    );
    let close = say("Hinweis schließen", "Close notice");
    let shows = say("Im Finder zeigen", "Show in Finder");
    Slip::new(
        id,
        on,
        say("Hinweis", "Notice"),
        text,
        Tool::new((id, 0_usize), FpIcon::Close, close).on_click(|_, _, _| {}),
    )
    .verb(Some(
        QuietVerb::new((id, 1_usize), shows).on_click(|_, _, _| {}),
    ))
    .count(Some(say("1 weiterer", "1 more")))
}

fn place_parts(cx: &App) -> Div {
    let star = |id: &'static str| {
        PlaceRow::new(id, say("Favoriten", "Favorites"))
            .glyph(FpIcon::Star)
            .on_open(|_, _, _| {})
    };
    let folder = |id: &'static str, name: SharedString| {
        PlaceRow::new(id, name)
            .glyph(FpIcon::Folder)
            .on_open(|_, _, _| {})
    };
    let sync = |id: &'static str, state: SyncState, words: SharedString| {
        SyncLine::new(id, state, words).on_click(|_, _, _| {})
    };
    let foot = |id: &'static str, line: SyncLine| {
        div()
            .flex()
            .items_center()
            .gap(u(dimension::SPACE_2))
            .child(line)
            .child(lock(id, cx).on(Underlay::Ground))
    };
    let places = [
        ("at rest", star("p1")),
        ("under the pointer", star("p2").held(true)),
        ("current", star("p3").current(true)),
        ("keyboard focus", star("p4").ringed(true)),
        (
            "current, keyboard focus",
            star("p5").current(true).ringed(true),
        ),
        ("something dragged over it", star("p6").dropping(true)),
        (
            "current vault of a team",
            PlaceRow::new("p7", team())
                .vault(team_mark(cx))
                .current(true),
        ),
        (
            "one's own vault",
            PlaceRow::new("p8", personal()).vault(VaultMark::own()),
        ),
        (
            "the vault that is shown",
            PlaceRow::new("p8b", personal())
                .vault(VaultMark::own())
                .shown(say("angezeigt", "shown"))
                .chooses(say(
                    "öffnet die Liste der Tresore",
                    "opens the list of vaults",
                )),
        ),
        (
            "any other vault, locked",
            PlaceRow::new("p9", "Team Hafen")
                .vault(VaultMark::other())
                .sign(shut_chest(cx), say("gesperrt", "locked")),
        ),
        (
            "a vault that needs somebody",
            PlaceRow::new("p10", team())
                .vault(team_mark(cx))
                .attention(say("Anmeldung nötig", "Sign-in needed")),
        ),
        (
            "words and a count",
            PlaceRow::new("p11", say("Sicherheit", "Security"))
                .glyph(FpIcon::Security)
                .words(say("3 Hinweise", "3 notices")),
        ),
        (
            "a long name",
            PlaceRow::new("p12", "Musterhandel Verwaltungsgesellschaft mbH").count(12),
        ),
        (
            "unfolded",
            folder("p13", say("Kunden", "Customers"))
                .depth(1)
                .unfolded(true, |_, _, _| {}),
        ),
        ("one deeper", folder("p14", "Nordhafen".into()).depth(2)),
        (
            "folded",
            folder("p15", say("Intern", "Internal"))
                .depth(1)
                .unfolded(false, |_, _, _| {}),
        ),
    ];
    let lines = [
        (
            "up to date, and the lock",
            foot(
                "l1",
                sync(
                    "s1",
                    SyncState::UpToDate,
                    say("Aktuell, 10:42", "Up to date, 10:42"),
                ),
            ),
        ),
        (
            "at work",
            foot(
                "l5",
                sync(
                    "s5",
                    SyncState::Running,
                    say("Abgleich läuft …", "Syncing…"),
                ),
            ),
        ),
        (
            "waits for the next save",
            foot(
                "l7",
                sync(
                    "s7",
                    SyncState::Waiting,
                    say("Abgleich beim Sichern", "Syncs with the next save"),
                ),
            ),
        ),
        (
            "offline",
            foot(
                "l2",
                sync("s2", SyncState::Offline, say("Offline", "Offline")),
            ),
        ),
        (
            "sign-in needed, open",
            foot(
                "l3",
                sync(
                    "s3",
                    SyncState::SignInNeeded,
                    say("Anmeldung nötig", "Sign-in needed"),
                )
                .open(true),
            ),
        ),
        (
            "somebody has to choose",
            foot(
                "l6",
                sync(
                    "s6",
                    SyncState::DecisionNeeded,
                    say("Entscheidung nötig", "Decision needed"),
                ),
            ),
        ),
        (
            "not saved",
            foot(
                "l4",
                sync(
                    "s4",
                    SyncState::NotSaved,
                    say("Nicht gesichert", "Not saved"),
                ),
            ),
        ),
    ];
    on(cx.ds().colors.ground_bg.hsla, 224., 8.)
        .children(places.map(|(name, row)| ground_part(name, row, cx)))
        .children(lines.map(|(name, line)| ground_part(name, line, cx)))
}

fn news() -> Voice {
    Voice::News(
        say("3 neu seit 9:10", "3 new since 9:10"),
        Some(Box::new(
            QuietVerb::new("show-new", say("Zeigen", "Show")).on_click(|_, _, _| {}),
        )),
    )
}

/// What VoiceOver reads out when a password was copied.
fn copied_says() -> SharedString {
    say(
        "Passwort kopiert, noch 10 Sekunden in der Zwischenablage",
        "Password copied, on the clipboard for 10 seconds",
    )
}

fn copy_runs() -> Voice {
    Voice::Copied {
        words: [
            say("Passwort kopiert, noch 7 s", "Password copied, 7 s left"),
            say("Kopiert, noch 7 s", "Copied, 7 s left"),
        ],
        says: copied_says(),
        clear: Box::new(
            QuietVerb::new("clear-copy", say("Jetzt leeren", "Clear now")).on_click(|_, _, _| {}),
        ),
    }
}

/// Kinds with their counts, the first one chosen or the one at `chosen`.
fn kinds<const N: usize>(
    id: &'static str,
    kinds: [(SharedString, usize); N],
    chosen: usize,
) -> ListHead {
    let words = kinds.into_iter().enumerate().map(|(at, (word, count))| {
        KindWord::new((id, at), word, count)
            .chosen(at == chosen)
            .on_click(|_, _, _| {})
    });
    let all = QuietVerb::new(
        SharedString::from(format!("{id}-all")),
        say("Weitere", "More"),
    )
    .opens(false)
    .on_click(|_, _, _| {});
    ListHead::kinds(id, words, all).voice(Voice::Words(say(
        "In allen offenen Tresoren",
        "In all open vaults",
    )))
}

/// Every kind an entry can have, as a search in a large vault finds them.
fn every_kind() -> [(SharedString, usize); 6] {
    [
        (say("Alle", "All"), 214),
        ("SAP".into(), 96),
        (say("Fernzugang", "Remote access"), 12),
        ("Web".into(), 71),
        ("Server".into(), 23),
        (say("Notizen", "Notes"), 12),
    ]
}

fn list_parts(samples: &Samples, cx: &App) -> Div {
    let all = |id: &'static str| {
        ListHead::new(id, say("Alle Einträge", "All entries"))
            .count(214)
            .pick(all_kinds("pick-kind"))
    };
    let running = ThreadState::Running {
        share: 0.7,
        seconds: 7,
    };
    let found = [
        (say("Alle", "All"), 5),
        ("SAP".into(), 3),
        ("Web".into(), 1),
        ("Server".into(), 1),
    ];
    let sticky = div()
        .relative()
        .h(u(60.))
        .overflow_hidden()
        .px(px(dimension::SPACE_8))
        .child(system("sticky", "MWD", Role::Development))
        .child(GroupHead::new("Musterwerk GmbH").sticks());
    on(cx.ds().colors.bg_window.hsla, 320., 0.)
        .py(px(dimension::SPACE_16))
        .child(part(
            "title zone, the copy thread",
            ListZone::new(search("search-1", &samples.search))
                .plus(plus("plus-1"))
                .thread(WindowThread::new("thread-1", running).on_clear(|_, _, _| {})),
        ))
        .child(part(
            "searched, the thread cleared",
            ListZone::new(search("search-2", &samples.searched))
                .plus(plus("plus-2"))
                .thread(WindowThread::new("thread-2", ThreadState::Cleared)),
        ))
        .child(part(
            "head, what the marks mean",
            all("head-1").voice(legend(187, 27, cx)),
        ))
        .child(part("head, what is new", all("head-2").voice(news())))
        .child(part(
            "head, a copy counts down",
            all("head-3").voice(copy_runs()),
        ))
        .child(part("head, the kinds found", kinds("head-4", found, 0)))
        .child(part(
            "head, more kinds than there is room for",
            kinds("head-5", every_kind(), 0),
        ))
        .child(part(
            "head, the last kind chosen",
            kinds("head-6", every_kind(), 5),
        ))
        .child(part(
            "head of a group",
            div()
                .px(px(dimension::SPACE_8))
                .child(GroupHead::new("S/4HANA")),
        ))
        .child(part(
            "over compact rows",
            div()
                .px(px(dimension::SPACE_8))
                .child(GroupHead::new("S/4HANA").compact(true)),
        ))
        .child(part("sticking", sticky))
}

fn row_parts(samples: &Samples, cx: &App) -> Div {
    let quality = |id: &'static str| system(id, "NHQ", Role::Quality);
    let account = SharedString::from("n.weiss@nordhafen.example");
    let rows = [
        ("at rest", quality("r1")),
        ("under the pointer", quality("r2").held(true)),
        ("selected", quality("r3").selected(true)),
        (
            "selected with the arrow keys",
            quality("r4").selected(true).ringed(true),
        ),
        (
            "selected, the keyboard elsewhere",
            system("r5", "NHP", Role::Production)
                .selected(true)
                .list_focused(false),
        ),
        (
            "changed by somebody else",
            quality("r6").word(RowWord::News(say("geändert", "changed"))),
        ),
        (
            "expires soon",
            system("r7", "NHP", Role::Production).word(RowWord::Due(say("läuft ab", "expires"))),
        ),
        (
            "in another vault",
            system("r8", "NHD", Role::Development)
                .word(RowWord::Vault(VaultMark::own(), personal())),
        ),
        (
            "a found word",
            system("r9", "MWP", Role::Production)
                .second("Notiz: Kopie von MWP")
                .marked(Some(17..20)),
        ),
        (
            "a website with its icon, a long name",
            other(
                "Ersatzteil- und Lieferantenportal Nord Bremerhaven".into(),
                "nathalie.weissenberger-extern@nordhafen.example".into(),
                SharedString::from("Login"),
                samples.website(Site::Supplier),
            ),
        ),
        (
            "a website without one",
            other(
                "Nordhafen Wiki".into(),
                account,
                SharedString::from("Login"),
                EntryTile::website(None, TileLetter::of("Nordhafen Wiki")),
            ),
        ),
        ("compact", quality("r10").compact(true)),
        (
            "compact, selected",
            system("r11", "NHP", Role::Production)
                .selected(true)
                .compact(true),
        ),
    ];
    on(cx.ds().colors.bg_window.hsla, 320., 8.).children(rows.map(|(name, row)| part(name, row)))
}

fn head_parts(shape: EntryShape, samples: &Samples, cx: &App) -> Vec<Div> {
    let needs = |id: &'static str, words| StateLine::needs(id, words);
    let missing = say(
        "Zum Anmelden fehlt noch die Systemnummer.",
        "Signing in still needs the system number.",
    );
    let handed = say(
        "An SAP GUI übergeben, 10:44. Startdatei wird in 30 s gelöscht.",
        "Handed to SAP GUI, 10:44. Launch file is deleted in 30 s.",
    );
    let question = say(
        "Du meldest dich in einem Produktivsystem an: NHP, Mandant 100.",
        "You are signing in to a production system: NHP, client 100.",
    );
    let no_gui = say(
        "SAP GUI ist auf diesem Mac nicht installiert.",
        "SAP GUI is not installed on this Mac.",
    );
    let change = || {
        QuietVerb::new("change-password", say("Passwort ändern", "Change password"))
            .on_click(|_, _, _| {})
    };
    vec![
        part("title", sap_title("t1", shape, cx)),
        part(
            "a long title",
            EntryTitle::new(
                "t2",
                shape,
                sid_tile("NHP", Role::Production),
                "NHP 100 Produktivsystem Lagerverwaltung Bremerhaven",
            )
            .production(Role::Production.spoken())
            .place("Nordhafen AG")
            .who(team_mark(cx), team()),
        ),
        part(
            "a website, one's own",
            EntryTitle::new(
                "t3",
                shape,
                samples.website(Site::Supplier),
                say("Lieferantenportal", "Supplier portal"),
            )
            .what("Login")
            .place("Nordhafen AG")
            .who(
                VaultMark::own(),
                say("Persönlich, nur für dich", "Personal, only for you"),
            ),
        ),
        part(
            "a kind with its glyph",
            EntryTitle::new(
                "t4",
                shape,
                EntryTile::new(FpIcon::TypeRemote),
                "Nordhafen GP",
            )
            .what(say("Fernzugang", "Remote access"))
            .place("Nordhafen AG"),
        ),
        part(
            "notices",
            div()
                .flex()
                .flex_col()
                .child(
                    Notice::new(
                        "n1",
                        shape,
                        NoticeTone::Attention,
                        FpIcon::Clock,
                        say("Passwort läuft in 8 Tagen ab", "Password expires in 8 days"),
                    )
                    .verb(change()),
                )
                .child(
                    Notice::new(
                        "n2",
                        shape,
                        NoticeTone::News,
                        FpIcon::Cloud,
                        say(
                            "Neues Passwort, übernommen um 10:41",
                            "New password, taken over at 10:41",
                        ),
                    )
                    .verb(
                        QuietVerb::new(
                            "see-previous",
                            say("Voriges ansehen", "See the previous one"),
                        )
                        .on_click(|_, _, _| {}),
                    ),
                )
                .child(Notice::new(
                    "n3",
                    shape,
                    NoticeTone::Danger,
                    FpIcon::StatusDanger,
                    say(
                        "Nicht gesichert. FerrisPass versucht es weiter, solange es offen ist.",
                        "Not saved. FerrisPass keeps trying while it is open.",
                    ),
                )),
        ),
        part("first step", first_with_verbs("f1", shape)),
        part(
            "first step, done",
            first_step("f2", shape).said(say("Eingetippt, 10:43", "Typed in, 10:43")),
        ),
        part("main action", sign_in("a1", shape)),
        part(
            "handed over",
            sign_in("a2", shape).state(StateLine::told("a2-line", handed)),
        ),
        part(
            "the question before production",
            MainAction::new(
                "a3",
                shape,
                say("Trotzdem in NHP 100 anmelden", "Sign in to NHP 100 anyway"),
            )
            .second(
                QuietVerb::new("cancel-question", say("Abbrechen", "Cancel"))
                    .keys("escape")
                    .on_click(|_, _, _| {}),
            )
            .state(StateLine::confirms(
                "a3-line",
                say("Produktion:", "Production:"),
                say(
                    "noch einmal \u{23ce} zum Anmelden",
                    "press \u{23ce} again to sign in",
                ),
                say("NHP 100 als N.WEISS", "NHP 100 as N.WEISS"),
                question,
            ))
            .on_click(|_, _, _| {}),
        ),
        part(
            "incomplete",
            sign_in("a4", shape)
                .calm(true)
                .second(
                    QuietVerb::new("complete", say("Ergänzen", "Add it"))
                        .keys("cmd-e")
                        .on_click(|_, _, _| {}),
                )
                .state(needs("a4-line", missing)),
        ),
        part(
            "SAP GUI missing",
            sign_in("a5", shape)
                .calm(true)
                .state(needs("a5-line", no_gui)),
        ),
    ]
}

/// A code with `left` seconds of 30 to go.
fn code_line(id: &'static str, shape: EntryShape, left: u64) -> FieldLine {
    FieldLine::code(
        id,
        shape,
        say("Einmalcode", "One-time code"),
        Duration::from_secs(left),
        Duration::from_secs(30),
    )
    .on_copy(
        say("Einmalcode kopieren", "Copy one-time code"),
        |_, _, _| {},
    )
}

fn value_parts(shape: EntryShape) -> Vec<Div> {
    let copied = |id: &'static str| {
        password_line(id, shape).copied(
            say("Kopiert, noch 7 s", "Copied, 7 s left"),
            say("noch 7 s", "7 s left"),
            copied_says(),
        )
    };
    let long = "nhp-ascs-lb.prod.rechenzentrum-nord.nordhafen.example";
    let role =
        |word: SharedString, names: &[&'static str]| SystemRole::new(word, stops(names, "NHP 100"));
    vec![
        part("value", user_line("v1", shape)),
        part("under the pointer", user_line("v2", shape).held(true)),
        part("keyboard focus", user_line("v3", shape).ringed(true)),
        part("a secret, hidden", password_line("v4", shape)),
        part(
            "a secret, shown",
            password_line("v5", shape).revealed(Zeroizing::new(SECRET.to_string())),
        ),
        part("the moment of the copy", copied("v6").flash(true)),
        part("copied, with the time left", copied("v7")),
        part(
            "copied, in an entry of 600",
            password_line(
                "v8",
                if shape.narrow() {
                    shape
                } else {
                    EntryShape::of(EntryStep::NoCopiedDots)
                },
            )
            .copied(
                say("Kopiert, noch 7 s", "Copied, 7 s left"),
                say("noch 7 s", "7 s left"),
                copied_says(),
            ),
        ),
        part(
            "cleared",
            password_line("v9", shape).cleared(say("Zwischenablage geleert", "Clipboard cleared")),
        ),
        part("a one-time code", code_line("v10", shape, 18)),
        part("its last seconds", code_line("v11", shape, 4)),
        part(
            "an identifier, cut in the middle",
            FieldLine::identifier(
                "v12",
                shape,
                "Server",
                "nhp-ascs-lb.prod.rechenzentrum-nord.service.nordhafen.example",
            )
            .on_copy(say("Server kopieren", "Copy server"), |_, _, _| {}),
        ),
        part(
            "a website, cut in the middle",
            FieldLine::text(
                "v12-website",
                shape,
                say("Website", "Website"),
                "https://service.nordhafen.example/portal/lieferanten/anmeldung?mandant=100",
            )
            .on_copy(say("Website kopieren", "Copy website"), |_, _, _| {}),
        ),
        part("system line", system_line("v13", shape)),
        part(
            "five roles, a gap, two clients",
            SystemLine::new(
                "v14",
                shape,
                say("Systemlinie", "System line"),
                [
                    role(say("Sandbox", "Sandbox"), &["NHS 100"]),
                    role(Role::Development.word(), &["NHD 100", "NHD 200"]),
                    SystemRole::gap(Role::Quality.word(), say("fehlt", "missing")),
                    role(say("Vorproduktion", "Pre-production"), &["NHV 100"]),
                    role(Role::Production.word(), &["NHP 100", "NHP 000"]).production(true),
                ],
            )
            .landscape("EWM"),
        ),
        part(
            "where a remote access leads to",
            SystemLine::new(
                "v15",
                shape,
                say("Führt zu", "Leads to"),
                [
                    role(Role::Development.word(), &["NHD 100", "N4D 100"]),
                    role(Role::Quality.word(), &["NHQ 100", "N4Q 100"]),
                    role(Role::Production.word(), &["NHV 100", "N4P 100"]).production(true),
                ],
            ),
        ),
        part("facts", sap_facts("v16", shape)),
        part(
            "a long host",
            Facts::new("v17", shape, [Fact::identifier("Server", long)]),
        ),
        part("files", files("v21", shape)),
        part(
            "notes",
            NoteText::notes("v18", shape, say("Notizen", "Notes"), &notes()),
        ),
        part(
            "a secure note",
            NoteText::secure("v19", shape, &secure_note()),
        ),
        part("last row", changed("v20", shape)),
    ]
}

fn secure_note() -> SharedString {
    say(
        "Basis und Datenbank: 030 23125 014, rund um die Uhr. Nenn zuerst das System und den Mandanten, dann die Uhrzeit des ersten Fehlers.\n\nVor einem Neustart immer die Leitstelle fragen. Sie weiß, ob gerade ein Schiff gelöscht wird.",
        "Basis and database: 030 23125 014, around the clock. First give the system and the client, then the time of the first error.\n\nAlways ask the control room before a restart. They know whether a ship is being unloaded.",
    )
}
