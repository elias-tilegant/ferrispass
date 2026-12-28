//! The key file on the lock screen: chosen in the dialog of macOS, named below
//! the password, and used for whatever unlocks the vault. Every way it can come
//! to the screen and go from it has a test here.

use super::*;
use crate::platform::open_panel::fake as open_panel;
use crate::tr;

/// A vault that opens with `password`, if there is one, and with `key_file`.
pub(super) fn write_vault_with_key(
    path: &std::path::Path,
    password: Option<&str>,
    key_file: &std::path::Path,
) {
    let mut key = DatabaseKey::new();
    if let Some(password) = password {
        key = key.with_password(password);
    }
    let mut key_file = std::fs::File::open(key_file).expect("open the key file");
    let key = key.with_keyfile(&mut key_file).expect("a key");
    let database = Database::with_config(DatabaseConfig {
        kdf_config: KdfConfig::Aes { rounds: 1_000 },
        ..DatabaseConfig::default()
    });
    let mut file = std::fs::File::create(path).expect("create the vault file");
    database.save(&mut file, key).expect("write the vault file");
}

impl Lock {
    /// The key file that the screen names.
    pub(super) fn key_file(&self, cx: &mut TestAppContext) -> Option<PathBuf> {
        cx.run_until_parked();
        let named = self.in_window(cx, |shell, window, cx| {
            shell.lock_screen(window, cx).expect("the screen").key_file
        });
        let shows = self.bounds(cx, "key-file-name").is_some();
        let has_field = self.bounds(cx, "fp-capsule-field").is_some();
        assert_eq!(shows, has_field && named.is_some(), "{named:?}");
        named
    }

    /// The dialog of macOS closes with `file`, or without one.
    pub(super) fn answers(&self, cx: &mut TestAppContext, file: Option<PathBuf>) {
        assert!(cx.did_prompt_for_paths(), "no dialog asks");
        cx.simulate_path_prompt_response(|_| file.map(|file| vec![file]));
        cx.run_until_parked();
    }

    /// A key file beside the vault's folder, where nothing finds it.
    fn some_key_file(&self, name: &str, byte: u8) -> PathBuf {
        let folder = self.path.with_file_name("keys");
        std::fs::create_dir_all(&folder).expect("a folder");
        let file = folder.join(name);
        std::fs::write(&file, [byte; 32]).expect("write the key file");
        file
    }

    /// Which buttons about a key file stand on the screen.
    fn ways(&self, cx: &TestAppContext) -> [bool; 3] {
        [
            tr!("lock.key_file.use"),
            tr!("lock.key_file.another_key_file"),
            tr!("lock.key_file.without"),
        ]
        .map(|name| self.control(cx, &name).is_some())
    }

    /// Touch ID was turned on when `key_file` opened the vault.
    fn touch_id_has(&self, cx: &mut TestAppContext, key_file: &std::path::Path) {
        let id = EnrollmentId::new_random();
        self.store.enroll(&id, "pw").expect("enrol");
        self.state.update(cx, |state, cx| {
            let mut registry = BiometricRegistry::new();
            registry.upsert(
                self.path.clone(),
                BiometricEnrollment {
                    keyfile: Some(key_file.to_path_buf()),
                    ..enrolment(id)
                },
            );
            state.install_biometric(self.store.clone(), registry);
            state.require_biometric_confirmation();
            cx.notify();
        });
        cx.run_until_parked();
    }
}

const ASKS: [bool; 3] = [true, false, false];
const NAMED: [bool; 3] = [false, true, true];
const NOTHING: [bool; 3] = [false; 3];

/// The press asks macOS at once. What is chosen stands on the screen by its
/// name, the caret is in the password field, and both open the vault.
#[gpui::test]
fn a_key_file_is_chosen_and_never_typed(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("key_file::a_key_file_is_chosen_and_never_typed") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let key_file = lock.some_key_file("Haus.keyx", 7);
    write_vault_with_key(&lock.path, Some("pw"), &key_file);
    assert_eq!(lock.ways(cx), ASKS);
    lock.press(cx, &tr!("lock.key_file.use"));
    assert!(cx.did_prompt_for_paths());
    assert_eq!(lock.ways(cx), ASKS, "nothing has happened yet");
    lock.answers(cx, Some(key_file.clone()));
    assert_eq!(lock.key_file(cx), Some(key_file));
    assert_eq!(lock.ways(cx), NAMED);
    assert!(lock.password_has_focus(cx));
    lock.type_and_return(cx, "pw");
    assert!(lock.is_open(cx));
}

