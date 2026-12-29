//! The parts of the pages "Security" and "When someone leaves", put together
//! as the pages are: what is wrong with an entry, what to do first, a page
//! with nothing to do, and the steps after somebody has left.

use chrono::NaiveDate;
use ferrispass::i18n::fmt;
use ferrispass::ui::ds::components::main_window::*;
use ferrispass::ui::ds::components::security::*;
use ferrispass::{tp, tr};

use super::*;

/// What stands in the column of the entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    /// What to do first.
    Overview,
    /// The same with a locked vault and one that was not saved.
    Unchecked,
    /// Nothing to do.
    Calm,
    /// Nothing to do but what is hidden and what could not be checked.
    Rest,
    /// An expired password that others use as well.
    Expired,
    /// The same behind a VPN.
    Behind,
    /// One password in several places, for a website.
    Reused,
    /// The new password is on its way into the file.
    Saving,
    Saved,
    NotSaved,
    /// An expired entry without a password.
    Paper,
    /// When someone leaves: at work, before a day is chosen, and done.
    Leaving,
    NoDay,
    AllNew,
}

impl Scene {
    pub const ALL: [Self; 14] = [
        Self::Overview,
        Self::Unchecked,
        Self::Calm,
        Self::Rest,
        Self::Expired,
        Self::Behind,
        Self::Reused,
        Self::Saving,
        Self::Saved,
        Self::NotSaved,
        Self::Paper,
        Self::Leaving,
        Self::NoDay,
        Self::AllNew,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Unchecked => "unchecked",
            Self::Calm => "calm",
            Self::Rest => "rest",
            Self::Expired => "expired",
            Self::Behind => "behind",
            Self::Reused => "reused",
            Self::Saving => "saving",
            Self::Saved => "saved",
            Self::NotSaved => "notsaved",
            Self::Paper => "paper",
            Self::Leaving => "leaving",
            Self::NoDay => "noday",
            Self::AllNew => "allnew",
        }
    }
}

/// A field with a calendar for each scene and shape: one field stands in one
/// place.
pub struct Days([[Entity<DayField>; 3]; Scene::ALL.len()]);

impl Days {
    pub fn new(cx: &mut App) -> Self {
        Self(std::array::from_fn(|_| {
            std::array::from_fn(|_| cx.new(DayField::new))
        }))
    }

    pub fn of(&self, scene: Scene, shape: EntryShape) -> &Entity<DayField> {
        let step = usize::from(shape.narrow()) + usize::from(shape.stacked());
        &self.0[scene as usize][step]
    }
}

fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).expect("a date")
}

/// The sample of the design is from this day.
fn last_day() -> NaiveDate {
    date(2026, 11, 30)
}

fn today() -> NaiveDate {
    date(2026, 12, 23)
}

fn quiet(id: &'static str, words: SharedString) -> QuietVerb {
    QuietVerb::new(id, words).on_click(|_, _, _| {})
}

fn act(shape: EntryShape, words: SharedString) -> MainAction {
    MainAction::new("act", shape, words).on_click(|_, _, _| {})
}

fn not_checked(shape: EntryShape) -> SideNote {
    SideNote::new(
        "not-checked",
        shape,
        tr!("security.unchecked.title"),
        tr!("security.unchecked.stolen"),
    )
}

fn locked(shape: EntryShape, vault: &'static str) -> MarkedRow {
    MarkedRow::new(
        "locked",
        shape,
        RowMark::Sign(FpIcon::ChestShut),
        tr!("security.unchecked.locked", vault = vault),
        tr!("security.unchecked.locked_why"),
    )
    .verb(quiet("unlock", tr!("security.unchecked.unlock")))
}

fn not_saved(shape: EntryShape) -> MarkedRow {
    MarkedRow::new(
        "not-saved",
        shape,
        RowMark::Attention(FpIcon::StatusAttention),
        "Haushalt",
        why_not_saved(),
    )
}

fn why_not_saved() -> SharedString {
    let parts = [
        tr!("save.not_saved", why = tr!("save.why.not_written")),
        tr!("save.still_here"),
        tr!("save.next.keeps_trying"),
    ];
    parts.join(" ").into()
}

fn counts(shape: EntryShape) -> Tallies {
    let count = |number, name, why| Tally::new(number, name, why);
    Tallies::new(
        "counts",
        shape,
        [
            count(
                2,
                tr!("security.reason.expired.name"),
                tr!("security.reason.expired.why"),
            ),
            count(
                1,
                tr!("security.reason.expires_soon.name"),
                tr!("security.reason.expires_soon.why", days = 14),
            ),
            count(
                3,
                tr!("security.reason.reused.name"),
                tr!("security.reason.reused.why"),
            ),
            count(
                1,
                tr!("security.reason.guessable.name"),
                tr!("security.reason.guessable.why"),
            ),
        ],
    )
}

