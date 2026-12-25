//! Wi-Fi networks and cards, in the form and on the page.

use super::*;
use crate::app::editor::{EditKind, Remark};
use crate::app::kinds::{KEY_CVV, KEY_HOLDER, KEY_NUMBER, KEY_PIN, KEY_SSID};
use crate::custom_icon::tests::png;
use crate::keepass::password_rule::RuleKind;
use crate::ui::ds::components::main_window::{KindPick, TileLetter};
use crate::ui::vm::main::{FieldId, ListKind, Page};
use crate::ui::windows::main::tests::change_entry;

const NUMBER: &str = "0000111122223333";

fn home() -> VaultDocument {
    vault(|root| {
        new("At home")
            .login("", "pw-wifi")
            .field(KEY_SSID, "Garden-7")
            .add(root);
        new("Library")
            .field(KEY_NUMBER, "7209")
            .field(KEY_HOLDER, "Tim Example")
            .add(root);
        new("Bank card")
            .field(KEY_NUMBER, NUMBER)
            .field(KEY_HOLDER, "Nora Example")
            .secret(KEY_PIN, "0815")
            .secret(KEY_CVV, "123")
            .add(root);
        new("Forum").login("nora", "pw-forum").add(root);
    })
}

fn extra(key: &str) -> Key {
    EntryField::Extra(key.into()).into()
}

impl App {
    fn choose_kind(&self, cx: &mut TestAppContext, kind: EditKind) {
        self.with(cx, |view, window, cx| {
            let kinds = view.editor.as_ref().expect("open").kinds().0;
            let at = kinds.iter().position(|known| *known == kind);
            view.pick_kind(KindPick::Kind(at.expect("offered")), window, cx);
        });
    }

    fn until(&self, cx: &mut TestAppContext) -> Option<chrono::NaiveDate> {
        self.form(cx, |form| form.session.valid_until())
    }
}

/// The keys that copy go to what an entry has in the place of a user name, a
/// password and a code.
#[gpui::test]
fn the_keys_copy_what_a_card_and_a_network_have(cx: &mut TestAppContext) {
    let app = open(cx, home());
    app.pick(cx, "At home");
    app.keys(cx, "cmd-c");
    assert_eq!(app.copied().as_deref(), Some("Garden-7"));
    app.keys(cx, "shift-cmd-c");
    assert_eq!(app.copied().as_deref(), Some("pw-wifi"));

    app.pick(cx, "Bank card");
    app.keys(cx, "cmd-c");
    assert_eq!(app.copied().as_deref(), Some(NUMBER));
    app.keys(cx, "shift-cmd-c");
    assert_eq!(app.copied().as_deref(), Some("0815"));
    app.keys(cx, "alt-cmd-c");
    assert_eq!(app.copied().as_deref(), Some("123"));
    app.keys(cx, "cmd-y");
    let now = cx.background_executor.now();
    let shown = app.view.read_with(cx, |view, _| {
        view.vm.revealed(now).map(|shown| shown.field.clone())
    });
    assert_eq!(shown, Some(FieldId::Custom(KEY_PIN.into())));
    app.keys(cx, "enter");
    assert_eq!(app.copied().as_deref(), Some(NUMBER));

    // One without a PIN says so and leaves the clipboard alone.
    app.pick(cx, "Library");
    app.keys(cx, "shift-cmd-c");
    assert_eq!(app.copied().as_deref(), Some(NUMBER));
    assert!(app.says(cx).is_some());
}