/// Somebody closes the dialog. Nothing on the screen is another one, what was
/// typed is still there, and so is the file that was chosen before. The
/// keyboard is in the password field, also if a key opened the dialog.
#[gpui::test]
fn a_dialog_that_is_closed_changes_nothing(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    cx.simulate_input(lock.handle(), "half");
    let before = lock.stage(cx);
    lock.press(cx, &tr!("lock.key_file.use"));
    lock.answers(cx, None);
    assert_eq!(lock.stage(cx), before);
    assert_eq!((lock.typed(cx), lock.key_file(cx)), (4, None));
    assert!(lock.password_has_focus(cx));

    let chosen = lock.some_key_file("Haus.keyx", 7);
    for (button, answer) in [
        (tr!("lock.key_file.use"), Some(chosen.clone())),
        (tr!("lock.key_file.another_key_file"), None),
    ] {
        lock.tab_to(cx, &button);
        lock.key(cx, "enter");
        assert!(!lock.password_has_focus(cx));
        lock.answers(cx, answer);
        assert_eq!(lock.key_file(cx), Some(chosen.clone()));
        assert!(lock.password_has_focus(cx));
        assert_eq!(lock.typed(cx), 4);
    }
}

/// The dialog is no sheet and can lie behind the window. A second press brings it
/// back in front, and there is still only one.
#[gpui::test]
fn a_second_press_brings_the_dialog_back(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let [first, second] =
        [("One.keyx", 1), ("Two.keyx", 2)].map(|(name, byte)| lock.some_key_file(name, byte));
    open_panel::finds(true);
    lock.press(cx, &tr!("lock.key_file.use"));
    assert_eq!(open_panel::take(), (0, 0));
    lock.press(cx, &tr!("lock.key_file.use"));
    assert_eq!(open_panel::take(), (1, 0));
    lock.answers(cx, Some(first.clone()));
    assert!(!cx.did_prompt_for_paths(), "there was only one");
    assert_eq!(lock.key_file(cx), Some(first));
    // The next press asks again.
    lock.press(cx, &tr!("lock.key_file.another_key_file"));
    lock.answers(cx, Some(second.clone()));
    assert_eq!(lock.key_file(cx), Some(second));
    // One that was answered closes by itself.
    assert_eq!(open_panel::take(), (0, 0));
}

/// macOS says of no dialog when it comes up. One that cannot be found still waits
/// for its answer, so a second press opens none beside it.
#[gpui::test]
fn a_dialog_that_cannot_be_found_gets_no_second_one(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let [first, second] =
        [("One.keyx", 1), ("Two.keyx", 2)].map(|(name, byte)| lock.some_key_file(name, byte));
    open_panel::finds(false);
    lock.press(cx, &tr!("lock.key_file.use"));
    lock.press(cx, &tr!("lock.key_file.use"));
    lock.answers(cx, Some(first.clone()));
    assert!(!cx.did_prompt_for_paths(), "there was only one");
    assert_eq!(lock.key_file(cx), Some(first));
    // It was answered, so the next press asks again.
    lock.press(cx, &tr!("lock.key_file.another_key_file"));
    lock.answers(cx, Some(second.clone()));
    assert_eq!(lock.key_file(cx), Some(second));
}

/// A dialog that comes up only after FerrisPass has looked for it is brought back
/// and closed like any other one.
#[gpui::test]
fn a_dialog_that_comes_late_is_found(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let late = lock.some_key_file("Haus.keyx", 7);
    open_panel::finds(false);
    lock.press(cx, &tr!("lock.key_file.use"));
    open_panel::finds(true);
    lock.press(cx, &tr!("lock.key_file.use"));
    assert_eq!(open_panel::take(), (1, 0));
    lock.answers(cx, None);
    assert!(!cx.did_prompt_for_paths(), "there was only one");

    open_panel::finds(false);
    lock.press(cx, &tr!("lock.key_file.use"));
    open_panel::finds(true);
    lock.in_window(cx, |shell, window, cx| shell.use_key_file(None, window, cx));
    cx.run_until_parked();
    assert_eq!(open_panel::take(), (0, 1));
    lock.answers(cx, Some(late));
    assert_eq!(lock.key_file(cx), None);
}