fn fine(id: &'static str, shape: EntryShape, title: SharedString, why: SharedString) -> MarkedRow {
    MarkedRow::new(id, shape, RowMark::Done, title, why)
}

fn nothing_expired(shape: EntryShape) -> MarkedRow {
    let why = tr!("security.calm.expired.why", days = 14);
    fine("expired", shape, tr!("security.calm.expired.title"), why)
}

fn nothing_easy(shape: EntryShape) -> MarkedRow {
    let why = tr!("security.calm.guessable.why");
    fine("easy", shape, tr!("security.calm.guessable.title"), why)
}

fn overview(samples: &super::Samples, shape: EntryShape, unchecked: bool) -> Vec<AnyElement> {
    let head = PageHead::new("title", shape, tr!("security.overview.title")).text(tp!(
        "security.overview.count",
        48,
        found = 7
    ));
    let first = First::new(
        "first",
        shape,
        tr!("security.overview.first"),
        samples.website(Site::Bank),
        say("Stadtbücherei", "City library"),
        tp!("main.notice.expired_since", 3),
        act(shape, tr!("security.overview.start")),
    );
    let mut parts = vec![head.into_any_element(), first.into_any_element()];
    if unchecked {
        parts.push(not_saved(shape).into_any_element());
        parts.push(locked(shape, "Team Hafen").into_any_element());
    }
    parts.push(counts(shape).into_any_element());
    parts.push(not_checked(shape).into_any_element());
    parts
}

fn nothing_left(shape: EntryShape, rest: bool) -> Vec<AnyElement> {
    let title = if rest {
        tr!("security.calm.nothing_else")
    } else {
        tr!("security.calm.nothing")
    };
    let head = PageHead::new("title", shape, title).text(tp!("security.calm.count", 48));
    let mut parts = vec![head.into_any_element()];
    if rest {
        parts.push(locked(shape, "Familie").into_any_element());
    }
    parts.push(nothing_expired(shape).into_any_element());
    let reused = if rest {
        MarkedRow::new(
            "reused",
            shape,
            RowMark::Sign(FpIcon::EyeOff),
            tr!("security.reason.reused.name"),
            tp!("security.hidden.notices", 1),
        )
        .verb(quiet("show", tr!("security.hidden.show")))
    } else {
        let why = tr!("security.calm.reused.why");
        fine("reused", shape, tr!("security.calm.reused.title"), why)
    };
    parts.push(reused.into_any_element());
    parts.push(nothing_easy(shape).into_any_element());
    parts.push(not_checked(shape).into_any_element());
    parts
}

fn step(number: usize, title: SharedString) -> AdviceStep {
    let spoken = tr!(
        "security.step.spoken",
        number = number,
        steps = 2,
        title = title
    );
    AdviceStep::new(("step", number), number, title, spoken)
}

fn enter_here(place: SharedString) -> AdviceStep {
    step(2, tr!("security.step.enter.title"))
        .why(tr!("security.step.enter.accepted_by", place = place))
}

/// The notice of a system that others use as well.
fn expired(shape: EntryShape, system: &'static str, behind: bool) -> Advice {
    let advice = Advice::new(
        "notice",
        shape,
        AdviceTone::Date,
        tp!("main.notice.expired_since", 3),
    )
    .why(tr!("security.notice.shared", vault = team()))
    .step(
        step(1, tr!("security.step.system.title", system = system))
            .verb(quiet("type-in", tr!("security.step.system.type_in")))
            .verb(quiet("sign-in", tr!("security.step.system.sign_in")).tone(VerbTone::Primary)),
    )
    .step(enter_here(system.into()))
    .action(act(shape, tr!("security.change.password")));
    if !behind {
        return advice;
    }
    // A narrow entry has no room for both. The other entry has its password.
    advice.first(if shape.narrow() {
        super::first_step("first", shape).verb(super::type_there())
    } else {
        super::first_with_verbs("first", shape)
    })
}

/// The fields of the shop, under the notice.
fn shop_fields(shape: EntryShape) -> Div {
    let copy = |what| say(what, "Copy");
    div()
        .pt(u(if shape.narrow() { 8. } else { 12. }))
        .child(
            FieldLine::text("user", shape, super::user(), "nora.weiss@post.example")
                .on_copy(copy("Benutzer kopieren"), |_, _, _| {}),
        )
        .child(super::password_line("password", shape))
}

fn shop_title(samples: &super::Samples, shape: EntryShape) -> EntryTitle {
    EntryTitle::new(
        "title",
        shape,
        samples.website(Site::Books),
        say("Buchladen", "Bookshop"),
    )
    .place(say("Web-Zugang in Haushalt", "Web login in Haushalt"))
}

