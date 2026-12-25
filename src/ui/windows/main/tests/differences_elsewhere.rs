//! The two ways to "Differences": the row in the sidebar and the line on the
//! page of an entry that is one of them.

use std::collections::HashMap;

use uuid::Uuid;

use super::*;
use crate::app::settings::{TextSize, ThemeChoice};
use crate::keepass::merge::question::{Question, Thing};
use crate::ui::ds::components::main_window::heard;
use crate::ui::ds::{self, A11yPrefs, Appearance};
use crate::ui::vm::main::tests::differences as asked;
use crate::ui::vm::main::{Apart, Zone};
use crate::ui::vm::question::QUESTION_RESTS;

/// Longer than a row has to stand there before a key means it.
const READ: Duration = Duration::from_millis(300);

/// A question of every kind, and nobody has gone to them.
fn undecided(cx: &mut TestAppContext) -> App {
    let (vault, questions) = asked::one_of_each();
    let app = open(cx, vault);
    app.lock_screen_is_gone(cx);
    app.is_asked(cx, questions, HashMap::new());
    app
}

/// Two passwords of this entry.
fn about(entry: &EntryKey) -> Question {
    let mut question = asked::two_passwords();
    question.thing = Thing::Entry(Uuid::parse_str(entry.as_str()).expect("an id"));
    question
}

impl App {
    /// The other side has another password for this entry.
    pub(in crate::ui::windows::main) fn is_asked_about(
        &self,
        cx: &mut TestAppContext,
        entry: &EntryKey,
    ) {
        self.is_asked(cx, vec![about(entry)], HashMap::new());
    }

    fn page_asks_about(&self, cx: &mut TestAppContext) -> Option<String> {
        self.view
            .read_with(cx, |view, _| Some(view.vm.difference()?.name.to_string()))
    }
}

/// The row leads to the first question, with the keyboard in the list, and
/// Escape back to the row.
#[gpui::test]
fn the_row_leads_to_the_questions(cx: &mut TestAppContext) {
    let app = undecided(cx);
    let said = heard::again(&mut app.see(cx));
    let name = "Differences, 7 open";
    assert!(said.iter().any(|node| node.name == name && node.pressable));
    app.keys_on(cx, Zone::Foot, "Differences");
    app.wait(cx, READ);
    app.keys(cx, "enter");
    assert!(matches!(app.apart(cx), Some(Apart::Differences(_))));
    assert_eq!(app.page_asks_about(cx).as_deref(), Some("Buchladen"));
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "escape");
    assert_eq!(app.apart(cx), None);
    assert!(app.keys_are_in_the_sidebar(cx));
}

/// The last question can be answered on the other side while the keyboard is
/// on the row. The key that was meant for it opens nothing else.
#[gpui::test]
fn a_row_that_goes_takes_its_key_along(cx: &mut TestAppContext) {
    let app = undecided(cx);
    app.keys_on(cx, Zone::Foot, "Differences");
    app.wait(cx, READ);
    app.is_asked(cx, Vec::new(), HashMap::new());
    app.keys(cx, "enter");
    assert_eq!(app.apart(cx), None);
    assert!(app.keyboard_is_on_something(cx));
}

/// From the entry to its own question, not to the first one, and back to the
/// entry.
#[gpui::test]
fn an_entry_leads_to_its_own_question(cx: &mut TestAppContext) {
    let app = undecided(cx);
    let mail = app.pick(cx, "Mail");
    assert!(app.at(cx, "fp-asked-what").is_some());
    app.wait(cx, READ);
    app.click_on(cx, "fp-asked-verb");
    assert!(matches!(app.apart(cx), Some(Apart::Differences(_))));
    assert_eq!(app.page_asks_about(cx).as_deref(), Some("Mail"));
    app.keys(cx, "escape");
    assert_eq!((app.apart(cx), app.shown(cx)), (None, Some(mail)));
}