/// A card takes its number in the open and its month as it stands on it.
#[gpui::test]
fn a_card_is_typed_in(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, home());
    let app = &saved.app;
    app.keys(cx, "cmd-n");
    app.typed(cx, "Bus");
    app.choose_kind(cx, EditKind::Card);

    app.go(cx, extra(KEY_NUMBER));
    app.typed(cx, "4711");
    assert!(!app.is_masked(cx, extra(KEY_NUMBER)));
    app.keys(cx, "cmd-a cmd-c cmd-x");
    assert!(cx.read_from_clipboard().is_none(), "no copy of it stays");
    app.keys(cx, "enter");
    assert_eq!(app.input(cx, extra(KEY_NUMBER)), "", "nobody is in it");
    assert!(app.cursor_is_in(cx, EntryField::Expires));

    app.typed(cx, "1329");
    app.go(cx, extra(KEY_PIN));
    app.typed(cx, "0815");
    assert!(app.is_masked(cx, extra(KEY_PIN)));
    let expires = Key::from(EntryField::Expires);
    assert!(app.form(cx, |form| form.judged.contains(&expires)));
    app.keys(cx, "cmd-s");
    assert!(app.is_editing(cx) && app.cursor_is_in(cx, EntryField::Expires));
    assert_eq!(app.input(cx, EntryField::Expires), "1329", "it is not lost");

    app.keys(cx, "cmd-a");
    app.typed(cx, "1129");
    assert!(app.form(cx, |form| form.judged.is_empty()));
    app.go(cx, extra(KEY_PIN));
    assert_eq!(app.input(cx, EntryField::Expires), "11/29");
    assert_eq!(app.until(cx), chrono::NaiveDate::from_ymd_opt(2029, 11, 30));
    app.keys(cx, "cmd-s");
    assert!(!app.is_editing(cx));

    let file = saved.in_file();
    let entries = file.snapshot().live_entries();
    let bus = entries.iter().find(|entry| entry.title == "Bus");
    let fields = &bus.expect("the card").custom_fields;
    let field = |key: &str| {
        let field = fields.iter().find(|field| field.key == key);
        field.map(|field| (field.value.clone(), field.protected))
    };
    assert_eq!(field(KEY_NUMBER), Some(("4711".into(), true)));
    assert_eq!(field(KEY_PIN), Some(("0815".into(), true)));
}

/// The number of a card that is there shows, and the cursor goes to its end.
#[gpui::test]
fn the_number_of_a_card_shows(cx: &mut TestAppContext) {
    let app = open(cx, home());
    app.edit_entry(cx, "Bank card");
    let shows = |app: &App, cx: &mut TestAppContext, key: &str| {
        let key = extra(key);
        app.form(cx, |form| (form.shows(&key), form.has_no_eye(&key)))
    };
    assert_eq!(shows(&app, cx, KEY_NUMBER), (true, true));
    assert_eq!(shows(&app, cx, KEY_PIN), (false, false));
    app.go(cx, extra(KEY_NUMBER));
    app.typed(cx, "9");
    assert_eq!(
        app.value(cx, EntryField::Extra(KEY_NUMBER.into())),
        format!("{NUMBER}9")
    );
}

/// The picture of a website stays with the login. A card has its own sign.
#[gpui::test]
fn the_picture_is_that_of_the_kind(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    let has_one = |cx: &mut TestAppContext| app.form(cx, |form| form.kind_now() == ListKind::Web);
    assert!(has_one(cx));
    app.choose_kind(cx, EditKind::Card);
    assert!(!has_one(cx));
    app.choose_kind(cx, EditKind::Login);
    assert!(has_one(cx));
}

/// A day nobody can read is gone with the field it was typed into, and a card
/// does not ask about it.
#[gpui::test]
fn an_odd_day_does_not_follow_into_a_card(cx: &mut TestAppContext) {
    let app = open(cx, home());
    app.edit_entry(cx, "Forum");
    app.with(cx, |view, window, cx| {
        view.add_field(crate::app::editor::Addition::ValidUntil, window, cx);
    });
    app.typed(cx, "soon");
    app.choose_kind(cx, EditKind::Card);
    assert_eq!(app.input(cx, EntryField::Expires), "");
    let date = FormField::from(EntryField::Expires);
    assert!(app.form(cx, |form| !form.changes().contains(&date)));
}

/// The kinds of a home come first where nobody works with systems. "VPN" in
/// the title of a login is no sign of work.
#[gpui::test]
fn the_kinds_of_a_home_come_first(cx: &mut TestAppContext) {
    use EditKind::{Card, Login, Note, Remote, Sap, Server, Wifi};
    let kinds = |app: &App, cx: &mut TestAppContext| {
        app.keys(cx, "cmd-n");
        app.form(cx, |form| form.kinds())
    };
    let private = vault(|root| {
        new("My VPN").login("nora", "pw").add(root);
        new("At home").field(KEY_SSID, "Garden-7").add(root);
    });
    let app = open(cx, private);
    let at_home: &[EditKind] = &[Login, Note, Wifi, Card, Server, Remote, Sap];
    assert_eq!(kinds(&app, cx), (at_home, 4));
    app.keys(cx, "escape");
    app.state.update(cx, |state, cx| {
        let server = vault(|root| {
            new("Attic").url("ssh://attic.example").add(root);
        });
        state.open_for_test("/nonexistent/ferrispass/Attic.kdbx".into(), server);
        cx.notify();
    });
    cx.run_until_parked();
    let at_work: &[EditKind] = &[Login, Sap, Remote, Server, Note, Wifi, Card];
    assert_eq!(kinds(&app, cx), (at_work, 4));
}

