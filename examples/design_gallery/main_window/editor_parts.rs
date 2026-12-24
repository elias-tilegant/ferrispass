//! The parts of the editor, each in every state, in a wide and in a narrow
//! entry.
//!
//! A list that hangs under a word lies over what follows, so a part with an
//! open one has room under it here.

use ferrispass::tr;
use ferrispass::ui::ds::components::main_window::{
    EditField, EditLine, EditNote, EditTitle, KindWords, KindsOpen, PasswordField, PlaceList,
    PlaceWord, RuleKind, RuleList, SaysRoom, SelectField,
};

use super::editor::{Add, Ed, Kind, Rolled, Uses, failed_says, file_stays, only_here, open_step};
use super::*;

/// The page: what is around the fields, the fields, and the password, in a
/// wide entry and in a narrow one.
pub fn page(wide: &Samples, narrow: &Samples, cx: &App) -> Div {
    let entry = cx.ds().colors.bg_entry.hsla;
    let columns = [
        (wide, EntryShape::default(), 644., 32.),
        (narrow, EntryShape::of(EntryStep::Narrow), 360., 20.),
    ];
    type Parts = fn(&Ed) -> Vec<Div>;
    let rows: [(&str, Parts); 4] = [
        ("around", around_the_fields),
        ("lists", lists),
        ("fields", fields),
        ("password", passwords),
    ];
    div()
        .flex()
        .flex_col()
        .gap(u(dimension::SPACE_24))
        .children(rows.map(|(name, parts)| {
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(u(dimension::SPACE_24))
                .children(columns.map(|(samples, shape, width, padding)| {
                    let ed = Ed {
                        samples,
                        shape,
                        room: HangRoom::default(),
                        cx,
                    };
                    on(entry, width, padding)
                        .id((name, width as usize))
                        .children(parts(&ed))
                }))
        }))
}

/// A part with a list under it that needs `points` of room.
fn with_room(name: &'static str, element: impl IntoElement, points: f32) -> Div {
    part(name, div().h(u(points)).child(element))
}

/// The head of an entry: the field of the name reaches up, to the caption.
pub fn head(title: EditTitle) -> Div {
    div().pt(u(dimension::SPACE_12)).child(title)
}

/// The head of an entry with these words in it: their lists hang from the axis
/// and may reach back over the tile.
fn head_with(ed: &Ed, kinds: KindWords, place: PlaceWord) -> Div {
    let tile = EntryTile::new(FpIcon::TypeWeb);
    head(
        EditTitle::new(ed.shape, tile, ed.name("city-name"))
            .kind(kinds)
            .place(place),
    )
}

fn home() -> Option<SharedString> {
    Some(say("Zuhause", "Home"))
}

