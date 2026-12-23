//! What hardly fits: names, labels and words at their longest, in the parts
//! that have the least room for them.
//!
//! A vault holds what somebody typed: a name of sixty characters, an empty
//! one, one of emoji, one in Arabic, a field with a label of their own. This
//! page puts them into every part of the main window, the entry at the widths
//! where it gives something up. Nothing here may lie on something else, and
//! nothing may be cut without a tooltip that has all of it.

use ferrispass::ui::ds::components::main_window::*;
use gpui::Stateful;

use super::*;

/// The widths of the entry this page shows, in points of the text: each is
/// just above or well inside a step at which the entry gives something up.
pub const WIDTHS: [f32; 4] = [350., 521., 551., 601.];

/// Sixty characters, the longest name of a vault the app shows whole.
const LONG: &str = "Musterhandel Verwaltungsgesellschaft mbH und Co. KG Nordwest";

/// "The main bank account of the world trading company", in Arabic.
const ARABIC: &str = "حساب البنك الرئيسي للشركة العالمية للتجارة";

/// A family and a house, each more than one character to a computer.
const EMOJI: &str = "👨‍👩‍👧‍👦👨‍👩‍👧‍👦👨‍👩‍👧‍👦🏡";

const HOST: &str = "nhp-ascs-lb.prod.rechenzentrum-nord.nordhafen.example";

/// Every name of this page, with what it is.
const NAMES: [(&str, &str); 4] = [
    ("sixty characters", LONG),
    ("Arabic", ARABIC),
    ("emoji", EMOJI),
    ("no name", ""),
];

fn quality() -> SharedString {
    say("Qualitätssicherung", "Quality assurance")
}

fn row(id: String, name: &'static str, second: &'static str) -> EntryRow {
    let parts = RowParts::new("Login", if name.is_empty() { "-" } else { name })
        .user(second)
        .vault(team());
    let row = EntryRow::new(
        SharedString::from(id),
        EntryTile::new(FpIcon::Key),
        name,
        RowName::new(parts),
    )
    .on_click(|_, _, _| {});
    if second.is_empty() {
        row
    } else {
        row.second(second)
    }
}

/// The list with its head, `width` pixels wide, in pieces under captions.
pub fn list(samples: &Samples, width: f32, cx: &App) -> Div {
    let mail = "nathalie.weissenberger-extern@nordhafen.example";
    let long_vault = "Gemeinschaftstresor_Hauptverwaltung";
    let vault = || RowWord::Vault(VaultMark::own(), long_vault.into());
    let due = || RowWord::Due(say("läuft in 8 Tagen ab", "expires in 8 days"));
    let mut rows: Vec<(String, EntryRow)> = Vec::new();
    for (what, name) in NAMES {
        rows.push((what.into(), row(format!("a-{what}"), name, mail)));
        rows.push((
            format!("{what}, in a vault with a long name"),
            row(format!("b-{what}"), name, "N.WEISS").word(vault()),
        ));
        rows.push((
            format!("{what}, compact"),
            row(format!("c-{what}"), name, mail).compact(true),
        ));
    }
    rows.push((
        "a long name with a role, expires".into(),
        row("d".into(), LONG, mail)
            .role(quality(), true)
            .word(due()),
    ));
    rows.push((
        "compact with a role and a word".into(),
        row("e".into(), LONG, mail)
            .role(quality(), true)
            .word(due())
            .compact(true),
    ));
    rows.push((
        "a found word, compact".into(),
        row("f".into(), "MWP 100", mail)
            .marked(Some(9..22))
            .compact(true),
    ));
    rows.push((
        "nothing but a word".into(),
        row("g".into(), "MWP 100", "").word(due()),
    ));
    let marks = |names: &[&'static str]| {
        Voice::Legend(
            names
                .iter()
                .enumerate()
                .map(|(at, name)| {
                    let mark = if at == 0 {
                        VaultMark::own()
                    } else {
                        team_mark(cx)
                    };
                    (mark, format!("{name} {}", 12 * (at + 1)).into())
                })
                .collect(),
        )
    };
    let head = |id: &'static str, name: &'static str| {
        ListHead::new(id, name)
            .count(10_214)
            .pick(all_kinds("pick"))
    };
    let kinds_long = |id: &'static str, chosen| {
        kinds(
            id,
            [
                (say("Zahlungskarten", "Payment cards"), 10_000),
                (say("Zugangsdaten", "Credentials"), 10_214),
                (say("Fernzugang", "Remote access"), 120),
            ],
            chosen,
        )
    };
    let sticky = |id: &'static str, compact: bool| {
        div()
            .relative()
            .h(u(80.))
            .overflow_hidden()
            .px(px(dimension::SPACE_8))
            .child(row(format!("{id}-1"), LONG, mail).compact(compact))
            .child(row(format!("{id}-2"), LONG, mail).compact(compact))
            .child(GroupHead::new(LONG).compact(compact).sticks())
    };
    let inside = |name: String, part: Div| {
        div()
            .flex()
            .flex_col()
            .gap(u(dimension::SPACE_4))
            .pb(u(dimension::SPACE_12))
            .child(div().px(px(16.)).child(caption(name)))
            .child(part)
    };
    let whole = |name: &str, part: AnyElement| inside(name.into(), div().child(part));
    on(cx.ds().colors.bg_window.hsla, width, 0.)
        .py(px(dimension::SPACE_16))
        .child(whole(
            "searched",
            ListZone::new(search("hard-search", &samples.searched))
                .plus(plus("hard-plus"))
                .into_any_element(),
        ))
        .child(whole(
            "a head with a long name and many vaults",
            head("h1", LONG)
                .voice(marks(&[
                    "Persönlich",
                    "Team Beratung",
                    "Gemeinschaftstresor",
                    "Hauptverwaltung",
                    "Vertrieb Nord",
                    "Archiv",
                ]))
                .into_any_element(),
        ))
        .child(whole(
            "one vault with a long name",
            head("h2", ARABIC)
                .voice(marks(&[LONG, long_vault]))
                .into_any_element(),
        ))
        .child(whole(
            "news",
            head("h3", EMOJI)
                .voice(Voice::News(
                    say(
                        "214 neu und 18 geändert seit gestern, 9:10",
                        "214 new and 18 changed since yesterday, 9:10",
                    ),
                    Some(Box::new(
                        QuietVerb::new("show-new", say("Alle zeigen", "Show all"))
                            .on_click(|_, _, _| {}),
                    )),
                ))
                .into_any_element(),
        ))
        .child(whole("kinds", kinds_long("h4", 0).into_any_element()))
        .child(whole(
            "the second kind chosen",
            kinds_long("h5", 1).into_any_element(),
        ))
        .child(whole("sticking", sticky("s1", false).into_any_element()))
        .child(whole(
            "sticking, compact",
            sticky("s2", true).into_any_element(),
        ))
        .children(
            rows.into_iter()
                .map(|(name, row)| inside(name, div().px(px(dimension::SPACE_8)).child(row))),
        )
}