/// Somebody sends the password before macOS has shown the dialog. It is looked for
/// again and closes once it is there: its file would go nowhere. After two seconds
/// nobody looks any more.
#[gpui::test]
fn a_dialog_that_is_not_there_yet_closes_once_it_comes(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let late = lock.some_key_file("Haus.keyx", 7);
    let waits = |cx: &mut TestAppContext, tenths: u64| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100 * tenths));
        cx.run_until_parked();
    };
    for (comes_after, closed) in [(1, 1), (17, 1), (25, 0)] {
        open_panel::finds(false);
        lock.press(cx, &tr!("lock.key_file.use"));
        lock.state
            .update(cx, |state, cx| state.begin_open(lock.path.clone(), cx));
        cx.run_until_parked();
        waits(cx, comes_after);
        assert_eq!(open_panel::take(), (0, 0), "after {comes_after} tenths");
        open_panel::finds(true);
        waits(cx, 3);
        assert_eq!(open_panel::take(), (0, closed), "{comes_after} tenths");
        waits(cx, 30);
        assert_eq!(open_panel::take(), (0, 0), "{comes_after}: only once");
        lock.answers(cx, Some(late.clone()));
        let wrong: Result<crate::keepass::VaultDocument, _> =
            Err(UnlockFailure::WrongPassword { key_file: false });
        lock.state.update(cx, |state, cx| {
            assert!(!state.finish_open_attempt(lock.path.clone(), wrong, cx));
        });
        cx.run_until_parked();
        assert_eq!(lock.key_file(cx), None);
    }
}

/// Whoever asks again right away gets a new dialog. The one before cannot be told
/// from it any more, so nobody closes either of them.
#[gpui::test]
fn nobody_closes_a_newer_dialog_for_an_older_one(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let [older, newer] =
        [("One.keyx", 1), ("Two.keyx", 2)].map(|(name, byte)| lock.some_key_file(name, byte));
    open_panel::finds(false);
    lock.press(cx, &tr!("lock.key_file.use"));
    lock.in_window(cx, |shell, window, cx| shell.use_key_file(None, window, cx));
    cx.run_until_parked();
    lock.press(cx, &tr!("lock.key_file.use"));
    open_panel::finds(true);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(3));
    cx.run_until_parked();
    assert_eq!(open_panel::take(), (0, 0));
    lock.answers(cx, Some(older));
    assert_eq!(lock.key_file(cx), None);
    lock.answers(cx, Some(newer.clone()));
    assert_eq!(lock.key_file(cx), Some(newer));
}

/// The window lies behind the dialog and has no keyboard, macOS is asked for
/// something else, a page lies over the screen: it still wants a key file, and the
/// dialog stays.
#[gpui::test]
fn the_dialog_stays_while_the_screen_takes_a_key_file(cx: &mut TestAppContext) {
    app(cx);
    for touch_id in [TouchId::NoSensor, TouchId::Ready] {
        let lock = lock(cx, touch_id, true);
        let chosen = lock.some_key_file("Haus.keyx", 7);
        open_panel::finds(true);
        lock.in_window(cx, |shell, window, cx| {
            shell.show_password_field(window, cx);
            shell.choose_a_key_file(window, cx);
        });
        cx.run_until_parked();
        lock.view(cx).deactivate_window();
        lock.state.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(open_panel::take(), (0, 0), "{touch_id:?}: behind it");
        lock.state
            .update(cx, |state, cx| state.open_overlay(news(), cx));
        cx.run_until_parked();
        lock.state.update(cx, |state, cx| state.close_overlay(cx));
        cx.run_until_parked();
        lock.activate(cx);
        assert_eq!(open_panel::take(), (0, 0), "{touch_id:?}: in front again");
        lock.answers(cx, Some(chosen.clone()));
        assert_eq!(lock.key_file(cx), Some(chosen));
    }
}

/// What somebody says about a key file is about the vault on the screen. Another
/// one can come there without the list, and its own key file is not known. The
/// first one still has its own when it comes back.
#[gpui::test]
fn what_was_said_is_about_one_vault(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let said = lock.some_key_file("Haus.keyx", 7);
    let other = lock.path.with_file_name("other.kdbx");
    write_vault(&other);
    lock.press(cx, &tr!("lock.key_file.use"));
    lock.answers(cx, Some(said.clone()));
    // It is opened, and the password does not fit.
    let tries = |cx: &mut TestAppContext, path: &PathBuf| {
        lock.state.update(cx, |state, cx| {
            state.begin_open(path.clone(), cx);
            let counts = (state.key_file_was_said(), state.key_file_to_unlock_with());
            let wrong = UnlockFailure::WrongPassword { key_file: false };
            let wrong: Result<crate::keepass::VaultDocument, _> = Err(wrong);
            assert!(!state.finish_open_attempt(path.clone(), wrong, cx));
            counts
        })
    };
    for _ in 0..2 {
        assert_eq!(tries(cx, &lock.path), (true, Some(said.clone())));
        assert_eq!(lock.key_file(cx), Some(said.clone()));
        for _ in 0..2 {
            assert_eq!(tries(cx, &other), (false, None));
            assert_eq!(lock.key_file(cx), None);
            assert_eq!(lock.ways(cx), ASKS);
        }
    }
    // Nothing waits any more.
    let counts = lock.state.update(cx, |state, cx| {
        state.request_password(lock.path.clone(), cx);
        state.say_key_file(None, cx);
        assert!(state.key_file_was_said());
        state.leave_lock_screen(cx);
        (state.key_file_was_said(), state.key_file_to_unlock_with())
    });
    assert_eq!(counts, (false, None));
}

