//! The editor of an entry in every state, each as a whole window.
//!
//! The first windows are those of a private person: an account at the city's
//! utility, the Wi-Fi at Grandma's, a card, a note. The ones of somebody who
//! works with systems come after them.
//!
//! The words come from the text keys. What somebody typed, such as the name of
//! an entry, is made up and stands here in German and in English, [`Fields`].

use ferrispass::ui::ds::components::main_window::{
    AddLine, EditBar, EditField, EditLine, EditNote, EditSays, EditTitle, HiddenField, KindChoice,
    KindWords, KindsOpen, OtherVersion, PasswordField, PlaceChoice, PlaceList, PlaceWord,
    RemovedField, RuleKind, RuleList, SaveButton, SaysRoom, SelectField,
};
use ferrispass::ui::widgets::secret_input::SecretInput;
use ferrispass::{tp, tr};
use gpui_component::input::TextareaState;

use super::*;

/// The mail address of the private person.
const MAIL: &str = "nele.weiss@post.example";

/// Passwords that open nothing, one for each kind of rule.
const MIXED: &str = "vT4-hq9_Rw7mLc2+Zx8d";
const DIGITS: &str = "471902";
const SAP_GUI: &str = "Kw7-Tq2_hR9mZx4+";
/// Somebody typed this one, with a character a launch file cannot carry.
const HARBOR: &str = "Hafen&Kran-2027";

fn of_words() -> SharedString {
    say("Tulpe-Regal-Mond-Boot-Igel", "tulip-shelf-moon-boat-owl")
}

// ------------------------------------------------------------ fields --

type Words = fn() -> SharedString;

fn nothing() -> SharedString {
    SharedString::default()
}

fn silent(_: bool) -> SharedString {
    SharedString::default()
}

fn mail() -> SharedString {
    MAIL.into()
}

/// What a field says while it is empty, which in a narrow entry may be less.
type WhileEmpty = fn(bool) -> SharedString;

/// The fields of one line: the key of each, what is in it, and what it says
/// while it is empty.
const LINES: &[(&str, Words, WhileEmpty)] = &[
    ("password", nothing, |narrow| {
        PasswordField::empty_words(shape_of(narrow))
    }),
    ("mail", mail, silent),
    ("folders", nothing, |_| tr!("main.edit.search_folders")),
    ("folders-test", || "test".into(), silent),
    // The utility of the city.
    ("city-name", || "Stadtwerke".into(), silent),
    (
        "city-site",
        || "kundenportal.stadtwerke.example".into(),
        silent,
    ),
    ("city-code", nothing, |narrow| {
        if narrow {
            tr!("main.edit.key_empty_short")
        } else {
            tr!("main.edit.key_empty")
        }
    }),
    ("city-wrong-code", || "418 203".into(), silent),
    (
        "city-until",
        || say("31. März 2027", "March 31, 2027"),
        silent,
    ),
    (
        "city-tags",
        || say("Haushalt, Vertrag", "Household, contract"),
        silent,
    ),
    (
        "city-field",
        || say("Kundennummer", "Customer number"),
        silent,
    ),
    ("city-value", || "40 2231 78".into(), silent),
    // A new login.
    ("new-name", nothing, |_| tr!("main.edit.name")),
    ("new-site", nothing, |_| tr!("main.edit.website_empty")),
    ("new-user", nothing, |_| tr!("main.edit.user_empty")),
    ("club-name", || "Buchclub".into(), silent),
    ("club-site", || "www.buchclub.example".into(), silent),
    // The other kinds of a private person.
    (
        "note-name",
        || say("Impfpässe der Kinder", "Vaccination cards"),
        silent,
    ),
    (
        "wifi-name",
        || say("WLAN bei Oma", "Wi-Fi at Grandma's"),
        silent,
    ),
    ("wifi-network", || "Gartenweg-7".into(), silent),
    ("wifi-password", || "apfel-7-kuchen-22".into(), silent),
    ("card-name", || say("Kreditkarte", "Credit card"), silent),
    ("card-until", || "11/29".into(), silent),
    ("card-owner", || "Nele Weiss".into(), silent),
    ("card-no-code", nothing, silent),
    ("library-name", library, silent),
    ("library-until", || "08/28".into(), silent),
    ("hut-name", holiday, silent),
    ("hut-network", nothing, |_| tr!("main.edit.network_empty")),
    ("hut-user", || "gast".into(), silent),
    // Systems.
    ("mep-name", nothing, |_| "MEP 200".into()),
    ("mep-sid", || "MEP".into(), silent),
    ("mep-client", || "200".into(), silent),
    ("mep-number", nothing, silent),
    ("mep-server", nothing, |_| tr!("entry.sap.server_empty")),
    ("vpn-name", || "Musterwerk VPN".into(), silent),
    ("vpn-portal", || "vpn.musterwerk.example".into(), silent),
    ("vpn-user", || "n.weiss".into(), silent),
    ("db-name", || "mw-db02".into(), silent),
    ("db-address", || "mw-db02.musterwerk.example".into(), silent),
    ("db-port", || "22".into(), silent),
    ("db-user", || "nweiss".into(), silent),
    ("sap-user", || "N.WEISS".into(), silent),
    ("nhp-name", || "NHP 100".into(), silent),
    ("nhp-name-200", || "NHP 200".into(), silent),
    ("nhp-sid", || "NHP".into(), silent),
    ("nhp-client", || "100".into(), silent),
    ("nhp-client-200", || "200".into(), silent),
    ("nhp-number", || "00".into(), silent),
    ("nhp-port", || "3201".into(), silent),
    ("nhp-wrong", || "0".into(), silent),
    ("nhp-server", || "nhp-ci.nordhafen.example".into(), silent),
    ("nhp-password", || HARBOR.into(), silent),
    ("service-name", service_name, silent),
    ("service-site", || "service.brenner.example".into(), silent),
    ("service-user", || "n.weiss@beratung.example".into(), silent),
    // What hardly fits.
    ("long-name", || super::hard_cases::LONG.into(), silent),
    ("long-host", || super::hard_cases::HOST.into(), silent),
];

/// The fields of several lines, with how many each has at least.
const AREAS: &[(&str, Words, usize)] = &[
    ("empty", nothing, 2),
    ("city", city_note, 2),
    ("city-more", city_note_and_more, 2),
    ("note", papers, 9),
    (
        "hut",
        || {
            say(
                "Der Router steht im Schrank neben der Treppe.",
                "The router is in the cupboard next to the stairs.",
            )
        },
        2,
    ),
    ("nhp", notes, 2),
    (
        "service",
        || {
            say(
                "Neue Projekte schaltet das Projektbüro von Brenner Antriebe frei.",
                "The project office of Brenner Antriebe grants access to new projects.",
            )
        },
        2,
    ),
];

fn holiday() -> SharedString {
    say("Ferienhaus", "Holiday house")
}

fn library() -> SharedString {
    say("Bibliotheksausweis", "Library card")
}

fn service_name() -> SharedString {
    say("Brenner Serviceportal", "Brenner service portal")
}

fn city_note() -> SharedString {
    say(
        "Zählerstand immer im Dezember melden. Kundennummer steht oben rechts auf der Rechnung.",
        "Report the meter reading every December. The customer number is on the invoice, top right.",
    )
}

fn city_note_and_more() -> SharedString {
    let more = say(
        "Abschlag seit Januar 84 Euro.",
        "Monthly payment since January: 84 euros.",
    );
    format!("{} {more}", city_note()).into()
}

fn papers() -> SharedString {
    say(
        "Die gelben Hefte liegen im Flur, oberste Schublade, hinten links.\n\nNächste Impfung: Mia im März, Jonas erst wieder 2029.",
        "The yellow booklets are in the hall, top drawer, back left.\n\nNext vaccination: Mia in March, Jonas not before 2029.",
    )
}

fn shape_of(narrow: bool) -> EntryShape {
    if narrow {
        EntryShape::of(EntryStep::Narrow)
    } else {
        EntryShape::default()
    }
}

/// The inputs of the editor, each with what somebody typed in it.
pub struct Fields {
    narrow: bool,
    lines: Vec<Entity<InputState>>,
    areas: Vec<Entity<TextareaState>>,
}

impl Fields {
    pub fn new(narrow: bool, window: &mut Window, cx: &mut App) -> Self {
        let fields = Self {
            narrow,
            lines: LINES
                .iter()
                .map(|_| cx.new(|cx| InputState::new(window, cx)))
                .collect(),
            areas: AREAS
                .iter()
                .map(|(_, _, rows)| {
                    cx.new(|cx| TextareaState::new(window, cx).auto_grow(*rows, 30))
                })
                .collect(),
        };
        fields.follow_language(window, cx);
        fields
    }

    pub fn follow_language(&self, window: &mut Window, cx: &mut App) {
        for ((_, text, empty), state) in LINES.iter().zip(&self.lines) {
            state.update(cx, |state, cx| {
                state.set_value(text(), window, cx);
                state.set_placeholder(empty(self.narrow), window, cx);
            });
        }
        for ((_, text, _), state) in AREAS.iter().zip(&self.areas) {
            state.update(cx, |state, cx| state.set_value(text(), window, cx));
        }
    }

    pub fn line(&self, key: &str) -> &Entity<InputState> {
        let at = LINES.iter().position(|(known, ..)| *known == key);
        &self.lines[at.unwrap_or_else(|| panic!("no field {key}"))]
    }