/// The sidebar's rows, in the width the sidebar has.
pub fn places(cx: &App) -> Div {
    let place = |id: String, name: &'static str| {
        PlaceRow::new(
            SharedString::from(id),
            if name.is_empty() { "-" } else { name },
        )
        .glyph(FpIcon::Folder)
        .on_open(|_, _, _| {})
    };
    let mut rows = Vec::new();
    for (what, name) in NAMES {
        rows.push((what, place(format!("a-{what}"), name).count(10_214)));
    }
    rows.push((
        "a vault that needs somebody",
        PlaceRow::new("vault", LONG)
            .vault(team_mark(cx))
            .words(say("3 Hinweise", "3 notices"))
            .attention(say("Anmelden nötig", "Sign-in needed")),
    ));
    rows.push((
        "long words at the end",
        place("long-end".into(), LONG)
            .words(say(
                "Anmeldung nötig, seit gestern",
                "Sign-in needed, since yesterday",
            ))
            .unfolded(true, |_, _, _| {}),
    ));
    for (what, depth) in [("four deep", 4), ("eight deep", 8), ("twenty deep", 20)] {
        rows.push((
            what,
            place(what.into(), "Nordhafen Logistik")
                .depth(depth)
                .count(12)
                .unfolded(false, |_, _, _| {}),
        ));
    }
    let sync = SyncLine::new(
        "sync",
        SyncState::SignInNeeded,
        say(
            "Anmelden nötig, zuletzt gestern, 10:42",
            "Sign-in needed, last yesterday, 10:42",
        ),
    )
    .on_click(|_, _, _| {});
    let foot = div()
        .flex()
        .items_center()
        .gap(u(dimension::SPACE_2))
        .child(sync)
        .child(lock("hard-lock", cx).on(Underlay::Ground));
    let zone = PlaceZone::new("zone", "Places", cx.focus_handle())
        .group(LONG, [place("z1".into(), "Nordhafen")])
        .group(ARABIC, [place("z2".into(), "Nordhafen")]);
    on(cx.ds().colors.ground_bg.hsla, 224., 8.)
        .children(
            rows.into_iter()
                .map(|(name, row)| ground_part(name, row, cx)),
        )
        .child(ground_part("the line of the sync", foot, cx))
        .child(ground_part("groups", zone, cx))
}

fn long_verb(id: &'static str) -> QuietVerb {
    QuietVerb::new(
        id,
        say(
            "Im Browser öffnen und eintippen",
            "Open in the browser and type",
        ),
    )
    .short(say("Eintippen", "Type in"))
    .on_click(|_, _, _| {})
}