/// What somebody does while the dialog is there is newer than its answer. It
/// closes, and one that comes all the same is not heard.
#[gpui::test]
fn what_is_said_meanwhile_ends_the_dialog(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let [before, late, dropped] = [("One.keyx", 1), ("Two.keyx", 2), ("Three.keyx", 3)]
        .map(|(name, byte)| lock.some_key_file(name, byte));
    type Meanwhile<'a> = (&'a dyn Fn(&mut TestAppContext), Option<&'a PathBuf>);
    let meanwhile: [Meanwhile; 2] = [
        (&|cx| lock.press(cx, &tr!("lock.key_file.without")), None),
        (
            &|cx| lock.bring(cx, "a drop", dropped.clone()),
            Some(&dropped),
        ),
    ];
    open_panel::finds(true);
    for (does, counts) in meanwhile {
        lock.in_window(cx, |shell, window, cx| {
            shell.use_key_file(Some(before.clone()), window, cx);
        });
        cx.run_until_parked();
        lock.press(cx, &tr!("lock.key_file.another_key_file"));
        does(cx);
        assert_eq!(open_panel::take(), (0, 1));
        lock.answers(cx, Some(late.clone()));
        assert_eq!(lock.key_file(cx).as_ref(), counts);
    }
}

/// The one that lies next to the vault is there without asking, and somebody
/// can leave it out. It stays out after a password that does not fit.
#[gpui::test]
fn the_key_file_next_to_the_vault_can_be_left_out(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("key_file::the_key_file_next_to_the_vault_can_be_left_out") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let beside = lock.path.with_extension("key");
    std::fs::write(&beside, b"of something else").expect("write the key file");
    let path = lock.path.clone();
    lock.in_window(cx, |shell, window, cx| {
        shell.select_vault_path(path, window, cx);
    });
    assert_eq!(lock.key_file(cx), Some(beside.clone()));
    assert_eq!(lock.ways(cx), NAMED);
    lock.type_and_return(cx, "pw");
    assert_eq!(lock.ask(cx).error, Some(tr!("lock.error.with_key_file")));
    assert_eq!(lock.key_file(cx), Some(beside));

    lock.press(cx, &tr!("lock.key_file.without"));
    assert!(!cx.did_prompt_for_paths());
    assert_eq!((lock.ask(cx).error, lock.key_file(cx)), (None, None));
    assert_eq!(lock.ways(cx), ASKS);
    assert!(lock.password_has_focus(cx));
    lock.type_and_return(cx, "wrong");
    assert_eq!(
        lock.ask(cx).error,
        Some(tr!("msg.wrong_master_password")),
        "it was tried without one"
    );
    // The window looks at the disk again when it comes back to the front.
    lock.view(cx).deactivate_window();
    lock.activate(cx);
    assert_eq!(lock.key_file(cx), None);
    lock.type_and_return(cx, "pw");
    assert!(lock.is_open(cx));
}

/// A file that turns up beside the vault while the keyboard is on the button
/// takes that button away. The keyboard goes on to the password.
#[gpui::test]
fn the_keyboard_is_not_left_on_a_button_that_goes(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    lock.tab_to(cx, &tr!("lock.key_file.use"));
    let beside = lock.path.with_extension("key");
    std::fs::write(&beside, b"key").expect("write the key file");
    lock.view(cx).deactivate_window();
    lock.activate(cx);
    assert_eq!(lock.key_file(cx), Some(beside));
    assert!(lock.password_has_focus(cx));
}

/// What somebody chose is what they meant, whatever lies beside the vault and
/// however often the password is wrong.
#[gpui::test]
fn a_wrong_password_keeps_the_key_file(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    std::fs::write(lock.path.with_extension("key"), b"key").expect("write the key file");
    let path = lock.path.clone();
    lock.in_window(cx, |shell, window, cx| {
        shell.select_vault_path(path, window, cx);
    });
    cx.run_until_parked();
    let chosen = lock.some_key_file("Haus.keyx", 7);
    lock.press(cx, &tr!("lock.key_file.another_key_file"));
    lock.answers(cx, Some(chosen.clone()));
    for _ in 0..3 {
        lock.type_and_return(cx, "wrong");
        let ask = lock.ask(cx);
        assert_eq!(ask.error, Some(tr!("lock.error.with_key_file")));
        assert!(ask.password.is_some_and(|field| !field.key_file_wrong));
        assert_eq!(lock.key_file(cx), Some(chosen.clone()));
    }
}