    pub fn area(&self, key: &str) -> &Entity<TextareaState> {
        let at = AREAS.iter().position(|(known, ..)| *known == key);
        &self.areas[at.unwrap_or_else(|| panic!("no area {key}"))]
    }
}

// ------------------------------------------------------------ states --

/// What somebody is in the middle of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    Read,
    New,
    NewPlain,
    NewFilled,
    NewMore,
    NewNote,
    NewWifi,
    NewCard,
    Edit,
    EditHidden,
    EditRule,
    EditRuleWords,
    EditRuleDigits,
    EditCode,
    EditMore,
    EditCard,
    EditRemoved,
    EditWrong,
    EditKind,
    EditKindChanged,
    EditFolder,
    EditOld,
    EditLeave,
    EditFailed,
    EditRetry,
    After,
    AfterUnsaved,
    WorkNew,
    WorkNewSap,
    WorkNewRemote,
    WorkNewServer,
    WorkEdit,
    WorkRule,
    WorkRow,
    WorkSign,
    WorkWrong,
    WorkFolder,
    WorkFolderFind,
    WorkOther,
    WorkAfter,
}

impl Moment {
    /// All of them, the private ones first.
    pub const ALL: [Moment; 40] = [
        Moment::Read,
        Moment::New,
        Moment::NewPlain,
        Moment::NewFilled,
        Moment::NewMore,
        Moment::NewNote,
        Moment::NewWifi,
        Moment::NewCard,
        Moment::Edit,
        Moment::EditHidden,
        Moment::EditRule,
        Moment::EditRuleWords,
        Moment::EditRuleDigits,
        Moment::EditCode,
        Moment::EditMore,
        Moment::EditCard,
        Moment::EditRemoved,
        Moment::EditWrong,
        Moment::EditKind,
        Moment::EditKindChanged,
        Moment::EditFolder,
        Moment::EditOld,
        Moment::EditLeave,
        Moment::EditFailed,
        Moment::EditRetry,
        Moment::After,
        Moment::AfterUnsaved,
        Moment::WorkNew,
        Moment::WorkNewSap,
        Moment::WorkNewRemote,
        Moment::WorkNewServer,
        Moment::WorkEdit,
        Moment::WorkRule,
        Moment::WorkRow,
        Moment::WorkSign,
        Moment::WorkWrong,
        Moment::WorkFolder,
        Moment::WorkFolderFind,
        Moment::WorkOther,
        Moment::WorkAfter,
    ];

    /// What it is called in the list of the pages, and the selector of its
    /// page.
    pub fn named(self) -> (&'static str, &'static str) {
        match self {
            Moment::Read => ("Editor, before: reading", "gallery-editor-read"),
            Moment::New => ("Editor, a new login", "gallery-editor-new"),
            Moment::NewPlain => ("Editor, new, no folders", "gallery-editor-new-plain"),
            Moment::NewFilled => ("Editor, new, filled in", "gallery-editor-new-filled"),
            Moment::NewMore => ("Editor, new, more kinds", "gallery-editor-new-more"),
            Moment::NewNote => ("Editor, a new note", "gallery-editor-new-note"),
            Moment::NewWifi => ("Editor, a new Wi-Fi", "gallery-editor-new-wifi"),
            Moment::NewCard => ("Editor, a new card", "gallery-editor-new-card"),
            Moment::Edit => ("Editor, two changes", "gallery-editor-edit"),
            Moment::EditHidden => ("Editor, in a hidden password", "gallery-editor-edit-hidden"),
            Moment::EditRule => ("Editor, rule: mixed", "gallery-editor-edit-rule"),
            Moment::EditRuleWords => ("Editor, rule: words", "gallery-editor-edit-rule-words"),
            Moment::EditRuleDigits => ("Editor, rule: digits", "gallery-editor-edit-rule-digits"),
            Moment::EditCode => ("Editor, a code is added", "gallery-editor-edit-code"),
            Moment::EditMore => ("Editor, all fields", "gallery-editor-edit-more"),
            Moment::EditCard => ("Editor, a library card", "gallery-editor-edit-card"),
            Moment::EditRemoved => ("Editor, a file is removed", "gallery-editor-edit-removed"),
            Moment::EditWrong => ("Editor, a wrong value", "gallery-editor-edit-wrong"),
            Moment::EditKind => ("Editor, the kinds", "gallery-editor-edit-kind"),
            Moment::EditKindChanged => ("Editor, another kind", "gallery-editor-edit-kind-changed"),
            Moment::EditFolder => ("Editor, the folders", "gallery-editor-edit-folder"),
            Moment::EditOld => ("Editor, no earlier versions", "gallery-editor-edit-old"),
            Moment::EditLeave => ("Editor, leaving", "gallery-editor-edit-leave"),
            Moment::EditFailed => ("Editor, not saved", "gallery-editor-edit-failed"),
            Moment::EditRetry => (
                "Editor, not saved, tries again",
                "gallery-editor-edit-retry",
            ),
            Moment::After => ("Editor, after: a new password", "gallery-editor-after"),
            Moment::AfterUnsaved => ("Editor, after: not saved", "gallery-editor-after-unsaved"),
            Moment::WorkNew => ("Editor at work, new", "gallery-editor-work-new"),
            Moment::WorkNewSap => (
                "Editor at work, new SAP system",
                "gallery-editor-work-new-sap",
            ),
            Moment::WorkNewRemote => (
                "Editor at work, new remote access",
                "gallery-editor-work-new-remote",
            ),
            Moment::WorkNewServer => (
                "Editor at work, new server",
                "gallery-editor-work-new-server",
            ),
            Moment::WorkEdit => ("Editor at work, production", "gallery-editor-work-edit"),
            Moment::WorkRule => ("Editor at work, the rule", "gallery-editor-work-rule"),
            Moment::WorkRow => ("Editor at work, three changes", "gallery-editor-work-row"),
            Moment::WorkSign => (
                "Editor at work, & in a password",
                "gallery-editor-work-sign",
            ),
            Moment::WorkWrong => (
                "Editor at work, a wrong number",
                "gallery-editor-work-wrong",
            ),
            Moment::WorkFolder => ("Editor at work, many folders", "gallery-editor-work-folder"),
            Moment::WorkFolderFind => (
                "Editor at work, search a folder",
                "gallery-editor-work-folder-find",
            ),
            Moment::WorkOther => (
                "Editor at work, changed elsewhere",
                "gallery-editor-work-other",
            ),
            Moment::WorkAfter => (
                "Editor at work, after: a new password",
                "gallery-editor-work-after",
            ),
        }
    }

    /// Whether the entry is read and not edited: before and after.
    pub fn reads(self) -> bool {
        matches!(
            self,
            Self::Read | Self::After | Self::AfterUnsaved | Self::WorkAfter
        )
    }

    /// Whether the main button waits for something, so that nothing in the
    /// window is copper.
    pub fn is_calm(self) -> bool {
        matches!(
            self,
            Self::New
                | Self::NewPlain
                | Self::NewMore
                | Self::WorkNew
                | Self::EditHidden
                | Self::EditCode
                | Self::EditWrong
                | Self::EditKind
                | Self::EditFolder
                | Self::WorkWrong
                | Self::WorkFolder
                | Self::WorkFolderFind
                | Self::WorkAfter
        )
    }

    fn entry(self, ed: &Ed) -> EntryColumn {
        match self {
            Self::Read | Self::After | Self::AfterUnsaved => ed.read_city(self),
            Self::New | Self::NewPlain | Self::NewMore | Self::WorkNew => ed.new_login(self),
            Self::NewFilled => ed.new_login_filled(),
            Self::NewNote => ed.new_note(),
            Self::NewWifi => ed.new_wifi(),
            Self::NewCard => ed.new_card(),
            Self::EditCard => ed.library_card(),
            Self::EditKindChanged => ed.holiday_house(),
            Self::Edit
            | Self::EditHidden
            | Self::EditRule
            | Self::EditRuleWords
            | Self::EditRuleDigits
            | Self::EditCode
            | Self::EditMore
            | Self::EditRemoved
            | Self::EditWrong
            | Self::EditKind
            | Self::EditFolder
            | Self::EditOld
            | Self::EditLeave
            | Self::EditFailed
            | Self::EditRetry => ed.city(self),
            Self::WorkNewSap => ed.new_sap(),
            Self::WorkNewRemote => ed.new_remote(),
            Self::WorkNewServer => ed.new_server(),
            Self::WorkEdit
            | Self::WorkRule
            | Self::WorkRow
            | Self::WorkSign
            | Self::WorkWrong
            | Self::WorkFolder
            | Self::WorkFolderFind => ed.system(self),
            Self::WorkOther => ed.changed_elsewhere(),
            Self::WorkAfter => ed.read_system(),
        }
    }