/// Whoever renews the password of an entry that has expired is told that it
/// goes on counting as expired, and gets out of that in one press.
#[gpui::test]
fn a_new_password_offers_a_new_date(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, home());
    let app = &saved.app;
    let over = chrono::NaiveDate::from_ymd_opt(2020, 1, 31);
    app.edit_entry(cx, "Forum");
    app.with(cx, |view, _, _| {
        let editor = view.editor.as_mut().expect("open");
        editor.session.set_valid_until(over);
    });
    app.keys(cx, "cmd-s");
    assert!(!app.is_editing(cx));
    app.wait(cx, QUESTION_RESTS);
    app.edit_entry(cx, "Forum");
    assert_eq!(app.until(cx), over);
    assert!(app.at(cx, "fp-edit-offers").is_none());

    app.with(cx, |view, window, cx| view.roll(window, cx));
    assert!(app.at(cx, "fp-edit-offers").is_some());
    app.with(cx, |view, window, cx| view.ask_for_a_new_date(window, cx));
    assert!(app.cursor_is_in(cx, EntryField::Expires));
    app.typed(cx, "x");
    assert_eq!(
        app.input(cx, EntryField::Expires),
        "x",
        "all of it was marked"
    );

    app.with(cx, |view, window, cx| {
        view.take_change_back(&EntryField::Expires.into(), window, cx);
        view.expire_no_more(window, cx);
    });
    assert_eq!(app.until(cx), None);
    assert!(app.at(cx, "fp-edit-offers").is_none());
    assert!(app.focus_of(cx, |focus| &focus.die));
}

/// A new password for a network is made of words, which a guest can type.
#[gpui::test]
fn a_network_gets_a_password_of_words(cx: &mut TestAppContext) {
    let app = open(cx, home());
    app.keys(cx, "cmd-n");
    app.choose_kind(cx, EditKind::Wifi);
    assert_eq!(app.form(cx, |form| form.rule.kind()), RuleKind::Words);
    app.go(cx, EntryField::Password);
    app.typed(cx, "short");
    app.go(cx, EntryField::Notes);
    let words = Remark::NetworkPassword;
    let said = app.form(cx, |form| form.session.remark(&EntryField::Password));
    assert_eq!(said, Some(words));
}

/// The picture of an entry is the one its page has. It changes while somebody
/// types, to the one the page has after the save.
#[gpui::test]
fn the_picture_is_the_one_of_the_page(cx: &mut TestAppContext) {
    let saved = Saved::open(
        cx,
        vault(|root| {
            new("Bakery")
                .url("https://bakery.example")
                .login("nora", "pw")
                .add(root);
            new("Garden").login("nora", "pw-garden").add(root);
            new("Odd")
                .login("nora", "pw-odd")
                .url("in the shed")
                .add(root);
            new("Alarm").login("nora", "pw-alarm").add(root);
            new("Diary").notes("Quiet").add(root);
        }),
    );
    let app = &saved.app;
    // Both kinds have a key.
    let looks = |kind: ListKind, letter: Option<TileLetter>| match kind {
        ListKind::Password => (ListKind::Other, letter),
        kind => (kind, letter),
    };
    let on_the_page = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, _| {
            let page = view.vm.page().and_then(Page::entry).expect("a page");
            looks(page.kind, page.letter.clone())
        })
    };
    let in_the_form =
        |cx: &mut TestAppContext| app.form(cx, |form| looks(form.kind_now(), form.letter_now()));
    let types = |cx: &mut TestAppContext, field: EntryField, text: &str| {
        app.go(cx, field);
        app.keys(cx, "cmd-a backspace");
        app.typed(cx, text);
    };
    type Change<'a> = &'a dyn Fn(&mut TestAppContext);
    let cases: [(&str, bool, Change); 9] = [
        ("Bakery", false, &|cx| {
            types(cx, EntryField::Username, "tim")
        }),
        ("Bakery", true, &|cx| types(cx, EntryField::Title, "Crafts")),
        ("Crafts", true, &|cx| types(cx, EntryField::Url, "")),
        ("Garden", true, &|cx| {
            types(cx, EntryField::Url, "garden.example")
        }),
        ("Garden", true, &|cx| {
            app.choose_kind(cx, EditKind::Wifi);
            types(cx, EntryField::Extra(KEY_SSID.into()), "Garden-7");
        }),
        ("Odd", false, &|cx| types(cx, EntryField::Username, "tim")),
        // Neither of them opens as a website.
        ("Odd", false, &|cx| {
            types(cx, EntryField::Url, "in the attic")
        }),
        ("Alarm", false, &|cx| types(cx, EntryField::Url, "\u{200b}")),
        ("Diary", false, &|cx| types(cx, EntryField::Notes, "Loud")),
    ];
    for (at, (title, changes, change)) in cases.into_iter().enumerate() {
        app.wait(cx, QUESTION_RESTS);
        app.pick(cx, title);
        let before = on_the_page(cx);
        app.keys(cx, "cmd-e");
        assert!(in_the_form(cx) == before, "case {at}, open");
        change(cx);
        let now = in_the_form(cx);
        assert_eq!(now != before, changes, "case {at}, changed");
        app.keys(cx, "cmd-s");
        assert!(!app.is_editing(cx), "case {at}");
        assert!(on_the_page(cx) == now, "case {at}, saved");
    }
}

