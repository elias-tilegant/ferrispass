//! The window of the first start, page by page: making a vault, opening one
//! that is there, joining one that is shared.
//!
//! The words are the ones of the app, out of its catalogue. Names, folders,
//! accounts and codes are made up. Nothing is typed, printed or fetched here,
//! and the master passwords are samples.

use ferrispass::tr;
use ferrispass::ui::ds::components::main_window::{
    EntryShape, MainAction, QuietVerb, SearchCapsule, VerbTone,
};
use ferrispass::ui::ds::components::start::{
    BigKeys, Choices, CodeKeys, Door, DoorSign, DropArea, Hint, LargeField, Letter, SideCell, Slip,
    Slot, SlotMark, Stage, StartFacts, StartFrame, StartPage, StartRow, VaultRow, VaultRows,
    WaitingLine, Way, Ways, WordSlots, WordTiles, WrittenPassword,
};
use ferrispass::ui::ds::components::{
    Button, CapsuleField, Ferris, FerrisMoment, IconButton, NoteTone, Switch, TextField, field_note,
};
use ferrispass::ui::ds::icons::FpIcon;
use ferrispass::ui::ds::typography::{TextStyled as _, u};
use gpui::{
    AnyElement, App, AppContext as _, Div, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, ScrollHandle, SharedString, Styled as _, Window, div, px,
};
use gpui_component::FocusableExt as _;
use gpui_component::input::{Input, InputState};
use zeroize::Zeroizing;

use crate::pages::caption;

/// The window, in points at text size 13.
pub const SIZE: (f32, f32) = (460., 580.);

const WORDS: [&str; 5] = ["ofen", "kurve", "lachs", "fahne", "tal"];
const OWN: &str = "regen tuba blechdach sieben";
const ACCOUNT: &str = "n.weiss@nordhafen.example";

macro_rules! moments {
    ($($moment:ident => $name:literal,)*) => {
        /// One page of the window as it looks at one moment.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Moment {
            $($moment,)*
        }

        impl Moment {
            /// The name of the moment, for a caption and for a picture.
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$moment => $name,)*
                }
            }
        }
    };
}

moments! {
    Welcome => "welcome",
    Held => "drop",
    Place => "place",
    PlaceTaken => "place-taken",
    Words => "words",
    Rolled => "rolled",
    Own => "own",
    Weak => "weak",
    Confirm => "confirm",
    Wrong => "wrong",
    ConfirmOwn => "confirm-own",
    Sheet => "sheet",
    SheetWords => "sheet-words",
    SheetOwn => "sheet-own",
    SheetCleared => "sheet-cleared",
    Open => "open",
    Elsewhere => "elsewhere",
    Unlock => "unlock",
    Mismatch => "mismatch",
    Ready => "ready",
    ReadyFile => "ready-file",
    Reach => "reach",
    Worked => "worked",
    Taken => "taken",
    Link => "link",
    LinkOdd => "link-odd",
    SignIn => "sign-in",
    Code => "code",
    CodeOver => "code-over",
    Looking => "looking",
    Found => "found",
    FoundOther => "found-other",
    Which => "which",
    Nothing => "nothing",
    Blocked => "blocked",
    BlockedAlone => "blocked-alone",
    NoAccess => "no-access",
}

/// A new vault, and one that is there.
pub const MAKE: &[Moment] = &[
    Moment::Welcome,
    Moment::Held,
    Moment::Place,
    Moment::PlaceTaken,
    Moment::Words,
    Moment::Rolled,
    Moment::Own,
    Moment::Weak,
    Moment::Confirm,
    Moment::Wrong,
    Moment::ConfirmOwn,
    Moment::Sheet,
    Moment::SheetWords,
    Moment::SheetOwn,
    Moment::SheetCleared,
    Moment::Open,
    Moment::Elsewhere,
    Moment::Unlock,
    Moment::Mismatch,
    Moment::Ready,
    Moment::ReadyFile,
    Moment::Reach,
    Moment::Worked,
    Moment::Taken,
];

/// A shared vault.
pub const JOIN: &[Moment] = &[
    Moment::Link,
    Moment::LinkOdd,
    Moment::SignIn,
    Moment::Code,
    Moment::CodeOver,
    Moment::Looking,
    Moment::Found,
    Moment::FoundOther,
    Moment::Which,
    Moment::Nothing,
    Moment::Blocked,
    Moment::BlockedAlone,
    Moment::NoAccess,
];