    /// The sidebar and the list beside the entry.
    fn beside(self, samples: &Samples, cx: &App) -> (Sidebar, Div) {
        let not_saved = matches!(
            self,
            Self::AfterUnsaved | Self::EditFailed | Self::EditRetry
        );
        let private = |open, folders| Places {
            folders,
            open,
            team: false,
            notices: false,
            sync: not_saved.then(|| (SyncState::NotSaved, tr!("main.sync.not_saved"))),
        };
        let folders = || vec![("family", family()), ("money", money()), ("home", home())];
        let work = |open, folders| Places {
            folders,
            open,
            team: true,
            notices: true,
            sync: up_to_date(),
        };
        let customers = || {
            ["Brenner Antriebe", MUSTERWERK, CUSTOMER]
                .map(|name| (name, name.into()))
                .to_vec()
        };
        let many = || {
            vec![
                ("archive", say("Archiv", "Archive")),
                ("Brenner Antriebe", "Brenner Antriebe".into()),
                ("internal", say("Intern", "Internal")),
                (MUSTERWERK, MUSTERWERK.into()),
                (CUSTOMER, CUSTOMER.into()),
                ("partners", say("Partner", "Partners")),
                ("training", say("Schulung", "Training")),
            ]
        };
        let reads = self.reads();
        let (places, list) = match self {
            Self::NewPlain => (private(None, Vec::new()), few(samples)),
            Self::NewNote | Self::NewWifi => (
                private(Some("family"), folders()),
                one_folder(
                    samples,
                    family(),
                    &[Private::Doctor, Private::Bikes, Private::Club],
                    None,
                ),
            ),
            Self::EditCard => (
                private(Some("family"), folders()),
                one_folder(
                    samples,
                    family(),
                    &[Private::Doctor, Private::Library, Private::Club],
                    Some(Private::Library),
                ),
            ),
            Self::NewCard => (
                private(Some("money"), folders()),
                one_folder(samples, money(), &[Private::Bank], None),
            ),
            Self::New | Self::NewFilled | Self::NewMore => {
                (private(None, folders()), all_mine(samples, None, false))
            }
            Self::EditKindChanged => (
                private(None, folders()),
                all_mine(samples, Some(Private::Holiday), false),
            ),
            Self::WorkNewSap | Self::WorkNewRemote | Self::WorkNewServer => {
                (work(Some(MUSTERWERK), customers()), musterwerk(samples, cx))
            }
            Self::WorkNew => (
                work(Some(CUSTOMER), customers()),
                nordhafen(samples, false, false, cx),
            ),
            Self::WorkFolder | Self::WorkFolderFind => (
                work(Some(CUSTOMER), many()),
                nordhafen(samples, true, false, cx),
            ),
            Self::WorkEdit
            | Self::WorkRule
            | Self::WorkRow
            | Self::WorkSign
            | Self::WorkWrong
            | Self::WorkAfter => (
                work(Some(CUSTOMER), customers()),
                nordhafen(samples, true, reads, cx),
            ),
            Self::WorkOther => (work(None, customers()), everything(samples, cx)),
            _ => (
                private(None, folders()),
                all_mine(samples, Some(Private::City), reads),
            ),
        };
        (sidebar_of(samples, places, cx), list)
    }
}

/// A window of `size` with the entry in this moment.
pub fn window(samples: &Samples, moment: Moment, size: (f32, f32), cx: &App) -> Div {
    let (sidebar, list) = moment.beside(samples, cx);
    let entry = |samples: &Samples, shape: EntryShape, cx: &App| {
        moment.entry(&Ed {
            samples,
            shape,
            room: samples.lists.clone(),
            cx,
        })
    };
    around(samples, sidebar, list, size, entry, cx)
}

// ------------------------------------------------------------- lists --

const MUSTERWERK: &str = "Musterwerk GmbH";

fn family() -> SharedString {
    say("Familie", "Family")
}

fn money() -> SharedString {
    say("Finanzen", "Money")
}

fn home() -> SharedString {
    say("Zuhause", "Home")
}

/// The entries of the private person.
#[derive(Clone, Copy, PartialEq)]
enum Private {
    Doctor,
    Bikes,
    Club,
    Bank,
    Card,
    Library,
    City,
    Wifi,
    Holiday,
    Books,
    Mail,
    Films,
}

impl Private {
    fn row(self, samples: &Samples) -> EntryRow {
        let login = || SharedString::from("Login");
        let glyph = EntryTile::new;
        let site = |site| samples.website(site);
        let (name, second, kind, tile) = match self {
            Self::Doctor => (
                say("Kinderarzt", "Children's doctor"),
                say("Familie Weiss", "Weiss family"),
                login(),
                site(Site::Doctor),
            ),
            Self::Bikes => (
                say("Fahrradpässe", "Bicycle papers"),
                say("Sichere Notiz", "Secure note"),
                say("Notiz", "Note"),
                glyph(FpIcon::TypeNote),
            ),
            Self::Club => (
                say("Turnverein", "Sports club"),
                "nele.weiss".into(),
                login(),
                site(Site::Club),
            ),
            Self::Bank => ("Bank".into(), "nweiss84".into(), login(), site(Site::Bank)),
            Self::Card => (
                say("Kreditkarte", "Credit card"),
                say("Karte, endet auf 3333", "Card, ends in 3333"),
                say("Karte", "Card"),
                glyph(FpIcon::TypeCard),
            ),
            Self::Library => (
                library(),
                say("Karte, endet auf 7209", "Card, ends in 7209"),
                say("Karte", "Card"),
                glyph(FpIcon::TypeCard),
            ),
            Self::City => ("Stadtwerke".into(), mail(), login(), site(Site::Service)),
            Self::Wifi => (
                say("WLAN zu Hause", "Wi-Fi at home"),
                say("WLAN", "Wi-Fi"),
                nothing(),
                glyph(FpIcon::TypeWifi),
            ),
            Self::Holiday => (holiday(), "gast".into(), login(), glyph(FpIcon::TypeWeb)),
            Self::Books => (
                say("Buchladen", "Bookshop"),
                mail(),
                login(),
                site(Site::Books),
            ),
            Self::Mail => (say("E-Mail", "Email"), mail(), login(), site(Site::Mail)),
            Self::Films => (
                say("Filmabend", "Film night"),
                mail(),
                login(),
                site(Site::Films),
            ),
        };
        mine(name, second, kind, tile)
    }
}

/// All entries of the private person, with `open` open.
fn all_mine(samples: &Samples, open: Option<Private>, focused: bool) -> Div {
    let at_home: &[Private] = if open == Some(Private::Holiday) {
        &[Private::Holiday, Private::City, Private::Wifi]
    } else {
        &[Private::City, Private::Wifi]
    };
    let groups = [
        (
            family(),
            &[Private::Doctor, Private::Bikes, Private::Club][..],
        ),
        (money(), &[Private::Bank, Private::Card]),
        (home(), at_home),
        (
            say("Ohne Ordner", "No folder"),
            &[Private::Books, Private::Mail, Private::Films],
        ),
    ];
    let groups = groups
        .into_iter()
        .map(|(name, rows)| {
            let row = |entry: &Private| entry.row(samples).selected(Some(*entry) == open);
            (name, rows.iter().map(row).collect())
        })
        .collect();
    let head = ListHead::new("list-name", say("Alle Einträge", "All entries"))
        .count(23)
        .pick(all_kinds("pick-kind"));
    list_of(samples, head, groups, open.is_some(), focused)
}

/// The five entries of somebody who has no folder.
fn few(samples: &Samples) -> Div {
    let rows = [
        Private::Bank,
        Private::Books,
        Private::Mail,
        Private::City,
        Private::Wifi,
    ];
    let rows = rows.iter().map(|entry| entry.row(samples)).collect();
    let head = ListHead::new("list-name", say("Alle Einträge", "All entries")).count(5);
    list_of(samples, head, vec![(nothing(), rows)], false, false)
}

/// One folder of the private person, with `open` open.
fn one_folder(
    samples: &Samples,
    name: SharedString,
    entries: &[Private],
    open: Option<Private>,
) -> Div {
    let row = |entry: &Private| entry.row(samples).selected(Some(*entry) == open);
    let rows = entries.iter().map(row).collect();
    let head = ListHead::new("list-name", name).count(entries.len());
    list_of(
        samples,
        head,
        vec![(nothing(), rows)],
        open.is_some(),
        false,
    )
}

/// The entries of the harbor, the production system open or none.
fn nordhafen(samples: &Samples, open: bool, focused: bool, cx: &App) -> Div {
    let head = ListHead::new("list-name", CUSTOMER)
        .count(10)
        .voice(legend(9, 1, cx));
    list_of(samples, head, groups(samples, open), open, focused)
}

fn musterwerk_rows(samples: &Samples) -> Vec<EntryRow> {
    let system = |sid: &'static str, role| {
        system_at("row", sid, "200", role, MUSTERWERK).second("S/4HANA · N.WEISS")
    };
    vec![
        other(
            say("Einkaufsportal", "Purchasing portal"),
            "n.weiss@musterwerk.example".into(),
            "Login".into(),
            samples.website(Site::Purchases),
        ),
        system("MWD", Role::Development),
        system("MWQ", Role::Quality),
        system("MWP", Role::Production),
    ]
}

fn musterwerk(samples: &Samples, cx: &App) -> Div {
    let head = ListHead::new("list-name", MUSTERWERK)
        .count(4)
        .voice(legend(4, 0, cx));
    list_of(
        samples,
        head,
        vec![(nothing(), musterwerk_rows(samples))],
        false,
        false,
    )
}

/// All entries of the consultant, the service portal open.
fn everything(samples: &Samples, cx: &App) -> Div {
    const BRENNER: &str = "Brenner Antriebe";
    let system = |sid: &'static str, role| {
        system_at("row", sid, "200", role, BRENNER).second("S/4HANA · N.WEISS")
    };
    let brenner = vec![
        other(
            "Brenner VPN".into(),
            "GlobalProtect · n.weiss".into(),
            say("Fernzugang", "Remote access"),
            EntryTile::new(FpIcon::TypeRemote),
        ),
        system("BRD", Role::Development),
        system("BRQ", Role::Quality),
        system("BRP", Role::Production),
        other(
            service_name(),
            "n.weiss@beratung.example".into(),
            "Login".into(),
            samples.website(Site::Service),
        )
        .selected(true),
        other(
            "br-app01".into(),
            "RDP · administrator".into(),
            "Server".into(),
            EntryTile::new(FpIcon::TypeServer),
        )
        .word(RowWord::Vault(VaultMark::own(), personal())),
    ];
    let head = ListHead::new("list-name", say("Alle Einträge", "All entries"))
        .count(214)
        .pick(all_kinds("pick-kind"))
        .voice(legend(187, 27, cx));
    let groups = vec![
        (BRENNER.into(), brenner),
        (MUSTERWERK.into(), musterwerk_rows(samples)),
    ];
    list_of(samples, head, groups, true, false)
}