/// A save that failed is in the vault, and the page shows it. Whoever takes it
/// back in the form sees the picture of what the form has, and not the page's.
#[gpui::test]
fn the_picture_goes_back_with_what_is_taken_back(cx: &mut TestAppContext) {
    let saved = Saved::open(
        cx,
        vault(|root| {
            new("Diary").notes("Quiet").add(root);
            new("Old")
                .url("https://old.example")
                .login("nora", "pw")
                .add(root);
        }),
    );
    let app = &saved.app;
    saved.disk_works(false);
    let picture =
        |cx: &mut TestAppContext| app.form(cx, |form| (form.kind_now(), form.letter_now()));
    let opens_again = |cx: &mut TestAppContext, title: &str| {
        app.keys(cx, "cmd-s");
        app.wait(cx, QUESTION_RESTS);
        app.keys(cx, "escape");
        assert!(!app.is_editing(cx), "the vault has it");
        app.edit_entry(cx, title);
    };
    app.edit_entry(cx, "Diary");
    app.choose_kind(cx, EditKind::Wifi);
    app.go(cx, EntryField::Extra(KEY_SSID.into()));
    app.typed(cx, "Garden-7");
    opens_again(cx, "Diary");
    assert!(picture(cx) == (ListKind::Wifi, None));
    app.choose_kind(cx, EditKind::Note);
    assert!(picture(cx) == (ListKind::Note, None));
    app.leave_the_editor(cx);

    app.edit_entry(cx, "Old");
    app.keys(cx, "cmd-a backspace");
    app.typed(cx, "New");
    opens_again(cx, "New");
    assert!(picture(cx) == (ListKind::Web, TileLetter::of("New")));
    app.keys(cx, "cmd-a backspace");
    app.typed(cx, "Old");
    assert!(picture(cx) == (ListKind::Web, TileLetter::of("Old")));
}

/// The icon is stored with the entry. It stays with another address, and is
/// there again as soon as an address is. One that a sync brings while the form
/// is open shows there as well.
#[gpui::test]
fn the_icon_stays_with_another_address(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Savings");
    assert!(app.form(cx, |form| form.icon_now().is_none()));
    app.the_sync_does(cx, |database| {
        change_entry(database, "Savings", |mut entry| {
            entry.set_icon_custom_new(png(32, 32));
        });
    });
    assert!(app.form(cx, |form| form.icon_now().is_some()));
    app.keys(cx, "escape");
    assert!(!app.is_editing(cx));
    let on_the_page = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, _| {
            let page = view.vm.page().and_then(Page::entry).expect("a page");
            page.icon.is_some()
        })
    };
    let in_the_form = |cx: &mut TestAppContext| app.form(cx, |form| form.icon_now().is_some());
    for address in ["shop.example", "", "https://bank.example"] {
        app.edit_entry(cx, "Savings");
        app.go(cx, EntryField::Url);
        app.keys(cx, "cmd-a backspace");
        app.typed(cx, address);
        let shows = in_the_form(cx);
        assert_eq!(shows, !address.is_empty(), "{address}");
        app.keys(cx, "cmd-s");
        assert!(!app.is_editing(cx), "{address}");
        assert_eq!(on_the_page(cx), shows, "{address}, saved");
    }
}