/// The reason stands right below the name of the file it is about, and nothing
/// of it at the password. Another file takes both away.
#[gpui::test]
fn a_key_file_that_cannot_be_read_is_said_below_its_name(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("key_file::a_key_file_that_cannot_be_read_is_said_below_its_name") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let good = lock.some_key_file("Haus.keyx", 7);
    write_vault_with_key(&lock.path, Some("pw"), &good);
    let gone = good.with_file_name("gone.keyx");
    let folder = good.parent().expect("its folder").to_path_buf();
    lock.press(cx, &tr!("lock.key_file.use"));
    for (at, unreadable) in [gone, folder].into_iter().enumerate() {
        if at > 0 {
            lock.press(cx, &tr!("lock.key_file.another_key_file"));
        }
        lock.answers(cx, Some(unreadable.clone()));
        lock.type_and_return(cx, "pw");
        let ask = lock.ask(cx);
        assert_eq!(ask.error, Some(tr!("lock.error.key_file")));
        assert!(ask.password.is_some_and(|field| !field.wrong));
        assert_eq!(lock.key_file(cx), Some(unreadable));
        let [field, name, said, ways] = [
            "unlock-submit",
            "key-file-name",
            "key-file-wrong",
            "key-file-ways",
        ]
        .map(|part| lock.bounds(cx, part).expect(part));
        assert!(field.bottom() <= name.top(), "nothing in between");
        assert!(name.top() - field.bottom() <= px(9.));
        assert!(name.bottom() <= said.top() && said.bottom() <= ways.top());
        assert_eq!(name.left(), said.left());
    }
    lock.press(cx, &tr!("lock.key_file.another_key_file"));
    lock.answers(cx, Some(good.clone()));
    assert_eq!(lock.ask(cx).error, None);
    assert!(lock.bounds(cx, "key-file-wrong").is_none());
    lock.type_and_return(cx, "pw");
    assert!(lock.is_open(cx));
}

/// A vault that its key file alone opens. Without one there is nothing to send.
#[gpui::test]
fn a_key_file_opens_a_vault_without_a_password(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("key_file::a_key_file_opens_a_vault_without_a_password") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let key_file = lock.some_key_file("Haus.keyx", 7);
    write_vault_with_key(&lock.path, None, &key_file);
    lock.key(cx, "enter");
    assert_eq!(lock.ask(cx).error, Some(tr!("lock.error.nothing_entered")));
    lock.press(cx, &tr!("lock.key_file.use"));
    lock.answers(cx, Some(key_file));
    assert_eq!(lock.ask(cx).error, None);
    lock.key(cx, "enter");
    assert!(lock.is_open(cx));
}

/// Touch ID is the first way in and uses the key file by itself, so nothing is
/// said about it. Whoever asks for the password sees its name, and the password
/// goes with that file.
#[gpui::test]
fn the_key_file_of_touch_id_goes_with_the_password_too(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("key_file::the_key_file_of_touch_id_goes_with_the_password_too") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    let key_file = lock.some_key_file("Haus.keyx", 7);
    write_vault_with_key(&lock.path, Some("pw"), &key_file);
    // One that lies beside the vault as well is not the one that opened it.
    std::fs::write(lock.path.with_extension("key"), b"key").expect("write the key file");
    lock.touch_id_has(cx, &key_file);
    let ask = lock.ask(cx);
    assert_eq!((ask.way, ask.password), (Way::TouchId, None));
    assert_eq!(lock.ways(cx), NOTHING);
    lock.press(cx, &Way::MasterPassword.second(false));
    assert_eq!(lock.key_file(cx), Some(key_file));
    assert_eq!(lock.ways(cx), NAMED);
    assert!(lock.control(cx, &Way::TouchId.second(false)).is_some());
    lock.type_and_return(cx, "pw");
    assert!(lock.is_open(cx));
}

/// Without a key file in use, the button for one is not beside Touch ID.
#[gpui::test]
fn touch_id_without_a_key_file_does_not_ask_for_one(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    lock.press(cx, &Way::MasterPassword.second(false));
    assert_eq!(lock.key_file(cx), None);
    assert_eq!(lock.ways(cx), NOTHING);
}