// ------------------------------------------------------------- parts --

/// What the parts of the editor need to be put together.
pub struct Ed<'a> {
    pub samples: &'a Samples,
    pub shape: EntryShape,
    /// The room the lists take under the entry.
    pub room: HangRoom,
    pub cx: &'a App,
}

/// What an entry can be, as the editor offers it.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Web,
    Note,
    Wifi,
    Card,
    Server,
    Remote,
    Sap,
}

impl Kind {
    fn choice(self) -> KindChoice {
        match self {
            Self::Web => KindChoice::new(FpIcon::TypeWeb, tr!("glossary.type.web_login")),
            Self::Note => KindChoice::new(FpIcon::TypeNote, tr!("editor.label.note")),
            Self::Wifi => KindChoice::new(FpIcon::TypeWifi, tr!("glossary.type.wifi")),
            Self::Card => KindChoice::new(FpIcon::TypeCard, tr!("glossary.type.card")),
            Self::Server => KindChoice::new(FpIcon::TypeServer, tr!("glossary.type.server")),
            Self::Remote => KindChoice::new(FpIcon::TypeRemote, tr!("glossary.type.remote_access")),
            Self::Sap => KindChoice::new(FpIcon::TypeSap, tr!("glossary.type.sap_system")),
        }
    }
}

/// The kinds in the order in which somebody has use for them, and how many of
/// them come first.
#[derive(Clone, Copy, PartialEq)]
pub enum Uses {
    Private,
    Work,
}

impl Uses {
    fn kinds(self) -> (&'static [Kind], usize) {
        use Kind::*;
        match self {
            Self::Private => (&[Web, Note, Wifi, Card, Server, Remote, Sap], 4),
            Self::Work => (&[Web, Sap, Remote, Server, Note, Wifi, Card], 4),
        }
    }
}

/// A rolled password, by its rule.
#[derive(Clone, Copy, PartialEq)]
pub enum Rolled {
    Mixed,
    Words,
    Digits,
    SapGui,
}

impl Rolled {
    /// How strong it is and what it is made of.
    fn made_of(self) -> SharedString {
        let strong = tr!("editor.password.strong");
        match self {
            Self::Mixed => tp!("editor.password.mixed", 20, strength = strong),
            Self::Words => tp!("editor.password.words", 5, strength = strong),
            Self::Digits => {
                let weak = tr!("editor.password.weak");
                let what = tp!("editor.password.digits", 6, strength = weak);
                tr!("editor.password.few_tries", what = what)
            }
            Self::SapGui => tp!("editor.password.characters", 16, strength = strong),
        }
    }

    pub fn secret(self) -> Zeroizing<String> {
        let secret = match self {
            Self::Mixed => MIXED.to_string(),
            Self::Words => of_words().to_string(),
            Self::Digits => DIGITS.to_string(),
            Self::SapGui => SAP_GUI.to_string(),
        };
        Zeroizing::new(secret)
    }

    /// The open rule it was rolled by.
    pub fn rule(self) -> RuleList {
        let (kind, length, at) = match self {
            Self::Mixed => (RuleKind::Mixed, 20, 0),
            Self::Words => (RuleKind::Words, 5, 2),
            Self::Digits => (RuleKind::Digits, 6, 3),
            Self::SapGui => (RuleKind::SapGui, 16, 0),
        };
        let list = RuleList::new(kind, length, at)
            .between(4, 64)
            .says(self.made_of());
        match self {
            Self::Mixed | Self::SapGui => list.symbols(true),
            Self::Words | Self::Digits => list,
        }
    }
}

/// How many changes the bar counts.
fn counted(count: usize) -> (SharedString, SharedString) {
    (
        tp!("main.edit.changes", count),
        tp!("main.edit.changes_short", count),
    )
}

pub fn cancel() -> QuietVerb {
    QuietVerb::new("cancel", tr!("main.edit.cancel")).on_click(|_, _, _| {})
}

pub fn save() -> SaveButton {
    SaveButton::new("save", tr!("main.edit.save")).on_click(|_, _, _| {})
}

impl Ed<'_> {
    /// The bar with `says` or with how much changed. A `calm` one says why it
    /// cannot save.
    fn bar_of(&self, words: (SharedString, SharedString), calm: Option<SharedString>) -> EditBar {
        let save = match calm {
            Some(reason) => save().calm(reason),
            None => save(),
        };
        EditBar::new("bar", self.shape, words.0, words.1, cancel(), save)
    }

    pub fn bar(&self, changes: usize) -> EditBar {
        self.bar_of(counted(changes), None)
    }

    /// Nothing is changed yet.
    pub fn bar_at_rest(&self) -> EditBar {
        let reason = say("Noch nichts geändert", "Nothing changed yet");
        self.bar_of((nothing(), nothing()), Some(reason))
    }

    pub fn bar_wrong(&self, reason: SharedString) -> EditBar {
        self.bar_of(counted(1), Some(reason))
    }

    /// The bar of a new entry, which waits for a `name`.
    pub fn bar_new(&self, named: bool) -> EditBar {
        let words = tr!("main.tools.new_entry");
        let calm = (!named).then(|| say("Der Name fehlt noch", "The name is still missing"));
        self.bar_of((words.clone(), words), calm)
    }

    pub fn bar_asks(&self) -> EditBar {
        EditBar::asks(
            "bar",
            self.shape,
            tr!("main.edit.save_first"),
            QuietVerb::new("discard", tr!("main.edit.discard"))
                .keys("cmd-backspace")
                .on_click(|_, _, _| {}),
            QuietVerb::new("keep", tr!("main.edit.keep_editing"))
                .short(tr!("main.edit.keep_editing_short"))
                .ringed(self.samples.rings)
                .on_click(|_, _, _| {}),
            save(),
        )
    }

    pub fn bar_failed(&self, changes: usize) -> EditBar {
        let (count, short) = counted(changes);
        EditBar::failed(
            "bar",
            self.shape,
            count,
            short,
            QuietVerb::new("discard", tr!("main.edit.discard")).on_click(|_, _, _| {}),
            QuietVerb::new("close", tr!("main.edit.close")).on_click(|_, _, _| {}),
            SaveButton::new("save", tr!("main.edit.save_again"))
                .short(tr!("main.edit.save"))
                .on_click(|_, _, _| {}),
        )
    }

    /// The entry under its bar.
    fn page(&self, bar: EditBar) -> EntryColumn {
        EntryColumn::new("entry", say("Eintrag", "Entry"), self.shape)
            .bar(bar)
            .scroll(&self.samples.scroll[2])
            .lists(&self.room)
    }

    pub fn name(&self, key: &str) -> EditField {
        EditField::new("name", tr!("main.edit.name"), self.samples.fields.line(key))
    }

    /// The kinds under the name of a new entry.
    pub fn kinds(&self, uses: Uses, chosen: Kind) -> KindWords {
        let (kinds, first) = uses.kinds();
        let at = kinds.iter().position(|kind| *kind == chosen).unwrap_or(0);
        let choices = kinds.iter().map(|kind| kind.choice());
        KindWords::new("kinds", self.shape, choices, first, at)
            .from_message()
            .hangs_in(&self.room)
            .on_pick(|_, _, _| {})
            .on_open(|_, _, _| {})
            .on_move(|_, _, _| {})
    }

    pub fn place(&self, folder: Option<SharedString>, team_vault: bool) -> PlaceWord {
        let (mark, vault) = if team_vault {
            (team_mark(self.cx), team())
        } else {
            (VaultMark::own(), personal())
        };
        PlaceWord::new("place", self.shape, mark, vault, folder)
            .hangs_in(&self.room)
            .on_pick(|_, _, _| {})
            .on_open(|_, _, _| {})
            .on_move(|_, _, _| {})
    }

    fn title(&self, tile: EntryTile, name: EditField, kinds: KindWords, place: PlaceWord) -> Div {
        div().child(
            EditTitle::new(self.shape, tile, name)
                .kind(kinds)
                .place(place),
        )
    }

    pub fn says(&self, room: SaysRoom) -> EditSays {
        EditSays::new("says", self.shape, room)
    }

    /// A field of one line.
    pub fn text(&self, id: &'static str, name: impl Into<SharedString>, key: &str) -> EditField {
        EditField::new(id, name, self.samples.fields.line(key))
    }

    fn line(&self, name: impl Into<SharedString>, id: &'static str, key: &str) -> EditLine {
        let name = name.into();
        EditLine::new(self.shape, name.clone()).field(self.text(id, name, key))
    }

    fn website(&self, key: &str) -> EditLine {
        let name = tr!("editor.label.website");
        EditLine::new(self.shape, name.clone()).field(self.text("website", name, key).identifier())
    }

    fn user(&self, key: &str) -> EditLine {
        self.line(tr!("editor.label.user"), "user", key)
    }

    pub fn notes(&self, key: &str) -> EditLine {
        let name = tr!("editor.label.notes");
        let field = EditField::area("notes", name.clone(), self.samples.fields.area(key));
        let field = if key == "city-more" {
            field.on_undo(|_, _, _| {})
        } else {
            field
        };
        EditLine::new(self.shape, name).field(field)
    }

    /// The field for a password, hidden, with everything it can do.
    pub fn password_field(&self) -> PasswordField {
        PasswordField::new("password", tr!("editor.label.password"), self.shape)
            .hangs_in(&self.room)
            .on_eye(|_, _, _| {})
            .on_edit(|_, _| {})
            .on_clear(|_, _| {})
            .on_roll(|_, _, _| {})
            .on_rule(|_, _, _| {})
            .on_open(0, |_, _, _| {})
            .on_move(|_, _, _| {})
    }

    pub fn password_empty(&self) -> PasswordField {
        let state = self.samples.fields.line("password");
        self.password_field()
            .empty(state, secret_input(state, true))
    }

    /// A password that somebody typed and shows.
    fn password_typed(&self, key: &str) -> PasswordField {
        let state = self.samples.fields.line(key);
        self.password_field()
            .typed(state, true, secret_input(state, false))
    }

    pub fn password(&self, field: PasswordField) -> EditLine {
        EditLine::new(self.shape, tr!("editor.label.password")).field(field)
    }

    /// What was rolled, what becomes of the old one, and what is still to do
    /// elsewhere.
    pub fn rolled_says(&self, rolled: Rolled, then: SharedString, away: bool) -> EditNote {
        let narrow = self.shape.narrow();
        let made_of = rolled.made_of();
        let old = if narrow {
            tr!("editor.step.kept_short")
        } else {
            tr!("editor.step.kept")
        };
        EditNote::new("password-says", format!("{made_of} {old}"))
            .then(then)
            .away(away)
    }

    pub fn adds(&self, words: &[Add]) -> AddLine {
        words
            .iter()
            .fold(AddLine::new("add", self.shape), |line, add| {
                line.word(add.word(), |_, _, _| {})
            })
    }

    /// The last row: when the entry was changed, and its earlier versions.
    fn kept(&self, when: SharedString, versions: usize) -> Facts {
        Facts::new("kept", self.shape, [changed_on(when, versions)]).edited()
    }

    fn remove(&self, id: &'static str, field: SharedString) -> Tool {
        Tool::new(id, FpIcon::Close, tr!("main.edit.remove", field = field)).on_click(|_, _, _| {})
    }

    fn show(&self, id: &'static str, field: SharedString) -> Tool {
        Tool::new(id, FpIcon::Eye, tr!("main.field.show", field = field)).on_click(|_, _, _| {})
    }
}