/// What the pages keep between frames.
pub struct Samples {
    name: Entity<InputState>,
    own: Entity<InputState>,
    weak: Entity<InputState>,
    typed: Entity<InputState>,
    empty: Entity<InputState>,
    link: Entity<InputState>,
    odd: Entity<InputState>,
    search: Entity<InputState>,
    slots: [FocusHandle; 5],
    places: FocusHandle,
    scroll: ScrollHandle,
}

impl Samples {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        let mut input = |text: &'static str, masked: bool| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(text)
                    .masked(masked)
            })
        };
        let [name, own, weak, link, odd, empty, search] = [
            "Persönlich",
            OWN,
            "Sommer2026",
            "nordhafen.sharepoint.example/:u:/s/EaQ7",
            "www.nordhafen.example/team",
            "",
            "",
        ]
        .map(|text| input(text, false));
        let typed = input(OWN, true);
        Self {
            name,
            own,
            weak,
            typed,
            empty,
            link,
            odd,
            search,
            slots: std::array::from_fn(|_| cx.focus_handle()),
            places: cx.focus_handle(),
            scroll: ScrollHandle::new(),
        }
    }

    /// Puts the words an input keeps as it was given them into the current
    /// language.
    pub fn follow_language(&self, window: &mut Window, cx: &mut App) {
        for (input, words) in [
            (&self.search, tr!("join.which.search")),
            (&self.empty, tr!("glossary.password.master")),
        ] {
            input.update(cx, |state, cx| state.set_placeholder(words, window, cx));
        }
    }
}

/// The pages of `moments`, each in a window of its own size with its name
/// above.
pub fn page(samples: &Samples, moments: &[Moment], cx: &App) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap(u(24.))
        .children(moments.iter().map(|moment| {
            div()
                .id(moment.name())
                .flex()
                .flex_col()
                .gap(u(6.))
                .child(caption(moment.name()))
                .child(
                    div()
                        .w(u(SIZE.0))
                        .h(u(SIZE.1))
                        .rounded(px(16.))
                        .overflow_hidden()
                        .child(window(samples, *moment, cx)),
                )
        }))
}

fn main_action(label: SharedString) -> MainAction {
    MainAction::new("start-main", EntryShape::default(), label).on_click(|_, _, _| {})
}

fn verb(id: &'static str, label: SharedString) -> QuietVerb {
    QuietVerb::new(id, label).on_click(|_, _, _| {})
}

fn words() -> impl Iterator<Item = Zeroizing<String>> {
    WORDS.iter().map(|word| Zeroizing::new(word.to_string()))
}

fn field(input: &Entity<InputState>, name: SharedString) -> Input {
    Input::new(input)
        .aria_label(name)
        .appearance(false)
        .focus_ring(false)
        .px_0()
        .text_style(LargeField::TEXT)
}

fn eye(shown: bool) -> IconButton {
    let icon = if shown { FpIcon::EyeOff } else { FpIcon::Eye };
    IconButton::new("reveal", icon, tr!("a11y.reveal_password"))
        .toggled(shown)
        .on_click(|_, _, _| {})
}

fn with_eye(input: Input, shown: bool) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(8.))
        .child(div().flex_1().min_w(px(0.)).child(input))
        .child(eye(shown))
}

fn slots(samples: &Samples, words: [&str; 5], marks: [SlotMark; 5]) -> WordSlots {
    let slots = (words.iter().zip(marks).enumerate())
        .map(|(n, (word, mark))| Slot {
            name: tr!("start.confirm.slot", n = n + 1),
            word: Zeroizing::new(word.to_string()),
            mark,
            focus: samples.slots[n].clone(),
            wrong: None,
        })
        .collect();
    let again = SideCell::look("start-look", tr!("start.confirm.look_again"), |_, _, _| {});
    WordSlots::new(slots, again, |_, _, _, _| {})
}

