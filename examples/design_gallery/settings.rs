//! The parts of the settings window: two pages put together from them, and
//! then each part in every state.
//!
//! The controls work: what somebody chooses here holds until the gallery
//! closes. What the settings say comes from `locales/`, and the rest are
//! samples in German and in English.

use std::cell::Cell;
use std::rc::Rc;

use ferrispass::ui::ds::ActiveTokens as _;
use ferrispass::ui::ds::components::main_window::{QuietVerb, VaultMark};
use ferrispass::ui::ds::components::settings::{
    ColorDots, KeyCaps, LookPicker, NoteSign, OptionControl, OptionGroup, OptionPage, OptionRow,
    Pick, PickSentence, Question, Recorder, RecorderShows, RowNote, RowSign, Segments, Toggle,
};
use ferrispass::ui::ds::tokens::dimension;
use ferrispass::ui::ds::typography::u;
use ferrispass::{tp, tr};
use gpui::{
    App, Div, ElementId, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    ScrollHandle, SharedString, Styled as _, Window, div, px,
};

use crate::main_window::say;
use crate::pages::caption;

/// The sheet of the settings window, in points.
const SHEET: (f32, f32) = (584., 644.);

/// Where the copies of the vaults are.
const ICLOUD: &str = "iCloud Drive";

/// How wide the column of the options is, in points.
const COLUMN: f32 = 384.;

/// What somebody chose on this page, and where it is scrolled to.
pub struct Samples {
    look: Rc<Cell<usize>>,
    size: Rc<Cell<usize>>,
    list: Rc<Cell<usize>>,
    login: Rc<Cell<usize>>,
    icon: Rc<Cell<usize>>,
    often: Rc<Cell<usize>>,
    after: Rc<Cell<usize>>,
    counts: Rc<Cell<usize>>,
    color: Rc<Cell<usize>>,
    questions: [FocusHandle; 3],
    scroll: [ScrollHandle; 2],
}

impl Samples {
    pub fn new(cx: &mut App) -> Self {
        let at = |at| Rc::new(Cell::new(at));
        Self {
            look: at(0),
            size: at(0),
            list: at(0),
            login: at(1),
            icon: at(0),
            often: at(1),
            after: at(1),
            counts: at(0),
            color: at(0),
            questions: std::array::from_fn(|_| cx.focus_handle()),
            scroll: std::array::from_fn(|_| ScrollHandle::new()),
        }
    }
}

/// Keeps what somebody chooses.
fn keeps(value: &Rc<Cell<usize>>) -> impl Fn(usize, &mut Window, &mut App) + 'static {
    let value = value.clone();
    move |at, window, _| {
        value.set(at);
        window.refresh();
    }
}

fn toggle(id: &'static str, value: &Rc<Cell<usize>>) -> Toggle {
    let choose = keeps(value);
    Toggle::new(id, value.get() == 1)
        .on_flip(move |on, window, cx| choose(usize::from(on), window, cx))
}

fn verb(id: impl Into<ElementId>, label: SharedString) -> QuietVerb {
    QuietVerb::new(id, label).on_click(|_, _, _| {})
}

fn keys(keys: &[&'static str]) -> Vec<SharedString> {
    keys.iter().map(|key| SharedString::from(*key)).collect()
}

fn space() -> &'static str {
    if &*rust_i18n::locale() == "de" {
        "Leertaste"
    } else {
        "Space"
    }
}

fn looks(id: &'static str, samples: &Samples) -> LookPicker {
    LookPicker::new(
        id,
        tr!("app_settings.look.name"),
        [
            tr!("app_settings.look.system"),
            tr!("app_settings.look.light"),
            tr!("app_settings.look.dark"),
        ],
        samples.look.get(),
    )
    .on_choose(keeps(&samples.look))
}

fn sizes(id: &'static str, samples: &Samples) -> Segments {
    let labels = [
        tr!("app_settings.text_size.standard"),
        tr!("app_settings.text_size.large"),
    ];
    Segments::new(id, labels, samples.size.get()).on_choose(keeps(&samples.size))
}

fn often(id: &'static str, samples: &Samples) -> Pick {
    let labels = [
        say("alle 5 Minuten", "every 5 minutes"),
        say("alle 15 Minuten", "every 15 minutes"),
        say("jede Stunde", "every hour"),
        say("nie", "never"),
    ];
    Pick::new(id, labels, samples.often.get()).on_choose(keeps(&samples.often))
}