/// What the editor says once a file is removed. The words are the caller's.
pub fn file_stays() -> SharedString {
    say(
        "Die entfernte Datei bleibt unter Frühere Versionen.",
        "The removed file stays under Earlier versions.",
    )
}

/// When an entry was changed, with its earlier versions if there are any.
fn changed_on(when: SharedString, versions: usize) -> Fact {
    let fact = Fact::new(tr!("main.facts.changed"), when);
    if versions == 0 {
        return fact;
    }
    fact.verb(
        QuietVerb::new("versions", tp!("main.facts.earlier_versions", versions))
            .short(tr!("main.facts.earlier_versions_short", count = versions))
            .leads_on()
            .on_click(|_, _, _| {}),
    )
}

/// What else an entry can have.
#[derive(Clone, Copy, PartialEq)]
pub enum Add {
    Code,
    Until,
    Tags,
    Own,
    File,
}

impl Add {
    pub const ALL: [Add; 5] = [Add::Code, Add::Until, Add::Tags, Add::Own, Add::File];

    fn word(self) -> SharedString {
        match self {
            Self::Code => tr!("glossary.one_time_code"),
            Self::Until => tr!("editor.label.valid_until"),
            Self::Tags => tr!("editor.label.tags"),
            Self::Own => tr!("editor.label.own_field"),
            Self::File => tr!("editor.label.file"),
        }
    }
}

fn october() -> SharedString {
    say("2. Oktober", "October 2")
}

fn today() -> SharedString {
    tr!("main.facts.today", time = "10:42")
}

// ------------------------------------------------------- new entries --

impl Ed<'_> {
    fn new_login(&self, moment: Moment) -> EntryColumn {
        let work = moment == Moment::WorkNew;
        let uses = match moment {
            Moment::WorkNew => Uses::Work,
            _ => Uses::Private,
        };
        let opens = matches!(moment, Moment::NewMore | Moment::WorkNew);
        let kinds = self.kinds(uses, Kind::Web).open(opens.then_some(KindsOpen {
            // In a narrow entry all kinds are in the list, and the mark
            // starts on the one that is chosen.
            at: usize::from(self.shape.narrow()),
            all: false,
        }));
        let name = self.name("new-name").ringed(self.samples.rings && !opens);
        let place = self.place(work.then(|| CUSTOMER.into()), work);
        self.page(self.bar_new(false))
            .child(self.title(EntryTile::new(FpIcon::TypeWeb), name, kinds, place))
            .child(self.says(SaysRoom::Action))
            .child(self.website("new-site"))
            .child(self.user("new-user"))
            .child(self.password(self.password_empty()))
            .child(self.notes("empty"))
            .child(self.adds(&Add::ALL))
    }

    fn new_login_filled(&self) -> EntryColumn {
        let says = EditNote::new("password-says", Rolled::Mixed.made_of());
        let password = self.password_field().roll_ringed(self.samples.rings);
        self.page(self.bar_new(true))
            .child(self.title(
                EntryTile::new(FpIcon::TypeWeb),
                self.name("club-name"),
                self.kinds(Uses::Private, Kind::Web),
                self.place(None, false),
            ))
            .child(self.says(SaysRoom::Action))
            .child(self.website("club-site"))
            .child(self.user("mail"))
            .child(self.password(password).under(says))
            .child(self.notes("empty"))
            .child(self.adds(&Add::ALL))
    }

    fn new_note(&self) -> EntryColumn {
        let name = tr!("editor.label.note");
        let text = EditField::area("notes", name.clone(), self.samples.fields.area("note"))
            .alone()
            .ringed(self.samples.rings);
        self.page(self.bar_new(true))
            .child(self.title(
                EntryTile::new(FpIcon::TypeNote),
                self.name("note-name"),
                self.kinds(Uses::Private, Kind::Note),
                self.place(Some(family()), false),
            ))
            .child(self.says(SaysRoom::Note))
            .child(EditLine::new(self.shape, name).field(text))
            .child(self.adds(&[Add::Tags, Add::Own, Add::File]))
    }

    fn new_wifi(&self) -> EntryColumn {
        let network = tr!("editor.label.network");
        let password = self
            .password_typed("wifi-password")
            .ringed(self.samples.rings);
        let says = EditNote::new("password-says", tp!("editor.password.length", 17));
        self.page(self.bar_new(true))
            .child(self.title(
                EntryTile::new(FpIcon::TypeWifi),
                self.name("wifi-name"),
                self.kinds(Uses::Private, Kind::Wifi),
                self.place(Some(family()), false),
            ))
            .child(self.says(SaysRoom::Action))
            .child(
                EditLine::new(self.shape, network.clone())
                    .field(self.text("network", network, "wifi-network").identifier()),
            )
            .child(self.password(password).under(says))
            .child(self.notes("empty"))
            .child(self.adds(&[Add::Until, Add::Tags, Add::Own, Add::File]))
    }

    fn new_card(&self) -> EntryColumn {
        let number = self
            .card_secret("card-number", tr!("editor.label.card_number"))
            .revealed(Zeroizing::new("0000111122223333".into()), false);
        let until = self.text("card-until", tr!("editor.label.valid_until"), "card-until");
        let code = self.card_secret("security-code", tr!("editor.label.security_code"));
        let page = self.page(self.bar_new(true)).child(self.title(
            EntryTile::new(FpIcon::TypeCard),
            self.name("card-name"),
            self.kinds(Uses::Private, Kind::Card),
            self.place(Some(money()), false),
        ));
        self.card(page, number, until, code.dots(3), self.samples.rings)
    }

    /// A card that is no bank's, already saved and valid for longer now.
    fn library_card(&self) -> EntryColumn {
        let number = self.card_secret("card-number", tr!("editor.label.card_number"));
        let until = self
            .text(
                "card-until",
                tr!("editor.label.valid_until"),
                "library-until",
            )
            .on_undo(|_, _, _| {})
            .ringed(self.samples.rings);
        let empty = self.samples.fields.line("card-no-code");
        let code = self
            .card_secret("security-code", tr!("editor.label.security_code"))
            .empty(empty, secret_input(empty, true));
        let page = self.page(self.bar(1)).child(self.title(
            EntryTile::new(FpIcon::TypeCard),
            self.name("library-name"),
            self.kinds(Uses::Private, Kind::Card).of_entry(),
            self.place(Some(family()), false),
        ));
        self.card(page, number, until, code, false)
            .child(self.kept(say("12. Januar", "January 12"), 1))
    }

    /// A secret of a card: hidden like a password, and nobody rolls it.
    pub fn card_secret(&self, id: &'static str, name: SharedString) -> PasswordField {
        PasswordField::new(id, name, self.shape)
            .number()
            .on_eye(|_, _, _| {})
            .on_edit(|_, _| {})
            .on_clear(|_, _| {})
    }

    fn card(
        &self,
        page: EntryColumn,
        number: PasswordField,
        until: EditField,
        code: PasswordField,
        in_pin: bool,
    ) -> EntryColumn {
        let shape = self.shape;
        let pin = tr!("editor.label.pin");
        let pin_field = self
            .card_secret("pin", pin.clone())
            .dots(4)
            .width(140.)
            .ringed(in_pin);
        page.child(self.says(SaysRoom::Action))
            .child(EditLine::new(shape, tr!("editor.label.card_number")).field(number))
            .child(
                EditLine::new(shape, tr!("editor.label.valid_until"))
                    .field(until.identifier().width(94.))
                    .label_apart_from(EntryStep::Narrow, tr!("editor.label.security_code"))
                    .field(code.width(114.)),
            )
            .child(EditLine::new(shape, pin).field(pin_field))
            .child(self.line(tr!("editor.label.holder"), "card-owner", "card-owner"))
            .child(self.notes("empty"))
            .child(self.adds(&[Add::Tags, Add::Own, Add::File]))
    }

    fn new_sap(&self) -> EntryColumn {
        let says = missing(
            self.says(SaysRoom::Steps),
            &[
                tr!("editor.check.name.system_number"),
                tr!("editor.check.name.server"),
                tr!("editor.check.name.password"),
            ],
        );
        let system = System {
            way: tr!("main.edit.not_needed"),
            sid: self.system_text("sid", "mep-sid"),
            client: self.system_text("client", "mep-client"),
            number: self
                .system_text("number", "mep-number")
                .ringed(self.samples.rings),
            number_says: None,
            password: self.password(self.password_empty()),
            line: "S/4HANA".into(),
            server: "mep-server",
            notes: "empty",
        };
        self.page(self.bar_new(true))
            .child(self.title(
                sid_tile("MEP", Role::Production),
                self.name("mep-name"),
                self.kinds(Uses::Work, Kind::Sap),
                self.place(Some(MUSTERWERK.into()), true),
            ))
            .child(says)
            .child(self.system_fields(system))
    }

    fn new_remote(&self) -> EntryColumn {
        let shape = self.shape;
        let (app, portal) = (tr!("editor.label.app"), tr!("editor.label.portal"));
        let app_field = SelectField::new("app", app.clone(), "GlobalProtect")
            .width(170.)
            .on_open(|_, _, _| {});
        self.page(self.bar_new(true))
            .child(self.title(
                EntryTile::new(FpIcon::TypeRemote),
                self.name("vpn-name"),
                self.kinds(Uses::Work, Kind::Remote),
                self.place(Some(MUSTERWERK.into()), true),
            ))
            .child(self.says(SaysRoom::Action))
            .child(
                EditLine::new(shape, app)
                    .field(app_field)
                    .label_apart_from(EntryStep::Narrow, portal.clone())
                    .field(self.text("portal", portal, "vpn-portal").identifier()),
            )
            .child(self.user("vpn-user"))
            .child(self.password(self.password_empty().ringed(self.samples.rings)))
            .child(self.notes("empty"))
            .child(self.adds(&Add::ALL))
    }

    fn new_server(&self) -> EntryColumn {
        let shape = self.shape;
        let address = tr!("editor.label.address");
        let (way, port) = (tr!("editor.label.connect_with"), tr!("editor.label.port"));
        let way_field = SelectField::new("connect-with", way.clone(), "SSH")
            .width(120.)
            .on_open(|_, _, _| {});
        self.page(self.bar_new(true))
            .child(self.title(
                EntryTile::new(FpIcon::TypeServer),
                self.name("db-name"),
                self.kinds(Uses::Work, Kind::Server),
                self.place(Some(MUSTERWERK.into()), true),
            ))
            .child(self.says(SaysRoom::Steps))
            .child(
                EditLine::new(shape, address.clone())
                    .field(self.text("address", address, "db-address").identifier()),
            )
            .child(
                EditLine::new(shape, way)
                    .field(way_field)
                    .label_apart_from(EntryStep::Narrow, port.clone())
                    .field(self.text("port", port, "db-port").identifier().width(82.)),
            )
            .child(self.user("db-user"))
            .child(self.password(self.password_empty().ringed(self.samples.rings)))
            .child(self.notes("empty"))
            .child(self.adds(&Add::ALL))
    }
}