fn around_the_fields(ed: &Ed) -> Vec<Div> {
    let shape = ed.shape;
    let login = || EntryTile::new(FpIcon::TypeWeb);
    let kinds = || ed.kinds(Uses::Private, Kind::Web).of_entry();
    let missing = |fields: &[SharedString]| {
        fields
            .iter()
            .fold(ed.says(SaysRoom::Action), |says, field| {
                says.missing(field.clone(), |_, _, _| {})
            })
    };
    let number = say("Systemnummer", "system number");
    let applies = tr!("main.edit.applies_to", vault = team());
    let elsewhere = tr!(
        "main.edit.changed_elsewhere",
        when = say("heute um 10:41", "today at 10:41")
    );
    vec![
        part("the bar", ed.bar(1)),
        part("nothing changed", ed.bar_at_rest()),
        part("a new entry without a name", ed.bar_new(false)),
        part("the question on leaving", ed.bar_asks()),
        part("saving failed", ed.bar_failed(2)),
        part(
            "a new entry",
            head(
                EditTitle::new(shape, login(), ed.name("new-name"))
                    .kind(ed.kinds(Uses::Private, Kind::Web))
                    .place(ed.place(None, false)),
            ),
        ),
        part(
            "an entry that exists",
            head_with(ed, kinds(), ed.place(home(), false)),
        ),
        part(
            "name, kind and place changed",
            head(
                EditTitle::new(
                    shape,
                    login(),
                    ed.name("city-name").on_undo(|_, _, _| {}).ringed(true),
                )
                .kind(
                    ed.kinds(Uses::Private, Kind::Web)
                        .of_entry()
                        .on_undo(|_, _, _| {}),
                )
                .place(ed.place(home(), false).on_undo(|_, _, _| {})),
            ),
        ),
        part(
            "keyboard focus on the kinds",
            head_with(
                ed,
                ed.kinds(Uses::Private, Kind::Note).ringed(true),
                ed.place(home(), false),
            ),
        ),
        part(
            "keyboard focus on the place",
            head_with(ed, kinds(), ed.place(home(), false).ringed(true)),
        ),
        part("whom it reaches", ed.says(SaysRoom::Action).note(applies)),
        part("what is missing", missing(std::slice::from_ref(&number))),
        part(
            "more that is missing",
            missing(&[number, "Server".into(), say("Passwort", "password")]),
        ),
        part(
            "changed elsewhere",
            ed.says(SaysRoom::Action).elsewhere(elsewhere),
        ),
        part(
            "why it failed",
            ed.says(SaysRoom::Action).failed(failed_says(false)),
        ),
        part("what can be added", ed.adds(&Add::ALL)),
        part(
            "after a rolled password",
            open_step(shape, tr!("main.password.now_website")),
        ),
        part("after closing on a failed save", only_here(shape)),
    ]
}

fn lists(ed: &Ed) -> Vec<Div> {
    let more = |uses| {
        let open = KindsOpen { at: 0, all: false };
        let kinds = ed.kinds(uses, Kind::Web).open(Some(open));
        head_with(ed, kinds, ed.place(home(), false))
    };
    let kinds = |uses, all| {
        let kinds = ed.kinds(uses, Kind::Web).of_entry();
        let kinds = kinds.open(Some(KindsOpen { at: 0, all }));
        head_with(ed, kinds, ed.place(home(), false))
    };
    let place = |folder: SharedString, team_vault, list: PlaceList| {
        let kinds = ed.kinds(Uses::Private, Kind::Web).of_entry();
        let place = ed.place(Some(folder), team_vault).open(Some(list));
        head_with(ed, kinds, place)
    };
    vec![
        with_room("more kinds", more(Uses::Private), 350.),
        with_room("more kinds at work", more(Uses::Work), 350.),
        with_room("the kinds of an entry", kinds(Uses::Private, false), 280.),
        with_room("all of them", kinds(Uses::Private, true), 340.),
        with_room(
            "a few folders",
            place(say("Zuhause", "Home"), false, ed.few_folders()),
            280.,
        ),
        with_room(
            "many folders",
            place(CUSTOMER.into(), true, ed.many_folders()),
            480.,
        ),
        with_room(
            "what the search found",
            place(CUSTOMER.into(), true, ed.found_folders()),
            310.,
        ),
    ]
}

fn fields(ed: &Ed) -> Vec<Div> {
    let shape = ed.shape;
    let line = |field: EditField| EditLine::new(shape, user()).field(field);
    let text = |id| ed.text(id, user(), "mail");
    let role = || tr!("main.edit.role");
    let pick = |id| {
        SelectField::new(id, role(), Role::Development.word())
            .width(150.)
            .on_open(|_, _, _| {})
    };
    let role_line = |field: SelectField| EditLine::new(shape, role()).field(field);
    let code = tr!("main.edit.one_time_code");
    let wrong = EditLine::new(shape, code)
        .field(ed.code_field("city-wrong-code").wrong(true))
        .under(EditNote::wrong(
            "wrong-says",
            tr!("main.edit.key_is_a_code"),
        ));
    vec![
        part("a field", line(text("f1"))),
        part("somebody types in it", line(text("f2").ringed(true))),
        part("changed", line(text("f3").on_undo(|_, _, _| {}))),
        part("empty", line(ed.text("f4", user(), "new-user"))),
        part("a wrong value", wrong),
        part(
            "typing in a wrong one",
            line(text("f5").wrong(true).ringed(true)),
        ),
        part("a pick", role_line(pick("f6"))),
        part(
            "production, changed",
            role_line(
                SelectField::new("f7", role(), Role::Production.word())
                    .production(true)
                    .width(150.)
                    .on_undo(|_, _, _| {})
                    .on_open(|_, _, _| {}),
            ),
        ),
        part("keyboard focus", role_line(pick("f8").ringed(true))),
        part("everything that can be added", ed.city_fields()),
        part("the only file is removed", ed.no_file()),
        part(
            "one of the files is removed",
            ed.file(false)
                .under(EditNote::new("file-says", file_stays())),
        ),
        part("the notes", ed.notes("city")),
        part("the notes, changed", ed.notes("city-more")),
    ]
}