fn sentence(samples: &Samples) -> PickSentence {
    let after = [
        say("1 Minute", "1 minute"),
        say("4 Minuten", "4 minutes"),
        say("15 Minuten", "15 minutes"),
        say("1 Stunde", "1 hour"),
    ];
    let counts = [
        tr!("app_settings.locking.in_ferrispass"),
        tr!("app_settings.locking.on_the_mac"),
    ];
    PickSentence::new()
        .words(say("Nach", "After"))
        .pick(
            Pick::new("after", after, samples.after.get())
                .name(tr!("app_settings.locking.time_label"))
                .on_choose(keeps(&samples.after)),
        )
        .words(say("ohne Eingabe", "without input"))
        .pick(
            Pick::new("counts", counts, samples.counts.get())
                .name(tr!("app_settings.locking.where_label"))
                .on_choose(keeps(&samples.counts)),
        )
}

fn dots(id: &'static str, samples: &Samples, cx: &App) -> ColorDots {
    let colors = cx.ds().colors;
    let paints = [
        (say("Petrol", "Teal"), colors.team_teal.hsla),
        (say("Pflaume", "Plum"), colors.team_plum.hsla),
        (say("Moos", "Moss"), colors.team_moss.hsla),
        (say("Schiefer", "Slate"), colors.team_slate.hsla),
    ];
    ColorDots::new(id, paints, samples.color.get())
        .name(say("Farbe des Tresors", "Color of the vault"))
        .on_choose(keeps(&samples.color))
}

fn recorder(id: &'static str, shows: RecorderShows) -> Recorder {
    Recorder::new(id, shows, say("Kürzel ändern", "Change shortcut")).on_record(|_, _, _| {})
}

fn disconnects(id: &'static str, focus: &FocusHandle) -> Question {
    Question::new(
        id,
        focus,
        both(
            tr!("vault_settings.disconnect.stays", place = ICLOUD),
            tr!("vault_settings.disconnect.no_more"),
        ),
    )
    .verb(tr!("vault_settings.disconnect.do_it"), |_, _, _| {})
    .cancel(tr!("common.cancel"), |_, _, _| {})
}

/// The page about the look, as the window will have it.
fn general(samples: &Samples) -> OptionPage {
    let list_says = tr!("app_settings.list.about");
    OptionPage::new(
        "general",
        tr!("app_settings.page.general"),
        &samples.scroll[0],
    )
    .group(
        OptionGroup::new("looks", tr!("app_settings.group.look"))
            .part(looks("look", samples))
            .row(
                OptionRow::new("size", tr!("app_settings.text_size.name"))
                    .control(sizes("sizes", samples)),
            )
            .row(
                OptionRow::new("list", tr!("app_settings.list.name"))
                    .about(list_says)
                    .control(
                        Segments::new(
                            "lists",
                            [
                                tr!("app_settings.list.two_lines"),
                                tr!("app_settings.list.compact"),
                            ],
                            samples.list.get(),
                        )
                        .on_choose(keeps(&samples.list)),
                    ),
            ),
    )
    .group(
        OptionGroup::new("start", tr!("app_settings.group.start")).row(
            OptionRow::new("login", tr!("app_settings.login.name"))
                .about(tr!("app_settings.login.about"))
                .control(toggle("login", &samples.login)),
        ),
    )
    .group(
        OptionGroup::new("updates", tr!("app_settings.group.updates"))
            .row(
                OptionRow::new(
                    "version",
                    tr!("app_settings.updates.installed", version = "1.0"),
                )
                .about(both(
                    tr!(
                        "app_settings.updates.last",
                        when = tr!("app_settings.today", time = "10:42")
                    ),
                    tr!("app_settings.updates.nothing_newer"),
                ))
                .verb(verb("check", tr!("app_settings.updates.check"))),
            )
            .row(
                OptionRow::new("asks", tr!("app_settings.updates.at_launch"))
                    .about(tr!("app_settings.updates.at_launch_about"))
                    .control(toggle("asks", &samples.login)),
            ),
    )
}

/// Two sentences after each other.
fn both(first: SharedString, second: SharedString) -> SharedString {
    format!("{first} {second}").into()
}

/// The page of a vault while it asks before it disconnects.
fn vault(samples: &Samples, cx: &App) -> OptionPage {
    let mark = VaultMark::team(cx.ds().colors.team_teal.hsla);
    OptionPage::new("vault", say("Familie", "Family"), &samples.scroll[1])
        .under(Some(mark), say("187 Einträge", "187 entries"))
        .group(
            OptionGroup::new("sync", tr!("vault_settings.section.sync"))
                .row(
                    OptionRow::new("state", tr!("main.sync.up_to_date", time = "10:42"))
                        .sign(RowSign::Good)
                        .under(disconnects("parting", &samples.questions[0])),
                )
                .row(
                    OptionRow::new("often", tr!("vault_settings.often.name"))
                        .about(both(
                            tr!("vault_settings.often.at_once", place = ICLOUD),
                            tr!("vault_settings.often.every_vault"),
                        ))
                        .control(often("often", samples)),
                ),
        )
        .group(
            OptionGroup::new("password", tr!("vault_settings.section.password")).row(
                OptionRow::new("master", tr!("glossary.password.master"))
                    .about(tr!("vault_settings.password.about"))
                    .verb(verb("change", tr!("vault_settings.password.change"))),
            ),
        )
        .group(
            OptionGroup::new("color", say("Farbe", "Color")).row(
                OptionRow::new("dot", say("Punkt an jedem Eintrag", "Dot on every entry"))
                    .control(dots("paints", samples, cx)),
            ),
        )
        .group(
            OptionGroup::new("file", tr!("vault_settings.section.file")).row(
                OptionRow::new("where", say("Familie.kdbx", "Family.kdbx"))
                    .about(tr!(
                        "vault_settings.file.folder",
                        folder = say("Dokumente", "Documents")
                    ))
                    .verb(verb("finder", tr!("vault_settings.file.show"))),
            ),
        )
}