fn hard_copy(line: FieldLine) -> FieldLine {
    line.copied(
        say("Kopiert, noch 107 s übrig", "Copied, another 107 s left"),
        say("noch 107 s", "107 s left"),
        copied_says(),
    )
    .on_clear(say("Jetzt löschen", "Clear now"), |_, _, _| {})
}

/// Everything about an entry, `width` points wide.
pub fn entry(samples: &Samples, width: f32, cx: &App) -> Stateful<Div> {
    let size = cx.ds().text_size;
    let pixels = width * size / 13.;
    let shape = EntryShape::for_width(px(pixels), px(size));
    let recovery = say("Wiederherstellungsschlüssel", "Recovery key of the account");
    let own_label = "Kundennummer (Rechnung) Bremerhaven";
    let titles = NAMES.into_iter().enumerate().map(|(at, (what, name))| {
        part(
            what,
            EntryTitle::new(("title", at), shape, EntryTile::new(FpIcon::Key), name)
                .what(say("Fernzugang", "Remote access"))
                .place(name)
                .who(VaultMark::own(), LONG),
        )
    });
    let first = |id| {
        FirstStep::new(
            id,
            shape,
            say("Erst verbinden", "Connect first"),
            LONG,
            "open",
        )
        .on_open(|_, _, _| {})
    };
    let copy_first = Tool::new("copy-first", FpIcon::Copy, "Copy").on_click(|_, _, _| {});
    let action = |id| {
        MainAction::new(
            id,
            shape,
            say(
                "In Produktionssystem Buchhaltung Bremerhaven anmelden",
                "Sign in to the production system Bookkeeping Bremerhaven",
            ),
        )
        .on_click(|_, _, _| {})
    };
    let shown = || Zeroizing::new("gallery-9Qz!2026 gallery-9Qz!2026".to_string());
    let role =
        |word: SharedString, names: &[&'static str]| SystemRole::new(word, stops(names, "NHP 100"));
    let values = vec![
        part(
            "values",
            div()
                .child(FieldLine::text("v1", shape, own_label, LONG).on_copy("Copy", |_, _, _| {}))
                .child(
                    FieldLine::text("v2", shape, recovery.clone(), ARABIC)
                        .on_copy("Copy", |_, _, _| {}),
                )
                .child(
                    FieldLine::identifier("v3", shape, "Rechnungsempfängerkennzeichen", HOST)
                        .on_copy("Copy", |_, _, _| {}),
                ),
        ),
        part(
            "a secret, copied",
            hard_copy(password_line("v4", shape)).ringed(true),
        ),
        part(
            "a secret, shown and copied",
            hard_copy(password_line("v5", shape).revealed(shown())),
        ),
        part(
            "a code, copied and cleared",
            div().child(hard_copy(code_line("v6", shape, 18))).child(
                code_line("v7", shape, 18).cleared(
                    say("Zwischenablage geleert", "Clipboard was cleared"),
                    copied_says(),
                ),
            ),
        ),
        part(
            "systems",
            div()
                .child(SystemLine::new(
                    "v8",
                    shape,
                    say("Systemlandschaft", "System landscape"),
                    [
                        role(Role::Development.word(), &["NHD 100"]),
                        role(quality(), &["NHQ 100"]),
                        role(Role::Production.word(), &["NHP 100"]).production(true),
                    ],
                ))
                .child(SystemLine::new(
                    "v9",
                    shape,
                    say("Führt zu", "Leads to"),
                    [
                        role(
                            Role::Development.word(),
                            &["ERP Entwicklungssystem Nordhafen"],
                        ),
                        role(quality(), &["ERP Qualitätssystem Nordhafen", "NHQ 100"]),
                        role(Role::Production.word(), &["ERP Produktivsystem Nordhafen"])
                            .production(true),
                    ],
                )),
        ),
        part(
            "facts",
            div()
                .child(Facts::new(
                    "v10",
                    shape,
                    [
                        Fact::identifier("Systemlandschaftsverzeichnis", HOST),
                        Fact::new(own_label, LONG),
                    ],
                ))
                .child(Facts::new(
                    "v11",
                    shape,
                    [Fact::new(
                        say("Geändert", "Changed"),
                        say("23. Dezember 2026, 15:31", "December 23, 2026, 15:31"),
                    )
                    .verb(
                        QuietVerb::new(
                            "versions",
                            say("124 frühere Versionen", "124 earlier versions"),
                        )
                        .leads_on()
                        .on_click(|_, _, _| {}),
                    )],
                ))
                .child(NoteText::notes("v12", shape, recovery, &notes())),
        ),
    ];
    on(cx.ds().colors.bg_entry.hsla, pixels, shape.margin())
        .id(("hard-entry", width as usize))
        .children(titles)
        .children([
            part(
                "a notice",
                Notice::new(
                    "notice",
                    shape,
                    NoticeTone::Attention,
                    FpIcon::Clock,
                    say(
                        "Das Passwort läuft in 8 Tagen ab, danach kann es nur die Basis ändern",
                        "The password expires in 8 days, after that only the admins can change it",
                    ),
                )
                .verb(long_verb("notice-verb")),
            ),
            part(
                "first step",
                first("first")
                    .verb(long_verb("first-verb"))
                    .copy(copy_first),
            ),
            part(
                "first step, done",
                first("first-done").said(say(
                    "An GlobalProtect übergeben, 10:43",
                    "Handed to GlobalProtect, 10:43",
                )),
            ),
            part(
                "main action",
                action("action").second(long_verb("action-verb").keys("shift-enter")),
            ),
        ])
        .children(values)
        .children(hard_editor(samples, shape, cx))
}

fn hard_editor(samples: &Samples, shape: EntryShape, cx: &App) -> Vec<Div> {
    let field = |id: &'static str, name: SharedString, state| {
        EditField::new(id, shape, name, state).identifier()
    };
    let client = say("Mandant", "SAP client");
    let number = say("Systemnummer", "System number");
    let password_field = HiddenField::new("edit-password", shape, password())
        .tool(Tool::new("show", FpIcon::Eye, "Show").on_click(|_, _, _| {}))
        .verb(QuietVerb::new("roll", say("Neu erzeugen", "Make a new one")).on_click(|_, _, _| {}))
        .on_start(|_, _, _| {});
    let rolled = HiddenField::new("edit-rolled", shape, password())
        .verb(
            QuietVerb::new("roll-2", say("Würfeln", "Roll"))
                .icon(FpIcon::Dice)
                .keys("cmd-r")
                .on_click(|_, _, _| {}),
        )
        .on_start(|_, _, _| {});
    vec![
        part(
            "the bar",
            EditBar::new(
                "bar",
                shape,
                say(
                    "Dreiundzwanzig Änderungen, noch nicht gesichert",
                    "Twenty-three changes, not saved yet",
                ),
                say("Dreiundzwanzig Änderungen", "Twenty-three changes"),
                cancel(),
                save(),
            ),
        ),
        part(
            "the question on leaving",
            EditBar::asks(
                "asks",
                shape,
                say("Änderungen vorher sichern?", "Save your changes first?"),
                QuietVerb::new("discard", say("Verwerfen", "Discard")).on_click(|_, _, _| {}),
                QuietVerb::new("keep", say("Weiterbearbeiten", "Keep editing"))
                    .on_click(|_, _, _| {}),
                save(),
            ),
        ),
        part(
            "the editor",
            div()
                .child(
                    EditTitle::new(
                        shape,
                        EntryTile::new(FpIcon::Key),
                        EditField::new("edit-title", shape, "Name", &samples.title),
                    )
                    .pick(
                        SelectField::new("edit-role", shape, say("Rolle", "Role"), quality())
                            .production(true)
                            .on_open(|_, _, _| {}),
                    )
                    .pick(
                        SelectField::new("edit-folder", shape, say("Ordner", "Folder"), LONG)
                            .on_open(|_, _, _| {}),
                    ),
                )
                .child(EditNote::scope("scope", shape, team_mark(cx), LONG))
                .child(
                    EditLine::new(shape, "SID")
                        .field(field("sid", "SID".into(), &samples.sid).width(64.))
                        .label(client.clone(), false)
                        .field(field("client", client, &samples.client).width(60.))
                        .label(number.clone(), true)
                        .field(field("number", number, &samples.number).width(52.)),
                )
                .child(
                    EditLine::new(
                        shape,
                        say("Wiederherstellungsschlüssel", "Recovery key of the account"),
                    )
                    .changed(true)
                    .field(password_field),
                )
                .child(
                    EditLine::new(shape, "Rechnungsempfängerkennzeichen")
                        .opens_part()
                        .field(rolled),
                )
                .child(MoreFields::new(
                    shape,
                    QuietVerb::new(
                        "more",
                        say("Weitere Felder hinzufügen", "Add more fields to the entry"),
                    )
                    .short(say("Weitere Felder", "More fields"))
                    .on_click(|_, _, _| {}),
                    say(
                        "Gültig bis, Schlagwörter, Einmalcode, Anhänge, eigene Felder",
                        "Valid until, tags, one-time code, attachments, own fields",
                    ),
                )),
        ),
    ]
}

/// The page: the list at its narrowest and the sidebar, then the entry at
/// each of [`WIDTHS`].
pub fn page(samples: &Samples, cx: &App) -> Div {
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
                .child(list(samples, LIST_MIN, cx))
                .child(places(cx)),
        )
        .child(across().children(WIDTHS.map(|width| entry(samples, width, cx))))
}