/// A press on the verb began while another entry was shown. It is none on this
/// one.
#[gpui::test]
fn the_verb_means_the_entry_that_was_there(cx: &mut TestAppContext) {
    let app = undecided(cx);
    app.pick(cx, "Buchladen");
    app.wait(cx, READ);
    let verb = app.at(cx, "fp-asked-verb").expect("the verb").center();
    let mut seen = app.see(cx);
    seen.simulate_mouse_down(verb, MouseButton::Left, Modifiers::default());
    app.wait(cx, Duration::from_millis(50));
    app.pick(cx, "Mail");
    app.see(cx)
        .simulate_mouse_up(verb, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(app.apart(cx), None);
}

/// A sync brings the line or takes it away, and the main button is somewhere
/// else then. A click that was on its way presses neither of them.
#[gpui::test]
fn a_line_that_comes_or_goes_takes_no_press(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    let system = app.pick(cx, "NHD 200");
    app.wait(cx, READ);
    let before = app.at(cx, "fp-main-action").expect("the button");
    app.is_asked_about(cx, &system);
    let button = app.at(cx, "fp-main-action").expect("the button");
    assert!(button.top() > before.bottom(), "it stands further down");
    for name in ["fp-asked-verb", "fp-main-action"] {
        app.click_on(cx, name);
        assert_eq!((app.apart(cx), launches().len()), (None, 0), "{name}");
    }

    app.wait(cx, READ);
    app.is_asked(cx, Vec::new(), HashMap::new());
    assert!(app.at(cx, "fp-asked-verb").is_none());
    app.click_on(cx, "fp-main-action");
    assert_eq!(launches().len(), 0, "the click was for what stood there");
    app.wait(cx, READ);
    app.click_on(cx, "fp-main-action");
    assert_eq!(launches().len(), 1);
}

/// The second half of a double click on the verb presses nothing on the page
/// that came up under it. A key does not wait.
#[gpui::test]
fn a_double_click_on_the_verb_goes_one_step(cx: &mut TestAppContext) {
    let app = undecided(cx);
    let mail = app.pick(cx, "Mail");
    app.wait(cx, READ);
    app.click_on(cx, "fp-asked-verb");
    assert_eq!(app.page_asks_about(cx).as_deref(), Some("Mail"));
    let later = app.at(cx, "fp-quiet-verb").expect("“Later”").center();
    app.wait(cx, Duration::from_millis(200));
    app.click(cx, later);
    assert_eq!(app.page_asks_about(cx).as_deref(), Some("Mail"));
    app.wait(cx, READ);
    app.click(cx, later);
    assert_eq!((app.apart(cx), app.shown(cx)), (None, Some(mail)));
}

/// "Security" goes through all open vaults, and an entry on the page is always
/// one of the vault that is shown. So are the questions the verb leads to. An
/// entry of another vault can have the same id: one is a copy of the other.
#[gpui::test]
fn only_the_vault_that_is_shown_is_asked_about(cx: &mut TestAppContext) {
    let weak = |title: &'static str, password: &'static str| {
        vault(move |root| {
            new(title).login("nora", password).add(root);
        })
    };
    let app = open(cx, weak("Mail", "monkey14"));
    let mail = app.id(cx, "Mail");
    app.unlock_as_well(cx, "Second", weak("Radio", "dragon12"));
    let radio = app.id(cx, "Radio");
    let mut questions = vec![about(&mail), about(&radio)];
    questions[1].name = "Radio".into();
    app.is_asked(cx, questions, HashMap::new());

    app.go_to_security(cx);
    app.with(cx, |view, window, cx| view.pick(&mail, window, cx));
    assert_eq!(app.vault_name(cx), "Work");
    assert_eq!(app.shown(cx).as_ref(), Some(&mail));
    assert!(app.at(cx, "fp-asked-what").is_none(), "nobody asks here");
    app.with(cx, |view, window, cx| view.pick(&radio, window, cx));
    assert_eq!(app.vault_name(cx), "Second");
    app.wait(cx, READ);
    app.click_on(cx, "fp-asked-verb");
    assert!(matches!(app.apart(cx), Some(Apart::Differences(_))));
    assert_eq!(app.page_asks_about(cx).as_deref(), Some("Radio"));
}

/// The line stands on the axis of the values, with its verb at their other
/// edge or below, and the main button follows as after any other notice.
#[gpui::test]
fn the_line_is_a_part_of_the_page(cx: &mut TestAppContext) {
    let _mode = ds::tests::lock_mode();
    let app = undecided(cx);
    app.pick(cx, "Mail");
    for (width, height, text) in [
        (1_200., 800., TextSize::Standard),
        (900., 600., TextSize::Standard),
        (900., 600., TextSize::Large),
    ] {
        let look = Appearance {
            choice: ThemeChoice::Light,
            prefs: A11yPrefs::default(),
            text_size: ds::text_size_points(text),
        };
        cx.update(|cx| ds::apply(cx, look));
        app.see(cx)
            .simulate_resize(gpui::size(px(width), px(height)));
        let mut at = |name| app.at(cx, name).expect("it is drawn");
        let (what, why) = (at("fp-asked-what"), at("fp-asked-why"));
        let (verb, action) = (at("fp-asked-verb"), at("fp-main-action"));
        let scale = |points: f32| px(points * look.text_size / 13.);
        let place = format!("{width} at {text:?}");
        assert_eq!(what.left(), why.left(), "{place}");
        let ends = |at: Pixels, edge: Pixels| (at - edge).abs() < px(0.6);
        if width > 1_000. {
            assert!(
                (verb.center().y - what.center().y).abs() < px(1.),
                "{place}"
            );
            assert!(ends(action.top() - why.bottom(), scale(14.)), "{place}");
            assert_eq!(what.left(), action.left(), "{place}");
        } else {
            assert!(verb.top() >= why.bottom(), "{place}");
            assert!(ends(action.top() - verb.bottom(), scale(14.)), "{place}");
        }
        assert!(what.right() <= action.right().max(verb.right()), "{place}");
    }
}

/// The date of a password on "Security" stays, and so does what to do about
/// it. That it may be the one that goes is said above.
#[gpui::test]
fn the_line_stands_above_an_advice(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            let long_ago = chrono::DateTime::UNIX_EPOCH.naive_utc();
            let mail = new("Mailbox").login("nora", "pw-mail");
            mail.expires(Some(long_ago)).add(root);
        }),
    );
    app.lock_screen_is_gone(cx);
    let mail = app.id(cx, "Mailbox");
    app.is_asked_about(cx, &mail);
    app.go_to_security(cx);
    app.keys(cx, "down");
    assert_eq!(app.shown(cx), Some(mail));
    let asked = app.at(cx, "fp-asked-what").expect("the line");
    let advice = app.at(cx, "fp-advice").expect("the advice");
    assert!(asked.bottom() < advice.top());
}