/// Whoever has said that it goes without a key file may have been wrong. The way
/// to one stays, beside Touch ID and after a password that does not fit.
#[gpui::test]
fn without_a_key_file_there_is_a_way_back_to_one(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("key_file::without_a_key_file_there_is_a_way_back_to_one") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    let key_file = lock.some_key_file("Haus.keyx", 7);
    write_vault_with_key(&lock.path, Some("pw"), &key_file);
    lock.touch_id_has(cx, &key_file);
    lock.press(cx, &Way::MasterPassword.second(false));
    lock.press(cx, &tr!("lock.key_file.without"));
    assert!(lock.control(cx, &Way::TouchId.second(false)).is_some());
    assert_eq!(lock.ways(cx), ASKS);
    lock.type_and_return(cx, "pw");
    assert_eq!(lock.ask(cx).error, Some(tr!("msg.wrong_master_password")));
    assert_eq!(lock.ways(cx), ASKS);
    lock.press(cx, &tr!("lock.key_file.use"));
    lock.answers(cx, Some(key_file));
    lock.type_and_return(cx, "pw");
    assert!(lock.is_open(cx));
}

/// The key file of Touch ID is somewhere else by now. The screen names it with
/// the reason, and whatever is chosen instead is for Touch ID as well.
#[gpui::test]
fn touch_id_takes_the_key_file_that_is_chosen(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("key_file::touch_id_takes_the_key_file_that_is_chosen") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    let key_file = lock.some_key_file("Haus.keyx", 7);
    write_vault_with_key(&lock.path, Some("pw"), &key_file);
    let gone = key_file.with_file_name("gone.keyx");
    lock.touch_id_has(cx, &gone);
    lock.press(cx, &Way::TouchId.button(false));
    assert_eq!(lock.ask(cx).error, Some(tr!("lock.error.key_file")));
    assert_eq!(lock.key_file(cx), Some(gone));
    lock.press(cx, &tr!("lock.key_file.another_key_file"));
    lock.answers(cx, Some(key_file.clone()));
    assert_eq!(lock.key_file(cx), Some(key_file));
    lock.press(cx, &Way::TouchId.second(false));
    assert!(lock.is_open(cx));
}

/// The key file that is known does not open the vault with the saved password.
/// With another one that may be right after all, so Touch ID is offered again.
#[gpui::test]
fn another_key_file_gives_the_saved_password_another_try(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("key_file::another_key_file_gives_the_saved_password_another_try") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    let right = lock.some_key_file("Haus.keyx", 7);
    let wrong = lock.some_key_file("Alt.keyx", 8);
    write_vault_with_key(&lock.path, Some("pw"), &right);
    lock.touch_id_has(cx, &wrong);
    lock.press(cx, &Way::TouchId.button(false));
    assert_eq!(lock.ask(cx).error, Some(tr!("lock.error.saved_password")));
    assert!(lock.control(cx, &Way::TouchId.second(false)).is_none());
    lock.press(cx, &tr!("lock.key_file.another_key_file"));
    lock.answers(cx, Some(right));
    lock.press(cx, &Way::TouchId.second(false));
    assert!(lock.is_open(cx));
}

/// The next vault has a key file of its own or none, and one that was chosen
/// belongs to the visit it was chosen in.
#[gpui::test]
fn the_key_file_of_one_vault_is_not_named_for_the_next(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let other = lock.path.with_file_name("with-key.kdbx");
    write_vault(&other);
    let beside = other.with_extension("key");
    std::fs::write(&beside, b"key").expect("write the key file");
    let shows = |cx: &mut TestAppContext, path: &PathBuf| {
        lock.in_window(cx, |shell, window, cx| {
            shell.select_vault_path(path.clone(), window, cx);
        });
        lock.key_file(cx)
    };
    assert_eq!(shows(cx, &other), Some(beside.clone()));
    assert_eq!(shows(cx, &lock.path), None);
    lock.press(cx, &tr!("lock.key_file.use"));
    lock.answers(cx, Some(lock.some_key_file("Haus.keyx", 7)));
    assert!(lock.key_file(cx).is_some());
    assert_eq!(shows(cx, &other), Some(beside));
    assert_eq!(shows(cx, &lock.path), None);
}