fn after_saving(shape: EntryShape, scene: Scene) -> Advice {
    let next = say("Sportverein", "Sports club");
    let go_on = act(shape, tr!("security.saved.next", entry = next));
    match scene {
        Scene::Saving => Advice::new(
            "notice",
            shape,
            AdviceTone::Underway,
            tr!("security.saved.saving"),
        )
        .action(go_on),
        Scene::NotSaved => Advice::new(
            "notice",
            shape,
            AdviceTone::Attention,
            tr!("save.not_saved", why = tr!("save.why.not_written")),
        )
        .why(SharedString::from(format!(
            "{} {}",
            tr!("save.still_here"),
            tr!("save.next.keeps_trying")
        ))),
        _ => Advice::new(
            "notice",
            shape,
            AdviceTone::Done,
            tr!("security.saved.title"),
        )
        .why(tr!("security.saved.old_one"))
        .news(true)
        .action(go_on),
    }
}

/// Where the file of the vault is on these pages.
const PLACE: &str = "SharePoint";

fn leaving(samples: &super::Samples, shape: EntryShape, scene: Scene) -> Vec<AnyElement> {
    let all_new = scene == Scene::AllNew;
    let day = (scene != Scene::NoDay).then(last_day);
    let open = quiet("open", tr!("after_leave.step.access.open", place = PLACE)).leads_out();
    let row = |id: &'static str, number: usize, done: bool, title: SharedString, why| {
        let mark = if done {
            RowMark::Done
        } else {
            RowMark::Number(number)
        };
        MarkedRow::new(id, shape, mark, title.clone(), why).says(tr!(
            "security.step.spoken",
            number = number,
            steps = 4,
            title = title
        ))
    };
    let team_password = if all_new {
        row(
            "team-password",
            2,
            true,
            tr!("after_leave.step.team_password.title"),
            tr!(
                "after_leave.step.team_password.done",
                day = fmt::day(date(2026, 12, 1))
            ),
        )
    } else {
        row(
            "team-password",
            2,
            false,
            tr!("after_leave.step.team_password.title"),
            tr!("after_leave.step.team_password.why"),
        )
        .verb(quiet(
            "change",
            tr!("after_leave.step.team_password.change"),
        ))
    };
    let title = tr!("after_leave.step.entries.title");
    let entries = match (day, all_new) {
        (None, _) => {
            let why = tr!("after_leave.step.entries.choose_first");
            row("entries", 3, false, title, why)
        }
        (Some(day), true) => {
            let why = tp!("after_leave.step.entries.done", 171, day = fmt::day(day));
            row("entries", 3, true, title, why)
        }
        (Some(_), false) => {
            let why = tp!("after_leave.step.entries.progress", 42, all = 171);
            let says = tr!("after_leave.step.entries.bar", new = 42, all = 171);
            row("entries", 3, false, title, why).bar(ThinBar::new("bar", 42, 171, says))
        }
    };
    vec![
        PageHead::new("title", shape, tr!("after_leave.title"))
            .text(tr!("after_leave.why"))
            .into_any_element(),
        DayRow::new(
            "kept",
            shape,
            samples.days.of(scene, shape),
            DayShown {
                label: tr!("after_leave.day.title"),
                day,
                today: today(),
                text: match day {
                    Some(day) => fmt::day_and_year(day).into(),
                    None => tr!("after_leave.day.choose"),
                },
                note: tr!("after_leave.day.kept"),
                remove: tr!("after_leave.day.remove"),
            },
        )
        .into_any_element(),
        row(
            "access",
            1,
            false,
            tr!("after_leave.step.access.title"),
            tr!("after_leave.step.access.why", place = PLACE),
        )
        .verb(open)
        .into_any_element(),
        team_password.into_any_element(),
        entries.into_any_element(),
        row(
            "versions",
            4,
            false,
            tr!("after_leave.step.versions.title", place = PLACE),
            tr!("after_leave.step.versions.why"),
        )
        .into_any_element(),
    ]
}