fn passwords(ed: &Ed) -> Vec<Div> {
    let then = || tr!("main.password.then_website");
    let field = || ed.password_field();
    let easy = || {
        let list = RuleList::new(RuleKind::EasyToType, 16, 1)
            .between(4, 64)
            .says(
                tr!(
                    "main.password.made_of.easy_to_type",
                    strength = tr!("main.password.strength.medium"),
                    count = 16
                ),
                None,
            );
        field()
            .revealed(Zeroizing::new("hkma 7wpe 3tqx 9bnr".into()), true)
            .rule(Some(list))
    };
    let number = || ed.card_secret("card-number", tr!("main.edit.card_number"));
    let shown = |digits: &str| number().revealed(Zeroizing::new(digits.into()), false);
    let card =
        |field: PasswordField| EditLine::new(ed.shape, tr!("main.edit.card_number")).field(field);
    let ruled = |rolled: Rolled| {
        field()
            .revealed(rolled.secret(), rolled == Rolled::Words)
            .rule(Some(rolled.rule()))
    };
    vec![
        part("empty", ed.password(ed.password_empty())),
        part(
            "empty, somebody types",
            ed.password(ed.password_empty().ringed(true)),
        ),
        part("hidden", ed.password(field())),
        part(
            "somebody goes into it: all of it is selected",
            ed.password(field().ringed(true)),
        ),
        part(
            "rolled",
            ed.password(field().on_undo(|_, _, _| {}).roll_ringed(true))
                .under(ed.rolled_says(Rolled::Mixed, then(), false)),
        ),
        part(
            "rolled and shown",
            ed.password(
                field()
                    .revealed(Rolled::Mixed.secret(), false)
                    .on_undo(|_, _, _| {}),
            ),
        ),
        part(
            "made of words",
            ed.password(field().revealed(Rolled::Words.secret(), true)),
        ),
        part(
            "the vault keeps no earlier versions",
            ed.password(field().on_undo(|_, _, _| {}))
                .under(EditNote::hint("old-says", tr!("main.password.old_is_gone"))),
        ),
        part(
            "another one was saved elsewhere",
            ed.password(field().on_undo(|_, _, _| {}))
                .under(ed.other_version())
                .under(EditNote::new("other-says", tr!("main.edit.yours_applies"))),
        ),
        part("the number of a card", card(number())),
        part("shown, in groups of four", card(shown("0000111122223333"))),
        part(
            "the one of a library card, as it was typed",
            card(shown("B-4471 7209")),
        ),
        part(
            "the other one shown",
            ed.password(field().on_undo(|_, _, _| {}))
                .under(ed.other_version().revealed(Rolled::Mixed.secret(), false)),
        ),
        with_room("the rule: mixed", ed.password(ruled(Rolled::Mixed)), 330.),
        with_room("easy to type", ed.password(easy()), 300.),
        with_room("words", ed.password(ruled(Rolled::Words)), 300.),
        with_room("digits", ed.password(ruled(Rolled::Digits)), 320.),
        with_room(
            "for the entry of an SAP system",
            ed.password(ruled(Rolled::SapGui)),
            360.,
        ),
    ]
}
