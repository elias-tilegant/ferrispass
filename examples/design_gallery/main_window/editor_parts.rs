//! The parts of the editor, each in every state, in a wide and in a narrow
//! entry.
//!
//! A list that hangs under a word lies over what follows, so a part with an
//! open one has room under it here.

use ferrispass::tr;
use ferrispass::ui::ds::components::main_window::{
    EditField, EditLine, EditNote, EditTitle, SelectField,
};

use super::editor::{Ed, file_stays};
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
    let rows: [(&str, Parts); 2] = [("around", around_the_fields), ("fields", fields)];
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
                    let ed = Ed { samples, shape, cx };
                    on(entry, width, padding)
                        .id((name, width as usize))
                        .children(parts(&ed))
                }))
        }))
}

/// The head of an entry: the field of the name reaches up, to the caption.
pub fn head(title: EditTitle) -> Div {
    div().pt(u(dimension::SPACE_12)).child(title)
}

/// The head of an entry with these words in it: their lists hang from the axis
/// and may reach back over the tile.
fn head_with(ed: &Ed) -> Div {
    let tile = EntryTile::new(FpIcon::TypeWeb);
    head(EditTitle::new(ed.shape, tile, ed.name("city-name")))
}

fn around_the_fields(ed: &Ed) -> Vec<Div> {
    let shape = ed.shape;
    let login = || EntryTile::new(FpIcon::TypeWeb);
    vec![
        part("the bar", ed.bar(1)),
        part("nothing changed", ed.bar_at_rest()),
        part("a new entry without a name", ed.bar_new(false)),
        part("the question on leaving", ed.bar_asks()),
        part("saving failed", ed.bar_failed(2)),
        part(
            "a new entry",
            head(EditTitle::new(shape, login(), ed.name("new-name"))),
        ),
        part("an entry that exists", head_with(ed)),
        part(
            "its name changed",
            head(EditTitle::new(
                shape,
                login(),
                ed.name("city-name").on_undo(|_, _, _| {}).ringed(true),
            )),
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