/// What stands in the column for `scene`.
pub fn scene(
    samples: &super::Samples,
    scene: Scene,
    shape: EntryShape,
    cx: &App,
) -> Vec<AnyElement> {
    let system = |behind| {
        let system = if behind { "NHP 100" } else { "BRQ 200" };
        let title = if behind {
            super::sap_title("title", shape, cx)
        } else {
            EntryTitle::new("title", shape, sid_tile("BRQ", Role::Quality), system)
                .place(say(
                    "Qualitätssystem bei Brenner Antriebe",
                    "Quality system at Brenner Antriebe",
                ))
                .who(
                    team_mark(cx),
                    say(
                        "Sehen alle in Team Beratung",
                        "Visible to all in Team Beratung",
                    ),
                )
        };
        vec![
            title.into_any_element(),
            expired(shape, system, behind).into_any_element(),
            div()
                .pt(u(if shape.narrow() { 8. } else { 12. }))
                .child(super::user_line("user", shape))
                .child(super::password_line("password", shape))
                .into_any_element(),
        ]
    };
    let shop = |advice: Advice| {
        vec![
            shop_title(samples, shape).into_any_element(),
            advice.into_any_element(),
            shop_fields(shape).into_any_element(),
        ]
    };
    match scene {
        Scene::Overview => overview(samples, shape, false),
        Scene::Unchecked => overview(samples, shape, true),
        Scene::Calm => nothing_left(shape, false),
        Scene::Rest => nothing_left(shape, true),
        Scene::Expired => system(false),
        Scene::Behind => system(true),
        Scene::Reused => shop(
            Advice::new(
                "notice",
                shape,
                AdviceTone::Attention,
                tr!(
                    "security.notice.reused.places",
                    places = tr!("security.number.three")
                ),
            )
            .why(tr!(
                "security.notice.reused.several",
                first = say("Sportverein", "Sports club"),
                rest = say("Filmabend", "Film night")
            ))
            .step(
                step(1, tr!("security.step.website.title")).verb(
                    quiet("open", tr!("security.step.website.open"))
                        .tone(VerbTone::Primary)
                        .leads_out(),
                ),
            )
            .step(enter_here(tr!("security.step.enter.the_website")))
            .action(act(shape, tr!("security.change.password"))),
        ),
        Scene::Saving | Scene::Saved | Scene::NotSaved => shop(after_saving(shape, scene)),
        Scene::Paper => vec![
            EntryTitle::new(
                "title",
                shape,
                EntryTile::new(FpIcon::TypeNote),
                say("Reisepass Nora", "Nora's passport"),
            )
            .place(say("Notiz in Dokumente", "Note in Documents"))
            .into_any_element(),
            Advice::new(
                "notice",
                shape,
                AdviceTone::Date,
                tr!("security.notice.no_password.expired.days", count = 12),
            )
            .why(tr!("security.notice.no_password.enter"))
            .action(act(shape, tr!("security.change.details")))
            .into_any_element(),
        ],
        Scene::Leaving | Scene::NoDay | Scene::AllNew => leaving(samples, shape, scene),
    }
}

/// What the lists beside these pages have and no other list does: a head with
/// a way back, a row that is done, and the rows at the end.
fn list(samples: &super::Samples, cx: &App) -> impl IntoElement {
    let back = quiet("back", tr!("after_leave.back")).keys("escape");
    let words = say(
        "115 alt, 42 neu, 14 unbekannt",
        "115 old, 42 new, 14 unknown",
    );
    let photos = say("Fotoalbum", "Photo album");
    let saved: SharedString = tr!("security.row.saved", time = "9:41");
    on(cx.ds().colors.bg_window.hsla, 320., 8.)
        .id("list")
        .child(
            ListHead::new("leaving", team())
                .count(171)
                .voice(Voice::Leads([words.clone(), words], Box::new(back))),
        )
        .child(GroupHead::new(tr!("security.reason.guessable.name")))
        .child(
            mine(
                photos,
                saved,
                SharedString::default(),
                samples.website(Site::Mail),
            )
            .done(true),
        )
        .child(
            ListEnd::new("hidden", tp!("security.hidden.count", 1))
                .verb(tr!("security.hidden.show"))
                .ruled(true)
                .on_click(|_, _, _| {}),
        )
        .child(ListEnd::new("leaves", tr!("after_leave.row")).on_click(|_, _, _| {}))
}

/// The list, and every scene, wide, narrow and in the narrowest shape.
pub fn page(samples: &super::Samples, cx: &App) -> Div {
    let entry = cx.ds().colors.bg_entry.hsla;
    let shapes = [
        ("wide", EntryShape::default(), 644., 32.),
        ("narrow", EntryShape::of(EntryStep::Narrow), 360., 20.),
        ("stacked", EntryShape::of(EntryStep::Stacked), 320., 20.),
    ];
    div()
        .flex()
        .flex_col()
        .gap(u(dimension::SPACE_24))
        .child(list(samples, cx))
        .children(Scene::ALL.map(|shown| {
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(u(dimension::SPACE_24))
                .children(shapes.map(|(name, shape, width, padding)| {
                    on(entry, width, padding)
                        .id(format!("{}-{name}", shown.name()))
                        .children(scene(samples, shown, shape, cx))
                }))
        }))
}