// ------------------------------------------------ an entry that exists --

impl Ed<'_> {
    /// The account at the city's utility while it is edited.
    fn city(&self, moment: Moment) -> EntryColumn {
        let shape = self.shape;
        let failed = matches!(moment, Moment::EditFailed | Moment::EditRetry);
        let twice = failed || matches!(moment, Moment::Edit | Moment::EditLeave);
        let opens_kinds = moment == Moment::EditKind;
        let kinds = self
            .kinds(Uses::Private, Kind::Web)
            .of_entry()
            .open(opens_kinds.then_some(KindsOpen { at: 0, all: false }));
        let place = self
            .place(Some(home()), false)
            .open((moment == Moment::EditFolder).then(|| self.few_folders()));
        let says = match moment {
            Moment::EditFailed => self.says(SaysRoom::Action).failed(failed_says(false)),
            Moment::EditRetry => self.says(SaysRoom::Action).failed(failed_says(true)),
            _ => self.says(SaysRoom::Action),
        };
        let bar = match moment {
            Moment::EditLeave => self.bar_asks(),
            Moment::EditFailed | Moment::EditRetry => self.bar_failed(2),
            Moment::EditMore => self.bar(5),
            Moment::EditWrong => self.bar_wrong(tr!("editor.check.code_not_key")),
            _ if moment.is_calm() => self.bar_at_rest(),
            _ => self.bar(if twice { 2 } else { 1 }),
        };
        let notes = if twice { "city-more" } else { "city" };
        let added = match moment {
            Moment::EditMore => self.city_fields(),
            Moment::EditRemoved => div().child(self.no_file()),
            Moment::EditCode => {
                let empty = self.code_field("city-code").ringed(self.samples.rings);
                div().child(EditLine::new(shape, tr!("glossary.one_time_code")).field(empty))
            }
            Moment::EditWrong => {
                let wrong = self
                    .code_field("city-wrong-code")
                    .changed(true)
                    .wrong(true)
                    .ringed(self.samples.rings);
                let line = EditLine::new(shape, tr!("glossary.one_time_code")).field(wrong);
                let says = EditNote::wrong("code-says", tr!("editor.check.code_not_key"));
                div().child(line.under(says))
            }
            _ => div(),
        };
        let adds = match moment {
            Moment::EditMore => div(),
            Moment::EditCode | Moment::EditWrong => {
                div().child(self.adds(&[Add::Until, Add::Tags, Add::Own, Add::File]))
            }
            _ => div().child(self.adds(&Add::ALL)),
        };
        let versions = if moment == Moment::EditOld { 0 } else { 2 };
        self.page(bar)
            .child(self.title(
                self.samples.website(Site::Service),
                self.name("city-name"),
                kinds,
                place,
            ))
            .child(says)
            .child(self.website("city-site"))
            .child(self.user("mail"))
            .child(self.city_password(moment))
            .child(added)
            .child(self.notes(notes))
            .child(adds)
            .child(self.kept(october(), versions))
    }

    fn city_password(&self, moment: Moment) -> EditLine {
        let then = then_website();
        let field = self.password_field();
        let rule = |rolled: Rolled| {
            let field = self
                .password_field()
                .revealed(rolled.secret(), rolled == Rolled::Words)
                .rule(Some(rolled.rule()))
                .on_undo(|_, _, _| {});
            self.password(field)
                .under(self.rolled_says(rolled, then.clone(), true))
        };
        match moment {
            Moment::Edit | Moment::EditLeave | Moment::EditFailed | Moment::EditRetry => {
                let field = field
                    .on_undo(|_, _, _| {})
                    .roll_ringed(self.samples.rings && moment == Moment::Edit);
                self.password(field)
                    .under(self.rolled_says(Rolled::Mixed, then, false))
            }
            Moment::EditOld => {
                let gone = EditNote::hint("password-says", old_is_gone());
                self.password(field.on_undo(|_, _, _| {}).roll_ringed(self.samples.rings))
                    .under(gone)
            }
            Moment::EditHidden => self.password(field.ringed(self.samples.rings)),
            Moment::EditRule => rule(Rolled::Mixed),
            Moment::EditRuleWords => rule(Rolled::Words),
            Moment::EditRuleDigits => rule(Rolled::Digits),
            _ => self.password(field),
        }
    }

    pub fn code_field(&self, key: &str) -> EditField {
        let name = tr!("glossary.one_time_code");
        let field = self.text("code", name.clone(), key);
        let field = if key == "city-wrong-code" {
            field.identifier()
        } else {
            field
        };
        field.tool(self.remove("remove-code", name))
    }

    /// Everything an entry can have besides.
    pub fn city_fields(&self) -> Div {
        let shape = self.shape;
        let code = tr!("glossary.one_time_code");
        let until = tr!("editor.label.valid_until");
        let tags = tr!("editor.label.tags");
        let own = tr!("editor.label.own_field");
        let key = HiddenField::new("code", code.clone())
            .changed(true)
            .tool(self.show("show-code", say("Schlüssel", "Key")))
            .tool(self.remove("remove-code", code.clone()));
        let until_field = self
            .text("until", until.clone(), "city-until")
            .changed(true)
            .width(144.)
            .tool(self.remove("remove-until", until.clone()));
        let tags_field = self
            .text("tags", tags.clone(), "city-tags")
            .changed(true)
            .tool(self.remove("remove-tags", tags.clone()));
        let own_name = say("Kundennummer", "Customer number");
        let own_menu = Tool::new("own-menu", FpIcon::More, tr!("main.edit.field_menu"))
            .expanded(false)
            .on_click(|_, _, _| {});
        let own_value = self
            .text("own-value", own_name.clone(), "city-value")
            .identifier()
            .changed(true)
            .ringed(self.samples.rings)
            .tool(own_menu)
            .tool(self.remove("remove-own", own_name));
        div()
            .child(EditLine::new(shape, code).field(key).under(EditNote::new(
                "code-says",
                tr!("editor.check.key_recognized"),
            )))
            .child(
                EditLine::new(shape, until)
                    .field(until_field)
                    .after(tp!("main.edit.in_days", 98)),
            )
            .child(EditLine::new(shape, tags).field(tags_field))
            .child(
                EditLine::new(shape, own.clone())
                    .field(
                        self.text("own-name", own, "city-field")
                            .width(144.)
                            .changed(true),
                    )
                    .field(own_value)
                    .below_when_narrow(),
            )
            .child(self.file(true))
    }

    /// A file that is with the entry.
    pub fn file(&self, new: bool) -> EditLine {
        let name = tr!("editor.label.file");
        let size = div()
            .text_style(TextStyle::Callout)
            .text_color(self.cx.ds().colors.text_secondary.hsla)
            .child("182 KB");
        let shown = div()
            .flex()
            .items_center()
            .gap(u(dimension::SPACE_8))
            .text_style(TextStyle::Body)
            .child(say("Vertrag 2024.pdf", "Contract 2024.pdf"))
            .child(size);
        let field = EditField::framing("file", name.clone(), shown, None)
            .changed(new)
            .tool(self.remove("remove-file", name.clone()));
        EditLine::new(self.shape, name).field(field)
    }

    /// What stands there once the only file is removed.
    pub fn no_file(&self) -> EditLine {
        let name = tr!("editor.label.file");
        let gone = RemovedField::new("file", name.clone(), file_stays()).on_undo(|_, _, _| {});
        EditLine::new(self.shape, name).field(gone)
    }

    pub fn few_folders(&self) -> PlaceList {
        let places = [
            PlaceChoice::vault(VaultMark::own(), personal()),
            PlaceChoice::folder(family(), 0),
            PlaceChoice::folder(money(), 0),
            PlaceChoice::folder(home(), 0).current(true),
        ];
        PlaceList::new(places, 3)
    }

    /// A login that became a Wi-Fi: the user has no field there and stays as
    /// one that can be removed.
    fn holiday_house(&self) -> EntryColumn {
        let shape = self.shape;
        let network = tr!("editor.label.network");
        let user = tr!("editor.label.user");
        let user_field = self
            .text("user", user.clone(), "hut-user")
            .tool(self.remove("remove-user", user.clone()));
        let kinds = self
            .kinds(Uses::Private, Kind::Wifi)
            .of_entry()
            .on_undo(|_, _, _| {});
        self.page(self.bar(1))
            .child(self.title(
                EntryTile::new(FpIcon::TypeWifi),
                self.name("hut-name"),
                kinds,
                self.place(Some(home()), false),
            ))
            .child(self.says(SaysRoom::Action))
            .child(
                EditLine::new(shape, network.clone()).field(
                    self.text("network", network, "hut-network")
                        .ringed(self.samples.rings),
                ),
            )
            .child(self.password(self.password_field()))
            .child(EditLine::new(shape, user).field(user_field))
            .child(self.notes("hut"))
            .child(self.adds(&[Add::Until, Add::Tags, Add::Own, Add::File]))
            .child(self.kept(say("11. August", "August 11"), 1))
    }
}

