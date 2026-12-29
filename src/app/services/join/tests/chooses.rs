//! The same pages for a vault that is open here: they lead to a file, and fetch
//! nothing.

use super::*;

/// The files somebody has chosen.
type Files = Rc<RefCell<Vec<String>>>;

fn token() -> AccessToken {
    AccessToken::provider_placeholder()
}

fn account() -> Account {
    Account {
        address: "n.weiss@nordhafen.example".into(),
        is_guest: false,
        one_drive: None,
    }
}

/// The account has signed in for a new copy, and somebody says that the file is there.
fn chooses(cx: &mut TestAppContext) -> (Bench, Files) {
    fs::create_dir_all(home()).unwrap();
    let state = cx.new(|_| AppState::default());
    let service = cx.update(|cx| {
        share_state_for_test(cx, state.clone());
        cx.new(|cx| JoinService::to_choose(state.clone(), token(), account(), cx))
    });
    let files = Files::default();
    let log = files.clone();
    cx.update(|cx| {
        cx.subscribe(&service, move |_, chosen: &Chosen, _| {
            assert_eq!(chosen.token.access_token, token().access_token);
            log.borrow_mut().push(chosen.file.item_id.clone());
        })
        .detach();
    });
    let app = Bench {
        state,
        service,
        joined: Rc::default(),
    };
    (app, files)
}

fn hit(item: &str) -> DriveItemHit {
    DriveItemHit {
        item_id: item.into(),
        site_id: String::new(),
        drive_id: "drive".into(),
        name: format!("{item}.kdbx"),
        web_url: String::new(),
        path: String::new(),
        last_modified: String::new(),
    }
}

/// It begins with the list, and whoever comes back has it again.
#[gpui::test]
fn a_file_of_the_list_is_chosen_and_not_fetched(cx: &mut TestAppContext) {
    let microsoft = microsoft("chosen", 500);
    let (app, files) = chooses(cx);
    assert_eq!(app.page(cx), Page::Looking);
    assert!(app.is_waiting(cx));
    app.act(cx, |join| {
        join.listed(vec![hit("first"), hit("second")]);
        join.choose(1);
        join.take()
    });
    cx.run_until_parked();
    assert_eq!(*files.borrow(), ["second"]);
    assert_eq!(app.page(cx), Page::Which);
    assert!(!app.is_waiting(cx));
    app.act(cx, Join::take);
    assert_eq!(files.borrow().len(), 2, "and again");
    assert_eq!(microsoft.asked_for("content"), 0);
    assert!(app.joined.borrow().is_empty());
}

/// Whether it is the right one is seen by opening it, so nobody is asked first.
#[gpui::test]
fn a_link_leads_to_its_file_at_once(cx: &mut TestAppContext) {
    let microsoft = microsoft("behind", 500);
    let (app, files) = chooses(cx);
    app.act(cx, |join| {
        join.listed(vec![hit("first")]);
        join.other_link();
        join.type_link(LINK);
        join.link_done()
    });
    cx.run_until_parked();
    assert_eq!(*files.borrow(), ["behind"]);
    assert_eq!(app.page(cx), Page::Link, "where somebody has pasted it");
    assert_eq!(microsoft.asked_for("devicecode"), 0, "it was signed in");
    assert_eq!(microsoft.asked_for("content"), 0);
}

/// The vault is open and the clock of its lock runs. These pages do not hold it, and
/// a lock takes the token from them.
#[gpui::test]
fn a_lock_takes_the_sign_in_from_whoever_chooses(cx: &mut TestAppContext) {
    let _microsoft = microsoft("locks", 500);
    let (app, files) = chooses(cx);
    app.act(cx, |join| {
        join.listed(vec![hit("first")]);
        None
    });
    assert!(app.has_token(cx));
    let is_held =
        |cx: &mut TestAppContext| (app.state).read_with(cx, |state, _| state.is_held(Held::SignIn));
    assert!(!is_held(cx));
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    assert!(!app.has_token(cx));
    app.act(cx, Join::take);
    assert!(files.borrow().is_empty());
}