fn slip() -> Slip {
    Slip::new(
        tr!("start.paper.title"),
        tr!("start.sheet.slip.vault", vault = "Persönlich"),
        tr!("start.sheet.slip.by_hand"),
    )
    .fact(tr!("start.paper.fact.file"), "Persönlich.kdbx")
    .fact(
        tr!("start.paper.fact.kept_in"),
        format!("{}, FerrisPass", tr!("start.folder.home")),
    )
}

/// `to_copy` is `None` after a lock, when the password is gone.
fn sheet_page(to_copy: Option<SharedString>, shown: bool) -> StartPage {
    let (icon, does) = if shown {
        (FpIcon::EyeOff, tr!("start.sheet.hide"))
    } else {
        (FpIcon::Eye, tr!("start.sheet.show"))
    };
    let cleared = to_copy.is_none().then(|| {
        Hint::known(
            "start-cleared",
            FpIcon::ChestShut,
            tr!("start.sheet.cleared"),
        )
    });
    StartPage::new(tr!("start.sheet.title"))
        .lead(tr!("start.sheet.text"))
        .line(Hint::known(
            "start-not-printed",
            FpIcon::Security,
            tr!("start.sheet.not_printed"),
        ))
        .children(cleared)
        .child(div().flex_1())
        .children(to_copy.map(|to_copy| {
            StartRow::verb(
                icon,
                to_copy,
                tr!("start.sheet.only_here"),
                verb("start-show", does),
            )
            .alone()
        }))
        .action(main_action(tr!("start.sheet.print")))
        .other(verb("start-pdf", tr!("start.sheet.save_pdf")))
        .other(verb("start-later", tr!("common.later")))
}

fn unlock(samples: &Samples, wrong: bool, cx: &App) -> StartPage {
    let input = if wrong {
        &samples.empty
    } else {
        &samples.typed
    };
    let name = tr!("glossary.password.master");
    let input = Input::new(input)
        .aria_label(name)
        .appearance(false)
        .focus_ring(false)
        .px_0()
        .text_style(ferrispass::ui::ds::typography::TextStyle::Body)
        .suffix(eye(false));
    let capsule = CapsuleField::new(input)
        .focused(true)
        .error(wrong)
        .action(Button::large("start-unlock", tr!("lock.unlock")).default_button());
    let notes = wrong.then(|| {
        div()
            .pt(u(8.))
            .px(u(18.))
            .flex()
            .flex_col()
            .gap(u(8.))
            .child(field_note(
                "start-error",
                NoteTone::Error,
                tr!("msg.wrong_master_password"),
                cx,
            ))
            .child(field_note(
                "start-yubikey",
                NoteTone::Hint,
                tr!("start.existing.yubikey"),
                cx,
            ))
    });
    StartPage::new("Passwörter.kdbx")
        .under_ferris()
        .lead(tr!(
            "start.existing.in_folder",
            place = tr!("start.where.folder", folder = tr!("start.folder.documents"))
        ))
        .child(capsule)
        .children(notes)
        .child(
            div()
                .pt(u(12.))
                .flex()
                .justify_center()
                .child(verb("start-key-file", tr!("start.existing.key_file"))),
        )
}

fn reach(title: SharedString, lead: SharedString) -> StartPage {
    StartPage::new(title)
        .lead(lead)
        .child(StartRow::verb(
            FpIcon::Shell,
            tr!("start.reach.menu_bar.title"),
            tr!("start.reach.menu_bar.text"),
            verb("start-menu-bar", tr!("start.sheet.show")),
        ))
        .child(StartRow::switch(
            FpIcon::Mac,
            tr!("app_settings.login.name"),
            tr!("start.reach.login.text"),
            Switch::new("start-login", tr!("app_settings.login.name")).checked(true),
        ))
        .action(main_action(tr!("start.reach.to_my_vault")))
}

fn big_keys() -> BigKeys {
    let key = |sign: &'static str, name: &'static str| (Some(sign.into()), name.into());
    BigKeys::new(
        "Control, Option, Command, P",
        [
            key("⌃", "Control"),
            key("⌥", "Option"),
            key("⌘", "Command"),
            (None, "P".into()),
        ],
    )
}