/// A row with one control that has a look of its own, as it says it.
fn stands(id: &'static str, name: &'static str, control: impl OptionControl) -> OptionRow {
    OptionRow::new(id, name).control(control)
}

fn switches(samples: &Samples) -> Vec<OptionRow> {
    let text = |id| toggle(id, &samples.icon);
    vec![
        stands("t1", "Works", text("t-works")),
        stands("t2", "On", Toggle::new("t-on", true).on_flip(|_, _, _| {})),
        stands("t3", "Focus", text("t-focus").ringed(true)),
        stands("t4", "Off for good", Toggle::new("t-off", false)),
        stands("t5", "On for good", Toggle::new("t-stuck", true)),
    ]
}

fn choices(samples: &Samples, cx: &App) -> Vec<OptionRow> {
    let two = || {
        [
            tr!("app_settings.text_size.standard"),
            tr!("app_settings.text_size.large"),
        ]
    };
    vec![
        stands("s1", "Segments", sizes("s-works", samples)),
        stands("s2", "Focus", sizes("s-focus", samples).ringed(true)),
        stands("s3", "Not available", Segments::new("s-off", two(), 0)),
        stands("p1", "Pick", often("p-works", samples)),
        stands("p2", "Focus", often("p-focus", samples).ringed(true)),
        stands("p3", "Not available", Pick::new("p-off", two(), 0)),
        stands("d1", "Dots", dots("d-works", samples, cx)),
        stands("d2", "Focus", dots("d-focus", samples, cx).ringed(true)),
        OptionRow::sentence("after", "Lock", sentence(samples))
            .about(tr!("app_settings.locking.in_ferrispass_about")),
    ]
}

fn shortcuts() -> Vec<OptionRow> {
    let remove = || say("Kürzel entfernen", "Remove shortcut");
    let whole = keys(&["⌃", "⌥", "⌘", "P"]);
    let named = keys(&["⇧", "⌘", space()]);
    let worked = say("⇧⌘Leertaste hat funktioniert.", "⇧⌘Space worked.");
    let taken = say(
        "⌘C kopiert in jedem Programm. Nimm noch ⌥ oder ⌃ dazu.",
        "⌘C copies in every app. Add ⌥ or ⌃.",
    );
    let again = say(
        "Es gilt weiter ⌃⌥⌘P. Esc bricht ab.",
        "⌃⌥⌘P is still your shortcut. Esc cancels.",
    );
    let holds =
        recorder("r-holds", RecorderShows::Keys(whole.clone())).on_remove(remove(), |_, _, _| {});
    let focus = recorder("r-focus", RecorderShows::Keys(whole.clone()))
        .on_remove(remove(), |_, _, _| {})
        .ringed(true);
    let listens = say("Neue Tasten drücken", "Press the new keys");
    let steps = [
        say("Benutzer", "User"),
        "⇥".into(),
        say("Passwort", "Password"),
        "⏎".into(),
    ];
    vec![
        stands("r1", "Holds", holds),
        stands("r2", "Focus", focus),
        stands(
            "r3",
            "Stays",
            recorder("r-stays", RecorderShows::Keys(whole)),
        ),
        stands(
            "r4",
            "None",
            recorder(
                "r-none",
                RecorderShows::Nothing(say("Kein Kürzel", "No shortcut")),
            ),
        ),
        stands(
            "r5",
            "Listens",
            recorder("r-listens", RecorderShows::Listening(listens)),
        ),
        stands(
            "r6",
            "Refused",
            recorder("r-refused", RecorderShows::Refused(keys(&["⌘", "C"]))),
        )
        .under(RowNote::new("n1", NoteSign::Bad, taken).then(again)),
        stands(
            "r7",
            "Worked",
            recorder("r-worked", RecorderShows::Keys(named)).on_remove(remove(), |_, _, _| {}),
        )
        .under(RowNote::new("n2", NoteSign::Good, worked)),
        OptionRow::new("order", say("Reihenfolge", "Order"))
            .verb(verb("order-change", say("Ändern …", "Change …")))
            .under(
                div()
                    .pt(u(dimension::SPACE_8))
                    .child(KeyCaps::new(steps).small()),
            ),
    ]
}

