//! What the pages of the editor are put together from.
//!
//! The words come from the text keys. What somebody typed, such as the name of
//! an entry, is made up and stands here in German and in English, [`Fields`].

use ferrispass::ui::ds::components::main_window::{
    AddLine, EditBar, EditField, EditLine, EditNote, EditSays, HiddenField, KindChoice, KindWords,
    OtherVersion, PasswordField, PlaceChoice, PlaceList, PlaceWord, RemovedField, RuleKind,
    RuleList, SaveButton, SaysRoom,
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
    ("new-user", nothing, |_| tr!("main.edit.user_empty")),
    // What hardly fits.
    ("long-name", || super::hard_cases::LONG.into(), silent),
    ("long-host", || super::hard_cases::HOST.into(), silent),
];

/// The fields of several lines, with how many each has at least.
const AREAS: &[(&str, Words, usize)] = &[
    ("empty", nothing, 2),
    ("city", city_note, 2),
    ("city-more", city_note_and_more, 2),
];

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

// ------------------------------------------------------------- parts --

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
            Self::Web => KindChoice::new(FpIcon::TypeWeb, tr!("main.edit.kinds.web")),
            Self::Note => KindChoice::new(FpIcon::TypeNote, tr!("main.edit.kinds.note")),
            Self::Wifi => KindChoice::new(FpIcon::TypeWifi, tr!("main.edit.kinds.wifi")),
            Self::Card => KindChoice::new(FpIcon::TypeCard, tr!("main.edit.kinds.card")),
            Self::Server => KindChoice::new(FpIcon::TypeServer, tr!("main.edit.kinds.server")),
            Self::Remote => {
                KindChoice::new(FpIcon::TypeRemote, tr!("main.edit.kinds.remote_access"))
            }
            Self::Sap => KindChoice::new(FpIcon::TypeSap, tr!("main.edit.kinds.sap")),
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
        let strong = tr!("main.password.strength.strong");
        match self {
            Self::Mixed => tr!("main.password.made_of.mixed", strength = strong, count = 20),
            Self::Words => tr!("main.password.made_of.words", strength = strong, count = 5),
            Self::Digits => tr!(
                "main.password.made_of.digits",
                strength = tr!("main.password.strength.weak"),
                count = 6
            ),
            Self::SapGui => tr!(
                "main.password.made_of.sap_gui",
                strength = strong,
                count = 16
            ),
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
        let hint = (self == Self::Digits).then(|| tr!("main.password.digits_hint"));
        let list = RuleList::new(kind, length, at)
            .between(4, 64)
            .says(self.made_of(), hint);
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

    pub fn says(&self, room: SaysRoom) -> EditSays {
        EditSays::new("says", self.shape, room)
    }

    /// A field of one line.
    pub fn text(&self, id: &'static str, name: impl Into<SharedString>, key: &str) -> EditField {
        EditField::new(id, name, self.samples.fields.line(key))
    }

    pub fn notes(&self, key: &str) -> EditLine {
        let name = tr!("main.facts.notes");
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
        PasswordField::new("password", tr!("main.field.password"), self.shape)
            .hangs_in(&self.room)
            .on_eye(|_, _, _| {})
            .on_edit(|_, _| {})
            .on_replace(|_, _, _| {})
            .on_roll(|_, _, _| {})
            .on_rule(|_, _, _| {})
            .on_open(0, |_, _, _| {})
            .on_move(|_, _, _| {})
    }

    pub fn password_empty(&self) -> PasswordField {
        let state = self.samples.fields.line("password");
        self.password_field()
            .empty(self.secret_input(state, true), state)
    }

    fn secret_input(&self, state: &Entity<InputState>, protected: bool) -> SecretInput {
        SecretInput::new(state, protected, None)
            .name(tr!("main.field.password"))
            .in_password_field()
    }

    pub fn password(&self, field: PasswordField) -> EditLine {
        EditLine::new(self.shape, tr!("main.field.password")).field(field)
    }

    /// What was rolled, what becomes of the old one, and what is still to do
    /// elsewhere.
    pub fn rolled_says(&self, rolled: Rolled, then: SharedString, away: bool) -> EditNote {
        let narrow = self.shape.narrow();
        let made_of = if narrow && rolled == Rolled::SapGui {
            tr!(
                "main.password.made_of.short",
                strength = tr!("main.password.strength.strong"),
                count = 16
            )
        } else {
            rolled.made_of()
        };
        let old = if narrow {
            tr!("main.password.old_stays_short")
        } else {
            tr!("main.password.old_stays")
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
            Self::Code => tr!("main.edit.one_time_code"),
            Self::Until => tr!("main.facts.valid_until"),
            Self::Tags => tr!("main.edit.tags"),
            Self::Own => tr!("main.edit.own_field"),
            Self::File => tr!("main.edit.file"),
        }
    }
}

// ------------------------------------------------------- new entries --

impl Ed<'_> {
    /// A secret of a card: hidden like a password, and nobody rolls it.
    pub fn card_secret(&self, id: &'static str, name: SharedString) -> PasswordField {
        PasswordField::new(id, name, self.shape)
            .number()
            .on_eye(|_, _, _| {})
            .on_edit(|_, _| {})
            .on_replace(|_, _, _| {})
    }
}

// ------------------------------------------------ an entry that exists --

impl Ed<'_> {
    pub fn code_field(&self, key: &str) -> EditField {
        let name = tr!("main.edit.one_time_code");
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
        let code = tr!("main.edit.one_time_code");
        let until = tr!("main.facts.valid_until");
        let tags = tr!("main.edit.tags");
        let own = tr!("main.edit.own_field");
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
            .child(
                EditLine::new(shape, code)
                    .field(key)
                    .under(EditNote::new("code-says", tr!("main.edit.key_found"))),
            )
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
        let name = tr!("main.edit.file");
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
        let name = tr!("main.edit.file");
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
}

/// Why nothing was saved, and what becomes of the changes.
pub fn failed_says(tries_again: bool) -> SharedString {
    let why = tr!("main.edit.not_saved", reason = tr!("main.edit.no_room"));
    let then = if tries_again {
        tr!("main.edit.keeps_trying")
    } else {
        tr!("main.edit.still_here")
    };
    format!("{why} {then}").into()
}

// ----------------------------------------------------------- systems --

impl Ed<'_> {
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

    pub fn other_version(&self) -> OtherVersion {
        OtherVersion::new(
            "other",
            self.shape,
            tr!("main.edit.other_from", time = "10:41"),
            tr!("main.field.password"),
            QuietVerb::new("take", tr!("main.edit.take_this_one")).on_click(|_, _, _| {}),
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