fn found(organization: &'static str, own: bool) -> StartPage {
    let (vault, place) = match own {
        true => ("Team Beratung", "Beratung"),
        false => ("Zugänge Umbau", "Umbau Halle 4"),
    };
    let facts = StartFacts::new()
        .many()
        .fact(tr!("join.found.vault"), vault)
        .second(format!("{vault}.kdbx"))
        .fact(
            tr!("join.found.kept_in"),
            format!("{place}, {}", tr!("join.place.documents")),
        )
        .fact(tr!("join.found.organization"), organization);
    let facts = if own {
        facts.second(tr!("join.found.own"))
    } else {
        facts.attention(tr!("join.found.not_own"))
    };
    let facts = facts
        .fact(
            tr!("join.found.saved"),
            tr!("join.when.today", time = "9:12"),
        )
        .fact(tr!("join.found.account"), ACCOUNT);
    let below = if own {
        tr!("join.found.copy_kept")
    } else {
        tr!("join.found.not_own_hint")
    };
    StartPage::new(tr!("join.found.title"))
        .lead(tr!("join.found.text"))
        .child(facts)
        .child(
            div()
                .flex_none()
                .pt(u(6.))
                .child(Hint::plain("start-below", below)),
        )
        .action(main_action(tr!("join.found.take")))
        .other(verb("start-other", tr!("join.found.not_this")))
}