fn states(samples: &Samples) -> Vec<OptionRow> {
    let part = |id: &'static str| verb(id, tr!("vault_settings.sync.disconnect"));
    let cost = Question::new(
        "cost",
        &samples.questions[1],
        tr!(
            "vault_settings.cost.copy",
            place = ICLOUD,
            long = tp!("vault_settings.cost.seconds", 7)
        ),
    )
    .compare([
        (
            tr!("vault_settings.cost.here"),
            say(
                "Argon2id, 64 MiB, 10 Durchläufe, 4 Threads",
                "Argon2id, 64 MiB, 10 iterations, 4 threads",
            ),
        ),
        (
            tr!("vault_settings.cost.there"),
            say(
                "Argon2id, 256 MiB, 160 Durchläufe, 4 Threads",
                "Argon2id, 256 MiB, 160 iterations, 4 threads",
            ),
        ),
    ])
    .more(both(
        tr!("vault_settings.cost.yourself"),
        tr!("vault_settings.cost.leave_it"),
    ))
    .verb(tr!("vault_settings.cost.leave"), |_, _, _| {})
    .other(tr!("vault_settings.cost.accept"), |_, _, _| {});
    vec![
        OptionRow::new("a1", tr!("main.sync.up_to_date", time = "10:42"))
            .sign(RowSign::Good)
            .about(tr!("vault_settings.sync.icloud"))
            .quieter(part("a1-part"))
            .verb(verb("a1-now", tr!("vault_settings.sync.now"))),
        OptionRow::new("a2", tr!("vault_settings.sync.running"))
            .about(tr!(
                "vault_settings.sync.last",
                when = tr!("app_settings.today", time = "10:42")
            ))
            .quieter(part("a2-part")),
        OptionRow::new("a3", say("Erlaubnis fehlt noch", "Permission is missing"))
            .sign(RowSign::Attention)
            .about(say(
                "Schalte FerrisPass dort unter „Bedienungshilfen“ ein. Danach startest du es einmal neu.",
                "Turn on FerrisPass there under “Accessibility”. Then restart it once.",
            ))
            .verb(verb("a3-in", tr!("app_settings.system_settings")).leads_out()),
        OptionRow::new("a4", tr!("vault_settings.sync.decision"))
            .sign(RowSign::Decision)
            .quieter(part("a4-part"))
            .under(cost),
        OptionRow::new("a5", say("Version 1.1 wird geladen", "Getting version 1.1"))
            .about(say("Du kannst weiterarbeiten.", "You can keep working."))
            .doing(say("42 %", "42%")),
        OptionRow::new("a6", tr!("vault_settings.remove.name")).under(
            Question::new(
                "gone",
                &samples.questions[2],
                both(
                    tr!("vault_settings.remove.stays"),
                    tr!("vault_settings.remove.both"),
                ),
            )
            .verb(tr!("vault_settings.remove.do_it"), |_, _, _| {})
            .cancel(tr!("common.cancel"), |_, _, _| {})
            .ringed(true),
        ),
    ]
}

/// The gallery's page.
pub fn page(samples: &Samples, cx: &App) -> Div {
    let entry = cx.ds().colors.bg_entry.hsla;
    let sheet = |name: &'static str, page: OptionPage| {
        div()
            .flex()
            .flex_col()
            .gap(u(dimension::SPACE_4))
            .child(caption(name))
            .child(
                div()
                    .debug_selector(move || format!("gallery-settings-{name}"))
                    .flex_none()
                    .w(u(SHEET.0))
                    .h(u(SHEET.1))
                    .rounded(px(dimension::RADIUS_LG))
                    .bg(entry)
                    .child(page),
            )
    };
    let column = |name: &'static str, rows: Vec<OptionRow>| {
        div()
            .flex()
            .flex_col()
            .gap(u(dimension::SPACE_4))
            .child(caption(name))
            .child(
                div()
                    .debug_selector(move || format!("gallery-settings-{name}"))
                    .flex()
                    .flex_col()
                    .flex_none()
                    .p(u(dimension::SPACE_24))
                    .w(u(COLUMN + 2. * dimension::SPACE_24))
                    .rounded(px(dimension::RADIUS_LG))
                    .bg(entry)
                    .children(rows.into_iter().map(IntoElement::into_any_element)),
            )
    };
    let line = || {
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
            line()
                .child(sheet("app", general(samples)))
                .child(sheet("vault", vault(samples, cx))),
        )
        .child(
            line()
                .child(column("switches", switches(samples)))
                .child(column("choices", choices(samples, cx))),
        )
        .child(
            line()
                .child(column("shortcuts", shortcuts()))
                .child(column("states", states(samples))),
        )
}