/// What builds the input of a secret, with the name it gets.
fn secret_input(
    state: &Entity<InputState>,
    protected: bool,
) -> impl FnOnce(SharedString) -> SecretInput + use<> {
    let input = SecretInput::new(state, protected, None);
    |name| input.name(name).in_password_field()
}

/// Why nothing was saved, and what becomes of the changes.
pub fn failed_says(tries_again: bool) -> SharedString {
    let (why, next) = if tries_again {
        (tr!("save.why.in_use"), tr!("save.next.keeps_trying"))
    } else {
        (tr!("save.why.no_room"), tr!("save.next.no_room"))
    };
    let said = tr!("save.not_saved", why = why);
    format!("{said} {} {next}", tr!("save.still_here")).into()
}

/// What is still to do on a website once the rolled password is saved.
pub fn then_website() -> SharedString {
    let place = tr!("editor.step.place.website");
    tr!("editor.step.before", place = place, reason = "")
}

/// The same after it was saved.
pub fn now_website() -> SharedString {
    tr!(
        "editor.step.after",
        place = tr!("editor.step.place.website")
    )
}

/// The vault keeps no earlier versions.
pub fn old_is_gone() -> SharedString {
    tr!("editor.step.lost", place = tr!("editor.step.place.website"))
}

/// The sentence that names what is missing to sign in.
pub fn missing(says: EditSays, fields: &[SharedString]) -> EditSays {
    const HERE: &str = "\u{1}";
    let names = match fields {
        [before @ .., _] if !before.is_empty() => {
            let before = vec![HERE; before.len()].join(", ");
            tr!("editor.check.and", before = before, last = HERE)
        }
        _ => HERE.into(),
    };
    let sentence = tr!("editor.check.missing", fields = names);
    let mut fields = fields.iter();
    sentence.split(HERE).fold(says, |says, words| {
        let says = says.words(words.to_string());
        match fields.next() {
            Some(field) => says.field(field.clone(), field.clone(), |_, _, _| {}),
            None => says,
        }
    })
}

// ----------------------------------------------------------- systems --

/// What is in the fields of an SAP system.
struct System {
    way: SharedString,
    sid: EditField,
    client: EditField,
    number: EditField,
    /// What is wrong with the number.
    number_says: Option<EditNote>,
    password: EditLine,
    line: SharedString,
    server: &'static str,
    notes: &'static str,
}