/// The window behind the dialog goes on. An answer that comes once the screen
/// is about something else, or about the same vault for another time, does
/// nothing.
#[gpui::test]
fn a_late_answer_gets_nowhere(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("key_file::a_late_answer_gets_nowhere") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    let late = lock.some_key_file("Zu spät.keyx", 7);
    let other = lock.path.with_file_name("other.kdbx");
    write_vault(&other);
    let shows = |cx: &mut TestAppContext, path: &PathBuf| {
        lock.in_window(cx, |shell, window, cx| {
            shell.select_vault_path(path.clone(), window, cx);
            // Not the prompt that comes by itself.
            let state = shell.state.clone();
            state.update(cx, |state, _| state.require_biometric_confirmation());
        });
        cx.run_until_parked();
    };
    let finger = |cx: &mut TestAppContext| {
        cx.dispatch_action(lock.handle(), crate::app::actions::SubmitBiometricUnlock);
        cx.run_until_parked();
        assert!(lock.is_open(cx));
    };
    let locks = |cx: &mut TestAppContext| {
        cx.update(|cx| lock_service::lock_all(LockReason::Key, cx));
        cx.run_until_parked();
    };
    type Meanwhile<'a> = (&'a str, &'a dyn Fn(&mut TestAppContext));
    let meanwhile: [Meanwhile; 6] = [
        ("another vault", &|cx| shows(cx, &other)),
        ("the same vault, chosen again", &|cx| shows(cx, &lock.path)),
        ("another one and back", &|cx| {
            shows(cx, &other);
            shows(cx, &lock.path);
        }),
        ("a second lock", &locks),
        ("a finger", &finger),
        ("a finger, and a lock", &|cx| {
            finger(cx);
            locks(cx);
        }),
    ];
    for (case, does) in meanwhile {
        if lock.is_open(cx) {
            locks(cx);
        }
        shows(cx, &lock.path);
        lock.in_window(cx, |shell, window, cx| {
            shell.show_password_field(window, cx);
            shell.choose_a_key_file(window, cx);
        });
        cx.run_until_parked();
        open_panel::finds(true);
        does(cx);
        assert_eq!(open_panel::take(), (0, 1), "{case}");
        let before = lock.stage(cx);
        lock.answers(cx, Some(late.clone()));
        assert_eq!(lock.stage(cx), before, "{case}");
        if before.is_some() {
            assert_eq!(lock.key_file(cx), None, "{case}");
        }
        let said = lock
            .state
            .read_with(cx, |state, _| state.key_file_was_said());
        assert!(!said, "{case}");
    }
}

/// The vault opens behind the dialog, or its file turns out to be none: the dialog
/// closes. A page can lie over the screen as well, and the dialog stays. In no case
/// a field that nobody sees gets the caret.
#[gpui::test]
fn a_closed_dialog_puts_no_caret_into_a_hidden_field(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("key_file::a_closed_dialog_puts_no_caret_into_a_hidden_field") {
        return;
    }
    app(cx);
    let opened = lock(cx, TouchId::NoSensor, true);
    let key_file = opened.some_key_file("Haus.keyx", 7);
    write_vault_with_key(&opened.path, Some("pw"), &key_file);
    opened.press(cx, &tr!("lock.key_file.use"));
    opened.answers(cx, Some(key_file));
    open_panel::finds(true);
    opened.press(cx, &tr!("lock.key_file.another_key_file"));
    opened.in_window(cx, |shell, window, cx| {
        shell.show_password_field(window, cx)
    });
    opened.type_and_return(cx, "pw");
    assert!(opened.is_open(cx));
    assert_eq!(open_panel::take(), (0, 1), "it is open");
    opened.answers(cx, None);
    assert!(!opened.password_has_focus(cx));

    let covered = lock(cx, TouchId::NoSensor, true);
    covered.press(cx, &tr!("lock.key_file.use"));
    covered
        .state
        .update(cx, |state, cx| state.open_overlay(news(), cx));
    cx.run_until_parked();
    assert!(!covered.password_has_focus(cx));
    assert_eq!(open_panel::take(), (0, 0), "a page lies over it");
    covered.answers(cx, None);
    assert!(!covered.password_has_focus(cx));

    let lock = lock(cx, TouchId::NoSensor, true);
    lock.press(cx, &tr!("lock.key_file.use"));
    lock.state.update(cx, |state, cx| {
        state.set_unlock_error(UnlockFailure::Format, cx);
    });
    cx.run_until_parked();
    assert!(lock.unusable(cx).is_some());
    assert!(!lock.password_has_focus(cx));
    assert_eq!(open_panel::take(), (0, 1), "no password opens it");
    lock.answers(cx, None);
    assert!(!lock.password_has_focus(cx));
}