/// The window at `moment`. It fills the room it gets.
pub fn window(samples: &Samples, moment: Moment, cx: &App) -> AnyElement {
    let mut frame = match moment {
        Moment::Welcome | Moment::Held => {
            let page = StartPage::new(tr!("start.welcome.title"))
                .under_ferris()
                .lead(tr!("start.welcome.text"))
                .child(
                    div()
                        .flex()
                        .gap(u(12.))
                        .child(Door::new(
                            1,
                            DoorSign::Chest,
                            tr!("start.welcome.create.title"),
                            tr!("start.welcome.create.text"),
                            |_, _, _| {},
                        ))
                        .child(Door::new(
                            2,
                            DoorSign::File,
                            tr!("start.welcome.existing.title"),
                            tr!("start.welcome.existing.text"),
                            |_, _, _| {},
                        )),
                )
                .child(div().pt(u(14.)).child(Ways::new([Way::new(
                    3,
                    tr!("join.link.title"),
                    |_, _, _| {},
                )])));
            let held = (moment == Moment::Held)
                .then(|| DropArea::new(tr!("start.let_go"), Some("Passwörter.kdbx")).held());
            StartFrame::new(Stage::High, page)
                .scene(FerrisMoment::welcome("start-ferris"))
                .over(held)
        }
        Moment::Place | Moment::PlaceTaken => {
            let taken = moment == Moment::PlaceTaken;
            let name = TextField::new("start-name", &samples.name, tr!("start.place.name"));
            let places = Choices::new(
                tr!("start.place.place"),
                samples.places.clone(),
                Some(0),
                |_, _, _| {},
            )
            .choice(
                FpIcon::Mac,
                tr!("start.place.this_mac.title"),
                tr!("start.place.this_mac.text"),
            )
            .choice(
                FpIcon::Cloud,
                tr!("start.place.icloud.title"),
                tr!("start.place.icloud.text"),
            )
            .choice(
                FpIcon::Folder,
                tr!("start.place.other.title"),
                tr!("start.place.other.text"),
            );
            let below = if taken {
                Hint::danger("start-error", tr!("start.place.error.name_taken"))
            } else {
                Hint::plain(
                    "start-where",
                    tr!(
                        "start.place.where",
                        file = "Persönlich.kdbx",
                        place = tr!("start.where.own_folder", folder = "FerrisPass")
                    ),
                )
            };
            let page = StartPage::new(tr!("start.place.title"))
                .lead(tr!("start.place.text"))
                .child(name)
                .child(div().pt(u(18.)).child(places))
                .child(div().pt(u(12.)).child(below))
                .action(main_action(tr!("start.go_on")));
            StartFrame::new(Stage::Low, page).step(1, tr!("start.step", n = 1))
        }
        Moment::Words | Moment::Rolled => {
            let rolled = moment == Moment::Rolled;
            let roll = SideCell::roll("start-roll", tr!("start.words.roll"), |_, _, _| {});
            let tiles = WordTiles::new(tr!("start.words.title"), words(), roll);
            let page = StartPage::new(tr!("start.words.title"))
                .lead(tr!("start.words.text"))
                .child(tiles)
                .child(
                    div().pt(u(14.)).child(
                        Hint::plain("start-how", tr!("start.words.how"))
                            .then(tr!("start.password.nobody_resets")),
                    ),
                )
                .action(main_action(tr!("start.words.keep")))
                .others(rolled.then(|| verb("start-previous", tr!("start.words.previous"))))
                .other(verb("start-own", tr!("start.words.own")));
            StartFrame::new(Stage::Low, page).step(2, tr!("start.step", n = 2))
        }
        Moment::Own | Moment::Weak => {
            let weak = moment == Moment::Weak;
            let input = if weak { &samples.weak } else { &samples.own };
            let name = tr!("glossary.password.master");
            let hint = if weak {
                Hint::attention_to(
                    "start-verdict",
                    tr!("start.own.easy"),
                    Some(tr!("start.own.why.word_with_year")),
                )
                .then(tr!("start.own.add_words"))
            } else {
                Hint::good("start-verdict", tr!("start.own.good"))
            };
            let page = StartPage::new(tr!("start.own.title"))
                .lead(tr!("start.own.text"))
                .child(
                    LargeField::new(name.clone(), with_eye(field(input, name), true)).focused(true),
                )
                .child(div().pt(u(14.)).child(hint))
                .child(div().pt(u(14.)).child(Hint::plain(
                    "start-no-reset",
                    tr!("start.password.nobody_resets"),
                )))
                .action(
                    main_action(tr!("start.go_on")).why_not(weak.then(|| tr!("start.own.not_yet"))),
                )
                .other(verb("start-roll", tr!("start.own.roll")));
            StartFrame::new(Stage::Low, page).step(2, tr!("start.step", n = 2))
        }
        Moment::Confirm | Moment::Wrong => {
            let wrong = moment == Moment::Wrong;
            let (typed, marks) = if wrong {
                let mut marks = [SlotMark::Right; 5];
                marks[2] = SlotMark::Wrong;
                (["ofen", "kurve", "lauch", "fahne", "tal"], marks)
            } else {
                (["ofen", "kurve", "la", "", ""], [SlotMark::None; 5])
            };
            let hint = if wrong {
                let nth = tr!("start.confirm.nth.third");
                Hint::danger("start-wrong", tr!("start.confirm.wrong.word", nth = nth))
                    .then(tr!("start.confirm.wrong.calm"))
            } else {
                Hint::plain("start-wrong", tr!("start.confirm.nothing_yet"))
            };
            let page = StartPage::new(tr!("start.confirm.title"))
                .lead(tr!("start.confirm.words"))
                .child(slots(samples, typed, marks))
                .child(div().pt(u(14.)).child(hint))
                .action(
                    main_action(tr!("start.confirm.create"))
                        .why_not(Some(tr!("start.confirm.missing"))),
                );
            StartFrame::new(Stage::Low, page).step(3, tr!("start.step", n = 3))
        }
        Moment::ConfirmOwn => {
            let name = tr!("glossary.password.master");
            let page = StartPage::new(tr!("start.confirm.title"))
                .lead(tr!("start.confirm.own"))
                .child(
                    LargeField::new(name.clone(), with_eye(field(&samples.typed, name), false))
                        .focused(true),
                )
                .child(
                    div()
                        .pt(u(14.))
                        .child(Hint::plain("start-calm", tr!("start.confirm.nothing_yet"))),
                )
                .action(main_action(tr!("start.confirm.create")))
                .other(verb("start-look", tr!("start.confirm.look_again")));
            StartFrame::new(Stage::Low, page).step(3, tr!("start.step", n = 3))
        }
        Moment::Sheet | Moment::SheetCleared => {
            let to_copy = (moment == Moment::Sheet).then(|| tr!("start.sheet.words"));
            StartFrame::new(Stage::High, sheet_page(to_copy, false))
                .scene(slip())
                .over_the_scene()
                .step(4, tr!("start.step", n = 4))
        }
        Moment::SheetWords => {
            let how = SideCell::words(tr!("start.sheet.words_how"));
            let tiles = WordTiles::new(tr!("start.words.title"), words(), how).on_the_ground();
            StartFrame::new(
                Stage::High,
                sheet_page(Some(tr!("start.sheet.words")), true),
            )
            .scene(tiles)
            .step(4, tr!("start.step", n = 4))
        }
        Moment::SheetOwn => {
            let own = Zeroizing::new(OWN.to_string());
            StartFrame::new(Stage::High, sheet_page(Some(tr!("start.sheet.own")), true))
                .scene(WrittenPassword::new(tr!("glossary.password.master"), own))
                .step(4, tr!("start.step", n = 4))
        }
        Moment::Open => {
            let page = StartPage::new(tr!("start.existing.title"))
                .lead(tr!("start.existing.text"))
                .child(DropArea::new(
                    tr!("start.existing.drag"),
                    Some(tr!("start.existing.ending")),
                ))
                .child(div().flex_none().h(u(24.)))
                .action(main_action(tr!("start.existing.choose")))
                .other(verb("start-not-here", tr!("start.existing.not_here")));
            StartFrame::new(Stage::Low, page)
        }
        Moment::Elsewhere => {
            let facts = StartFacts::new()
                .fact(
                    tr!("start.elsewhere.other_mac.title"),
                    tr!("start.elsewhere.other_mac.text"),
                )
                .fact("iCloud Drive\nDropbox", tr!("start.elsewhere.drive.text"))
                .fact(
                    "OneDrive\nSharePoint",
                    tr!("start.elsewhere.sharepoint.text"),
                )
                .verb(
                    verb("start-link", tr!("start.elsewhere.paste_link"))
                        .tone(VerbTone::Primary)
                        .leads_on(),
                );
            let page = StartPage::new(tr!("start.elsewhere.title"))
                .lead(tr!("start.elsewhere.text"))
                .child(facts)
                .action(main_action(tr!("start.existing.choose")));
            StartFrame::new(Stage::Low, page)
        }
        Moment::Unlock | Moment::Mismatch => {
            let page = unlock(samples, moment == Moment::Mismatch, cx);
            StartFrame::new(Stage::Asleep, page).scene(Ferris::asleep().on_the_ground().width(200.))
        }
        Moment::Ready => {
            let page = StartPage::new(tr!("start.ready.made"))
                .under_ferris()
                .lead(tr!("start.ready.vault.mac", vault = "Persönlich"))
                .strong("Persönlich")
                .second(Some(tr!("start.ready.touch_id_later")))
                .action(main_action(tr!("start.go_on")))
                .other(verb("start-to-vault", tr!("start.ready.to_vault")));
            StartFrame::new(Stage::Glad, page).scene(FerrisMoment::glad("start-glad"))
        }
        Moment::ReadyFile => {
            let page = StartPage::new(tr!("start.ready.here"))
                .under_ferris()
                .lead(format!(
                    "{}\n{}",
                    tr!("start.ready.unchanged", what = "142 Einträge in 6 Ordnern"),
                    tr!("start.ready.not_at_once")
                ))
                .strong("142 Einträge")
                .action(main_action(tr!("start.go_on")))
                .other(verb("start-to-vault", tr!("start.ready.to_vault")));
            StartFrame::new(Stage::Glad, page).scene(FerrisMoment::glad("start-glad"))
        }
        Moment::Reach => {
            let page = reach(
                tr!("start.reach.title"),
                tr!(
                    "start.reach.try_it",
                    held = tr!(
                        "start.reach.list",
                        keys = "Control, Option",
                        last = "Command"
                    ),
                    key = "P"
                ),
            );
            StartFrame::new(Stage::High, page).scene(big_keys())
        }
        Moment::Worked => {
            let page = reach(
                tr!("start.reach.worked"),
                tr!("start.reach.works_everywhere"),
            );
            StartFrame::new(Stage::High, page).scene(big_keys().worked(true))
        }
        Moment::Taken => {
            let page = reach(tr!("start.reach.title"), tr!("start.reach.not_set_up"))
                .other(verb("start-shortcut", tr!("start.reach.other_shortcut")));
            StartFrame::new(Stage::High, page).scene(big_keys().off())
        }
        Moment::Link | Moment::LinkOdd => {
            let odd = moment == Moment::LinkOdd;
            let input = if odd { &samples.odd } else { &samples.link };
            let hint = if odd {
                Hint::attention_to("start-says", tr!("join.link.odd.title"), None)
                    .then(tr!("join.link.odd.what_helps"))
            } else {
                Hint::good(
                    "start-says",
                    tr!("join.link.points_to", keeper = "SharePoint"),
                )
            };
            let page = StartPage::new(tr!("join.link.title"))
                .lead(tr!("join.link.text"))
                .child(
                    LargeField::new(
                        tr!("join.link.label"),
                        field(input, tr!("join.link.label"))
                            .text_style(ferrispass::ui::ds::typography::TextStyle::Identifier),
                    )
                    .focused(true),
                )
                .child(div().pt(u(14.)).child(hint))
                .action(
                    main_action(tr!("start.go_on"))
                        .why_not(odd.then(|| tr!("join.link.odd.why_not"))),
                )
                .other(verb("start-no-link", tr!("join.link.none")));
            StartFrame::new(Stage::Low, page)
        }
        Moment::SignIn => {
            let facts = StartFacts::new()
                .fact(
                    tr!("join.sign_in.password.title"),
                    tr!("join.sign_in.password.text"),
                )
                .fact(
                    tr!("join.sign_in.permission.title"),
                    tr!("join.sign_in.permission.text"),
                )
                .fact(
                    tr!("join.sign_in.afterwards.title"),
                    tr!("join.sign_in.afterwards.text"),
                );
            let page = StartPage::new(tr!("join.sign_in.title"))
                .lead(tr!("join.sign_in.text", keeper = "SharePoint"))
                .child(facts)
                .action(main_action(tr!("join.sign_in.button")));
            StartFrame::new(Stage::Low, page)
        }
        Moment::Code | Moment::CodeOver => {
            let over = moment == Moment::CodeOver;
            let line = (!over).then(|| {
                WaitingLine::new(
                    tr!("join.code.waiting"),
                    ferrispass::tp!("join.code.valid", 14),
                )
            });
            let (title, text) = if over {
                (tr!("join.code.over.title"), tr!("join.code.over.text"))
            } else {
                let page = "microsoft.com/devicelogin";
                (tr!("join.code.title"), tr!("join.code.text", page = page))
            };
            let page = StartPage::new(title)
                .lead(text)
                .in_the_middle()
                .children(line)
                .action(main_action(if over {
                    tr!("join.code.new")
                } else {
                    tr!("join.code.copy")
                }))
                .others((!over).then(|| verb("start-again", tr!("join.code.open_again"))))
                .other(verb("start-no", tr!("join.code.says_no")));
            StartFrame::new(Stage::High, page).scene(CodeKeys::new(
                tr!("join.code.name"),
                if over { "" } else { "H7KM2QWP" },
            ))
        }
        Moment::Looking => {
            let page = StartPage::new(tr!("join.looking.title"))
                .lead(tr!("join.looking.stopped"))
                .child(Hint::danger("start-error", tr!("join.trouble.offline")))
                .action(main_action(tr!("join.looking.again")))
                .other(verb("start-account", tr!("join.no_access.use_another")));
            StartFrame::new(Stage::Low, page)
        }
        Moment::Found => StartFrame::new(Stage::Low, found("nordhafen.sharepoint.example", true)),
        Moment::FoundOther => {
            StartFrame::new(Stage::Low, found("brenner.sharepoint.example", false))
        }
        Moment::Which => {
            let row = |name: &str, place: &str, saved: &str| VaultRow {
                name: name.to_string().into(),
                place: place.to_string().into(),
                saved: Some(saved.to_string().into()),
            };
            let rows = vec![
                row(
                    "Team Beratung",
                    &format!("Beratung, {}", tr!("join.place.documents")),
                    &tr!("join.when.today", time = "9:12"),
                ),
                row(
                    "Projekt Hafen",
                    "Projekte, Zugänge",
                    &tr!("join.when.yesterday", time = "17:40"),
                ),
                row("Umzug Büro", "Verwaltung", "14.12.2026"),
                row("Nathalie", &tr!("join.place.own_one_drive"), "2.11.2026"),
            ];
            let page = StartPage::new(tr!("join.which.title"))
                .lead(tr!("join.which.text", account = ACCOUNT))
                .child(div().flex_none().child(SearchCapsule::new(
                    "start-search",
                    tr!("join.which.search"),
                    &samples.search,
                )))
                .child(div().flex_none().h(u(8.)))
                .child(VaultRows::new(
                    "start-vaults",
                    tr!("join.which.title"),
                    rows,
                    0,
                    &samples.scroll,
                    |_, _, _| {},
                ))
                .child(
                    div()
                        .flex_none()
                        .pt(u(12.))
                        .child(Hint::plain("start-below", tr!("join.which.copy_kept"))),
                )
                .action(main_action(tr!("join.found.take")))
                .other(verb("start-link", tr!("join.which.paste_link")));
            StartFrame::new(Stage::Low, page)
        }
        Moment::Nothing => {
            let facts = StartFacts::new()
                .fact(
                    tr!("join.which.none.link.title"),
                    tr!("join.which.none.link.text"),
                )
                .fact(
                    tr!("join.which.none.new.title"),
                    tr!("join.which.none.new.text"),
                );
            let page = StartPage::new(tr!("join.which.none.title"))
                .lead(tr!("join.which.none.text", account = ACCOUNT))
                .child(facts)
                .action(main_action(tr!("join.which.paste_link")))
                .other(verb("start-again", tr!("join.which.none.again")))
                .other(verb("start-account", tr!("join.which.none.account")));
            StartFrame::new(Stage::Low, page)
        }
        Moment::Blocked => {
            let letter = Letter::new(
                tr!("join.blocked.letter.title"),
                tr!("join.blocked.letter.text"),
                [
                    (
                        tr!("join.found.organization"),
                        "nordhafen.sharepoint.example".into(),
                    ),
                    (
                        tr!("join.blocked.letter.app"),
                        "39481acc-7592-42c8-a8ae-3481cb76bb27".into(),
                    ),
                    (
                        tr!("join.blocked.letter.permissions"),
                        "Files.ReadWrite.All, offline_access".into(),
                    ),
                ],
            );
            let page = StartPage::new(tr!("join.blocked.title"))
                .lead(format!(
                    "{} {}",
                    tr!(
                        "join.blocked.has_to_allow",
                        organization = "nordhafen.sharepoint.example"
                    ),
                    tr!("join.blocked.or_code")
                ))
                .child(letter)
                .child(
                    div()
                        .pt(u(14.))
                        .child(Hint::plain("start-then", tr!("join.blocked.then"))),
                )
                .action(main_action(tr!("join.blocked.letter.copy")))
                .other(verb("start-again", tr!("join.blocked.sign_in_again")));
            StartFrame::new(Stage::Low, page)
        }
        Moment::BlockedAlone => {
            let facts = StartFacts::new()
                .fact(
                    tr!("join.blocked.nobody.code.title"),
                    tr!("join.blocked.nobody.code.text"),
                )
                .fact(
                    tr!("join.blocked.nobody.account.title"),
                    tr!("join.blocked.nobody.account.text"),
                )
                .fact(
                    tr!("join.blocked.nobody.managed.title"),
                    tr!("join.blocked.nobody.managed.text"),
                );
            let page = StartPage::new(tr!("join.blocked.nobody.title"))
                .lead(tr!("join.blocked.nobody.text"))
                .child(facts)
                .action(main_action(tr!("join.blocked.sign_in_again")));
            StartFrame::new(Stage::Low, page)
        }
        Moment::NoAccess => {
            let facts = StartFacts::new()
                .fact(tr!("join.found.account"), ACCOUNT)
                .second(tr!("join.no_access.other_account"))
                .fact(
                    tr!("join.found.organization"),
                    "nordhafen.sharepoint.example",
                );
            let page = StartPage::new(tr!("join.no_access.title"))
                .lead(tr!("msg.no_access_read", site = "Beratung"))
                .child(facts)
                .action(main_action(tr!("join.no_access.again")))
                .other(verb("start-account", tr!("join.no_access.use_another")));
            StartFrame::new(Stage::Low, page)
        }
    };
    let without_a_way_back = matches!(
        moment,
        Moment::Welcome
            | Moment::Held
            | Moment::Sheet
            | Moment::SheetWords
            | Moment::SheetOwn
            | Moment::SheetCleared
            | Moment::Ready
            | Moment::ReadyFile
    );
    if !without_a_way_back {
        frame = frame.back(tr!("common.back"), |_, _, _| {});
    }
    frame.into_any_element()
}