impl Ed<'_> {
    /// One of the three short fields that say which system it is.
    fn system_text(&self, id: &'static str, key: &str) -> EditField {
        let (name, width) = match id {
            "sid" => (tr!("editor.label.sid"), 76.),
            "client" => (tr!("glossary.sap_client"), 76.),
            _ => (tr!("glossary.system_number"), 82.),
        };
        self.text(id, name, key).identifier().width(width)
    }

    fn system_ids(
        &self,
        sid: EditField,
        client: EditField,
        number: EditField,
        says: Option<EditNote>,
    ) -> EditLine {
        let line = EditLine::new(self.shape, tr!("editor.label.sid"))
            .field(sid)
            .label(tr!("glossary.sap_client"))
            .field(client)
            .label_apart_from(EntryStep::NoCopiedDots, tr!("glossary.system_number"))
            .field(number);
        match says {
            Some(says) => line.under(says),
            None => line,
        }
    }

    fn system_fields(&self, system: System) -> Div {
        let shape = self.shape;
        let way = tr!("main.first.label");
        let role = tr!("editor.label.role");
        let line = tr!("editor.label.system_line");
        let server = tr!("editor.label.server");
        let pick = |id: &'static str, name: &SharedString, value: SharedString| {
            SelectField::new(id, name.clone(), value).on_open(|_, _, _| {})
        };
        div()
            .child(EditLine::new(shape, way.clone()).field(pick("way", &way, system.way)))
            .child(self.system_ids(system.sid, system.client, system.number, system.number_says))
            .child(self.user("sap-user"))
            .child(system.password)
            .child(
                EditLine::new(shape, role.clone())
                    .field(
                        pick("role", &role, Role::Production.word())
                            .production(true)
                            .width(150.),
                    )
                    .label_apart_from(EntryStep::Narrow, line.clone())
                    .field(pick("line", &line, system.line)),
            )
            .child(
                EditLine::new(shape, server.clone())
                    .field(self.text("server", server, system.server).identifier()),
            )
            .child(self.notes(system.notes))
            .child(self.adds(&Add::ALL))
    }

    /// The production system of the harbor while it is edited.
    fn system(&self, moment: Moment) -> EntryColumn {
        let row = moment == Moment::WorkRow;
        let wrong = moment == Moment::WorkWrong;
        let applies = tr!("main.edit.applies_to", vault = team());
        let says = self.says(SaysRoom::Steps);
        let says = match moment {
            Moment::WorkWrong | Moment::WorkFolder | Moment::WorkFolderFind => says,
            Moment::WorkRow => says.note(format!("{} {applies}", tr!("editor.check.all_there"))),
            _ => says.note(applies),
        };
        let name = if row {
            self.name("nhp-name-200").on_undo(|_, _, _| {})
        } else {
            self.name("nhp-name")
        };
        let place = self.place(Some(CUSTOMER.into()), true).open(match moment {
            Moment::WorkFolder => Some(self.many_folders()),
            Moment::WorkFolderFind => Some(self.found_folders()),
            _ => None,
        });
        let client = if row {
            self.system_text("client", "nhp-client-200")
                .on_undo(|_, _, _| {})
        } else {
            self.system_text("client", "nhp-client")
        };
        let number = match moment {
            Moment::WorkRow => self
                .system_text("number", "nhp-port")
                .on_undo(|_, _, _| {})
                .ringed(self.samples.rings),
            Moment::WorkWrong => self
                .system_text("number", "nhp-wrong")
                .on_undo(|_, _, _| {})
                .wrong(true)
                .ringed(self.samples.rings),
            _ => self.system_text("number", "nhp-number"),
        };
        let number_says =
            wrong.then(|| EditNote::wrong("number-says", tr!("editor.check.system_number")));
        let bar = match moment {
            Moment::WorkRow => self.bar(3),
            Moment::WorkFolder | Moment::WorkFolderFind => self.bar_at_rest(),
            Moment::WorkWrong => self.bar_wrong(tr!("editor.check.system_number")),
            _ => self.bar(1),
        };
        let fields = System {
            way: "Nordhafen GP".into(),
            sid: self.system_text("sid", "nhp-sid"),
            client,
            number,
            number_says,
            password: self.system_password(moment),
            line: "EWM".into(),
            server: "nhp-server",
            notes: "nhp",
        };
        self.page(bar)
            .child(self.title(
                sid_tile("NHP", Role::Production),
                name,
                self.kinds(Uses::Work, Kind::Sap).of_entry(),
                place,
            ))
            .child(says)
            .child(self.system_fields(fields))
            .child(self.kept(october(), 4))
    }

    fn system_password(&self, moment: Moment) -> EditLine {
        let then = tr!(
            "editor.step.before",
            place = tr!("editor.step.place.system", name = "NHP 100"),
            reason = tr!("editor.step.or_it_fails")
        );
        // Nothing plays near a production system.
        let field = self.password_field().still(true);
        match moment {
            Moment::WorkEdit => self
                .password(field.on_undo(|_, _, _| {}).roll_ringed(self.samples.rings))
                .under(self.rolled_says(Rolled::SapGui, then, false)),
            Moment::WorkRule => {
                let field = field
                    .revealed(Rolled::SapGui.secret(), false)
                    .rule(Some(Rolled::SapGui.rule()))
                    .on_undo(|_, _, _| {});
                self.password(field)
                    .under(self.rolled_says(Rolled::SapGui, then, true))
            }
            Moment::WorkSign => {
                let field = self
                    .password_typed("nhp-password")
                    .still(true)
                    .ringed(self.samples.rings)
                    .on_undo(|_, _, _| {});
                let hint = EditNote::hint("password-says", tr!("editor.check.launch_file"));
                self.password(field).under(hint)
            }
            _ => self.password(field),
        }
    }

    pub fn many_folders(&self) -> PlaceList {
        let tests = || say("Testsysteme", "Test systems");
        let portals = || say("Portale", "Portals");
        let folder = |name: SharedString, level| PlaceChoice::folder(name, level);
        let places = [
            folder(say("Archiv", "Archive"), 0),
            folder("Brenner Antriebe".into(), 0),
            folder("S/4HANA".into(), 1),
            folder(tests(), 2),
            folder(say("Intern", "Internal"), 0),
            folder(say("Vorlagen", "Templates"), 1),
            folder(MUSTERWERK.into(), 0),
            folder(portals(), 1),
            folder("S/4HANA".into(), 1),
            folder(tests(), 2),
            folder(CUSTOMER.into(), 0).current(true),
            folder(portals(), 1),
            folder("S/4HANA".into(), 1),
            folder(tests(), 2),
            folder(say("Partner", "Partners"), 0),
            folder(say("Schulung", "Training"), 0),
        ];
        PlaceList::new(places, 10)
            .searches(self.samples.fields.line("folders"))
            .new_folder_in(CUSTOMER)
    }

    pub fn found_folders(&self) -> PlaceList {
        let found =
            |name: SharedString, within: &str| PlaceChoice::found(name, 0..4, within.to_string());
        let tests = || say("Testsysteme", "Test systems");
        let places = [
            found(tests(), "Nordhafen AG, S/4HANA"),
            found(tests(), "Brenner Antriebe, S/4HANA"),
            found(tests(), "Musterwerk GmbH, S/4HANA"),
            found(
                say("Testzugänge", "Test logins"),
                &say("Intern", "Internal"),
            ),
        ];
        PlaceList::new(places, 0)
            .searches(self.samples.fields.line("folders-test"))
            .new_folder_in(CUSTOMER)
    }

    /// The same password was changed here and somewhere else.
    fn changed_elsewhere(&self) -> EntryColumn {
        let kinds = self.kinds(Uses::Work, Kind::Web).of_entry();
        self.page(self.bar(1))
            .child(self.title(
                self.samples.website(Site::Service),
                self.name("service-name"),
                kinds,
                self.place(Some("Brenner Antriebe".into()), true),
            ))
            .child(
                self.says(SaysRoom::Action)
                    .elsewhere(tr!("editor.changed.password")),
            )
            .child(self.website("service-site"))
            .child(self.user("service-user"))
            .child(
                self.password(self.password_field().on_undo(|_, _, _| {}))
                    .under(self.other_version())
                    .under(EditNote::new(
                        "password-says",
                        tr!("main.edit.yours_applies"),
                    )),
            )
            .child(self.notes("service"))
            .child(self.adds(&Add::ALL))
            .child(self.kept(say("heute, 10:41", "today, 10:41"), 3))
    }

    pub fn other_version(&self) -> OtherVersion {
        OtherVersion::new(
            "other",
            self.shape,
            tr!("editor.changed.there"),
            tr!("editor.label.password"),
            QuietVerb::new("take", tr!("editor.changed.take_other")).on_click(|_, _, _| {}),
        )
        .on_eye(|_, _, _| {})
    }
}

// ----------------------------------------------------------- reading --

/// What is still to do after a rolled password was saved, with the way to the
/// old one.
pub fn open_step(shape: EntryShape, says: SharedString) -> Notice {
    Notice::new("open-step", shape, NoticeTone::News, FpIcon::Dice, says)
        .verb(
            QuietVerb::new("copy-previous", tr!("main.password.copy_previous"))
                .on_click(|_, _, _| {}),
        )
        .verb(QuietVerb::new("done", tr!("main.password.done")).on_click(|_, _, _| {}))
}

/// The changes are in FerrisPass and not in the file.
pub fn only_here(shape: EntryShape) -> Notice {
    let says = tr!("main.edit.only_here");
    Notice::new(
        "only-here",
        shape,
        NoticeTone::Danger,
        FpIcon::StatusDanger,
        says,
    )
    .verb(QuietVerb::new("save-again", tr!("main.edit.save_again")).on_click(|_, _, _| {}))
}

impl Ed<'_> {
    fn reading(&self, top: EntryTop, rest: Div) -> EntryColumn {
        EntryColumn::new("entry", say("Eintrag", "Entry"), self.shape)
            .verbs(verbs(false))
            .scroll(&self.samples.scroll[2])
            .child(top)
            .child(rest)
    }

    /// The account at the city's utility before and after it is edited.
    fn read_city(&self, moment: Moment) -> EntryColumn {
        let shape = self.shape;
        let title = EntryTitle::new(
            "title",
            shape,
            self.samples.website(Site::Service),
            "Stadtwerke",
        )
        .what(tr!("glossary.type.web_login"))
        .who(VaultMark::own(), only_mine());
        let open =
            MainAction::new("open", shape, tr!("main.action.open_website")).on_click(|_, _, _| {});
        let top = EntryTop::new(title).action(open);
        let top = match moment {
            Moment::After => top.notice(open_step(shape, now_website())),
            Moment::AfterUnsaved => top.notice(only_here(shape)),
            _ => top,
        };
        let read = moment == Moment::Read;
        let (note, changed) = if read {
            (city_note(), changed_on(october(), 2))
        } else {
            (city_note_and_more(), changed_on(today(), 3))
        };
        let lines = vec![
            FieldLine::text("user", shape, tr!("editor.label.user"), MAIL)
                .on_copy(say("Benutzer kopieren", "Copy user"), |_, _, _| {}),
            password_line("password", shape),
            FieldLine::identifier(
                "website",
                shape,
                tr!("editor.label.website"),
                "kundenportal.stadtwerke.example",
            )
            .on_copy(say("Website kopieren", "Copy website"), |_, _, _| {}),
        ];
        let notes = NoteText::notes("notes", shape, tr!("editor.label.notes"), &note);
        let changed = Facts::new("changed", shape, [changed]);
        self.reading(
            top,
            values(
                shape,
                lines,
                vec![notes.into_any_element(), changed.into_any_element()],
            ),
        )
    }

    /// The production system after a rolled password was saved: signing in
    /// would send one that does not apply there yet.
    fn read_system(&self) -> EntryColumn {
        let shape = self.shape;
        let says = tr!("editor.step.after_system", system = "NHP 100");
        // Without the keys: they would send the new password as well.
        let type_in = QuietVerb::new("type-in", say("Eintippen …", "Type in …"));
        let action = sign_in("sign-in", shape)
            .calm(true)
            .second(type_in.on_click(|_, _, _| {}))
            .state(StateLine::plain("needs", tr!("editor.step.signing_in")));
        let top = EntryTop::new(sap_title("title", shape, self.cx))
            .notice(open_step(shape, says))
            .first(first_with_verbs("first", shape))
            .action(action);
        let rest = div()
            .pt(u(if shape.narrow() { 8. } else { 12. }))
            .child(user_line("user", shape))
            .child(password_line("password", shape))
            .child(system_line("systems", shape))
            .child(sap_facts("facts", shape))
            .child(NoteText::notes(
                "notes",
                shape,
                tr!("editor.label.notes"),
                &notes(),
            ))
            .child(Facts::new("changed", shape, [changed_on(today(), 5)]));
        self.reading(top, rest)
    }
}