/// The answer comes while the vault opens or macOS asks for a finger. Nothing
/// moves under that, and what goes wrong is about the file that was sent.
#[gpui::test]
fn an_answer_while_the_vault_opens_does_nothing(cx: &mut TestAppContext) {
    app(cx);
    for opens in [true, false] {
        let lock = lock(cx, TouchId::Ready, true);
        let late = lock.some_key_file("Zu spät.keyx", 7);
        lock.in_window(cx, |shell, window, cx| {
            shell.show_password_field(window, cx);
            shell.choose_a_key_file(window, cx);
        });
        open_panel::finds(true);
        lock.state.update(cx, |state, cx| match opens {
            true => state.begin_open(lock.path.clone(), cx),
            false => assert!(state.begin_biometric_unlock(cx).is_some()),
        });
        cx.run_until_parked();
        assert_eq!(open_panel::take(), (0, 1), "opens: {opens}");
        let before = lock.stage(cx);
        lock.answers(cx, Some(late));
        assert_eq!(lock.stage(cx), before);
        assert!(!lock.password_has_focus(cx));
        assert!(
            !lock
                .state
                .read_with(cx, |state, _| state.key_file_was_said())
        );
    }
}

/// A key file from the Finder is dropped on the screen. The area says what that
/// does, and the password comes next, also where Touch ID is the first way.
#[gpui::test]
fn a_key_file_can_be_dropped_on_the_screen(cx: &mut TestAppContext) {
    app(cx);
    for touch_id in [TouchId::NoSensor, TouchId::Ready] {
        let lock = lock(cx, touch_id, true);
        let key_file = lock.some_key_file("Haus.keyx", 7);
        let position = gpui::point(px(400.), px(300.));
        let paths = gpui::ExternalPaths([key_file.clone()].into_iter().collect());
        let mut view = lock.view(cx);
        view.simulate_event(gpui::FileDropEvent::Entered { position, paths });
        view.simulate_event(gpui::FileDropEvent::Pending { position });
        cx.run_until_parked();
        assert!(lock.bounds(cx, "fp-drop-area").is_some());
        view.simulate_event(gpui::FileDropEvent::Submit { position });
        assert_eq!(lock.key_file(cx), Some(key_file), "{touch_id:?}");
        assert!(lock.password_has_focus(cx));
        assert_eq!(lock.ask(cx).error, None);
    }
}

/// Anything else that is dropped is what it was before: a vault opens, and a
/// file that is neither says so and leaves the key file alone. Where no
/// password helps, no key file does either.
#[gpui::test]
fn only_a_key_file_is_taken_for_one(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let key_file = lock.some_key_file("Haus.keyx", 7);
    lock.bring(cx, "a drop", key_file.clone());
    lock.bring(cx, "a drop", lock.some_key_file("Rechnung.pdf", 1));
    assert_eq!(lock.ask(cx).error, Some(no_vault("Rechnung.pdf")));
    assert_eq!(lock.key_file(cx), Some(key_file.clone()));
    // The answer was about the other file.
    lock.bring(cx, "a drop", key_file.clone());
    assert_eq!(lock.ask(cx).error, None);
    // A document of Keynote can be a folder with the name of a key file.
    let keynote = lock.path.with_file_name("Vortrag.key");
    std::fs::create_dir(&keynote).expect("a folder");
    lock.bring(cx, "a drop", keynote);
    assert_eq!(lock.ask(cx).error, Some(no_vault("Vortrag.key")));
    assert_eq!(lock.key_file(cx), Some(key_file.clone()));

    lock.state.update(cx, |state, cx| {
        state.set_unlock_error(UnlockFailure::Format, cx);
    });
    cx.run_until_parked();
    let why = lock.unusable(cx);
    lock.bring(cx, "a drop", key_file);
    assert!(why.is_some() && lock.unusable(cx) == why);
}

/// A name can be as long as it likes. It takes one line, and the two buttons
/// stand in the middle below it, one row or two, in both languages and at both
/// sizes of the text.
#[gpui::test]
fn a_long_name_takes_one_line(cx: &mut TestAppContext) {
    app(cx);
    for language in Language::ALL {
        shown_in::with(language, || {
            let lock = lock(cx, TouchId::NoSensor, true);
            let height = |cx: &mut TestAppContext, name: &str| {
                let file = lock.some_key_file(name, 7);
                lock.in_window(cx, |shell, window, cx| {
                    shell.use_key_file(Some(file), window, cx);
                });
                cx.run_until_parked();
                let [field, name, ways] = ["fp-capsule-field", "key-file-name", "key-file-ways"]
                    .map(|part| lock.bounds(cx, part).expect(part));
                assert!(name.left() >= field.left() && name.right() <= field.right());
                let middle = ways.center().x - field.center().x;
                assert!(middle.abs() <= px(1.), "{middle:?}");
                name.size.height
            };
            let short = height(cx, "a.keyx");
            assert_eq!(
                height(cx, &format!("{}.keyx", "Schlüssel ".repeat(20))),
                short
            );
        });
    }
}
