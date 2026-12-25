use proptest::prelude::*;

use super::*;
use crate::app::start::recall::Typed;

const GOOD: &str = "Regen tuba blechdach sieben";

fn start() -> FirstStart {
    let folders = Folders::new("/Users/anna".into(), true);
    let about = vec!["anna".to_string(), "Anna Zwiebelkuchen".to_string()];
    FirstStart::new(folders, WordLanguage::German, "Persönlich".into(), about)
}

/// The same window for `purpose`.
fn begin(purpose: Purpose) -> FirstStart {
    match purpose {
        Purpose::First => start(),
        Purpose::Another(way) => FirstStart::another(
            way,
            Folders::new("/Users/anna".into(), true),
            WordLanguage::German,
            "Persönlich".into(),
            Vec::new(),
        ),
    }
}

const FREE: fn(&Path) -> Result<(), CreateError> = |_| Ok(());

fn at_the_words() -> FirstStart {
    let mut start = start();
    start.new_vault();
    assert!(start.place_done(FREE).is_none());
    start
}

fn type_the_words(start: &mut FirstStart) {
    let words = Zeroizing::new(start.password().to_owned());
    start.recall_mut().unwrap().type_text(&words);
}

fn with_a_vault() -> FirstStart {
    let mut start = at_the_words();
    start.words_done();
    type_the_words(&mut start);
    let create = start.check().unwrap();
    assert!(start.made(&create.path, Ok(())));
    start
}

#[test]
fn a_new_vault_from_the_welcome_to_the_main_window() {
    let mut start = at_the_words();
    let words = start.words().unwrap().password().to_owned();
    start.words_done();
    assert!(start.words().is_none(), "they are not to be seen now");
    start.recall_mut().unwrap().type_text(&words);

    let create = start.check().unwrap();
    assert_eq!(
        create.path,
        Path::new("/Users/anna/FerrisPass/Persönlich.kdbx")
    );
    assert_eq!(create.name, "Persönlich");
    assert_eq!(*create.password, words);
    assert!(start.is_making());
    assert!(!format!("{create:?} {start:?}").contains(&words));

    assert!(start.made(&create.path, Ok(())));
    assert_eq!(start.step(), Step::Sheet);
    assert!(start.secret_to_copy().is_none(), "nobody has asked yet");
    start.show_secret(true);
    match start.secret_to_copy() {
        Some(ToCopy::Words(shown)) => assert_eq!(shown.password(), words),
        _ => panic!("no words to copy down"),
    }
    start.sheet_is_out();
    assert_eq!(start.step(), Step::Sheet, "now they are written down");
    start.sheet_done();
    assert_eq!(start.step(), Step::Ready);
    assert!(!start.holds_a_secret());

    start.ready_done();
    assert!(start.opens_at_login());
    start.set_opens_at_login(false);
    let end = start.finish().unwrap();
    assert_eq!(end.open_at_login, Some(false));
    assert_eq!(start.step(), Step::Over);
}

#[test]
fn leaving_before_the_switch_sets_nothing() {
    let mut start = with_a_vault();
    start.sheet_done();
    start.set_opens_at_login(false);
    assert_eq!(start.finish().unwrap().open_at_login, None);
}

#[test]
fn an_own_password_has_to_be_good_and_typed_twice() {
    let mut start = at_the_words();
    start.make_up_own();
    start.own_done();
    assert_eq!(start.step(), Step::Own, "nothing is not a password");
    start.type_own("Sommer2026");
    assert_eq!(start.judged(), Judged::Easy(TooEasy::WordWithYear));
    start.own_done();
    assert_eq!(start.step(), Step::Own);
    // The names around the vault are the first thing to try.
    for name in ["Zwiebelkuchen", "persönlich7"] {
        start.type_own(name);
        assert_eq!(start.judged(), Judged::Easy(TooEasy::OneWord), "{name}");
    }
    start.type_own(GOOD);
    assert_eq!(start.judged(), Judged::Good);
    start.own_done();
    assert!(start.takes_own());
    assert_eq!(start.own(), "");

    start
        .recall_mut()
        .unwrap()
        .type_own("Regen tuba blechdach acht");
    assert!(start.check().is_none());
    assert_eq!(start.step(), Step::Confirm);
    start.recall_mut().unwrap().type_own(GOOD);
    let create = start.check().unwrap();
    assert_eq!(*create.password, GOOD);
    start.made(&create.path, Ok(()));
    start.show_secret(true);
    assert!(matches!(start.secret_to_copy(), Some(ToCopy::Own(GOOD))));
}

#[test]
fn rolling_again_can_be_taken_back() {
    let mut start = at_the_words();
    let first = start.words().unwrap().clone();
    assert!(!start.has_words_before());
    start.words_before();
    assert!(start.words() == Some(&first));
    start.roll();
    let second = start.words().unwrap().clone();
    assert!(first != second);
    start.words_before();
    assert!(start.words() == Some(&first));
    start.words_before();
    assert!(start.words() == Some(&second));
}

#[test]
fn going_back_keeps_the_way_and_the_welcome_forgets_the_words() {
    let mut start = start();
    start.new_vault();
    start.type_name("Zuhause");
    start.choose_place(Place::ICloudDrive);
    start.place_done(FREE);
    let words = start.words().unwrap().clone();
    start.words_done();
    start.recall_mut().unwrap().type_text("ofen ");

    assert!(start.back());
    assert_eq!(start.step(), Step::Words);
    assert!(start.recall().is_empty());
    assert!(start.back());
    assert_eq!(start.step(), Step::Place);
    start.type_name("Daheim");
    start.place_done(FREE);
    assert!(
        start.words() == Some(&words),
        "somebody has just learned them"
    );

    start.back();
    start.back();
    assert_eq!(start.step(), Step::Welcome);
    assert!(!start.holds_a_secret());
    start.new_vault();
    assert_eq!(start.typed_name(), "Daheim");
    assert_eq!(start.place(), &Place::ICloudDrive);
    start.place_done(FREE);
    assert!(start.words() != Some(&words));
}

#[test]
fn a_name_that_is_taken_stops_before_the_words() {
    let mut start = start();
    start.new_vault();
    assert!(
        start
            .place_done(|file| {
                assert!(file.ends_with("Persönlich.kdbx"));
                Err(CreateError::NameTaken)
            })
            .is_none()
    );
    assert_eq!(start.step(), Step::Place);
    assert_eq!(start.failure(), Some(CreateError::NameTaken));
    start.type_name(" ");
    assert_eq!(start.failure(), None);
    assert_eq!(start.new_file(), None);
    start.place_done(FREE);
    assert_eq!(start.step(), Step::Place, "a vault needs a name");
}

#[test]
fn after_a_failure_the_password_is_not_asked_again() {
    let mut start = at_the_words();
    let words = start.words().unwrap().password().to_owned();
    start.words_done();
    type_the_words(&mut start);
    let create = start.check().unwrap();
    assert!(!start.made(&create.path, Err(CreateError::NotAllowed)));
    assert_eq!(start.step(), Step::Place);
    assert_eq!(start.failure(), Some(CreateError::NotAllowed));
    assert!(start.is_confirmed());

    start.choose_place(Place::Folder("/Volumes/STICK".into()));
    assert_eq!(start.failure(), None);
    let create = start.place_done(FREE).unwrap();
    assert_eq!(create.path, Path::new("/Volumes/STICK/Persönlich.kdbx"));
    assert_eq!(*create.password, words);
    assert!(start.made(&create.path, Ok(())));
    assert_eq!(start.step(), Step::Sheet);
}

#[test]
fn a_lock_forgets_the_words_wherever_they_are() {
    let mut start = at_the_words();
    start.lock();
    assert_eq!((start.step(), start.holds_a_secret()), (Step::Place, false));

    let mut start = with_a_vault();
    start.show_secret(true);
    start.lock();
    assert_eq!(start.step(), Step::Sheet, "the sheet itself needs none");
    assert!(!start.has_secret_to_copy() && start.secret_to_copy().is_none());
    start.sheet_done();
    assert_eq!(start.step(), Step::Ready);
}

#[test]
fn a_lock_while_the_vault_is_made_leaves_it_locked() {
    let making = || {
        let mut start = at_the_words();
        start.words_done();
        type_the_words(&mut start);
        let create = start.check().unwrap();
        start.lock();
        assert!(!start.holds_a_secret());
        (start, create)
    };
    let (mut start, create) = making();
    assert!(!start.made(&create.path, Ok(())), "it stays locked");
    assert_eq!(start.step(), Step::Sheet);
    assert_eq!(start.vault().unwrap().file(), create.path);
    assert!(!start.has_secret_to_copy());

    // Nothing was made, and nobody knows the words any more.
    let (mut start, create) = making();
    start.made(&create.path, Err(CreateError::NoRoom));
    assert!(!start.is_confirmed());
    assert!(start.place_done(FREE).is_none());
    assert_eq!(start.step(), Step::Words);
}

#[test]
fn a_file_can_be_taken_until_there_is_a_vault() {
    let file = Path::new("/Users/anna/Passwörter.KDBX");
    let mut start = at_the_words();
    assert!(start.take_file(file));
    assert_eq!(
        (start.step(), start.holds_a_secret()),
        (Step::Unlock, false)
    );
    assert_eq!(start.chosen(), Some(file));
    let contents = Contents {
        entries: 214,
        folders: 9,
        sap_systems: 0,
        remote: 0,
        read_only: false,
    };
    start.unlocked(contents);
    assert_eq!(start.step(), Step::Ready);
    assert_eq!(start.vault().unwrap().file(), file);
    assert!(!start.take_file(file), "that is for the main window");
    assert!(!with_a_vault().take_file(file));
}

#[test]
fn another_kind_of_file_is_named_and_changes_nothing() {
    let photo = Path::new("/Users/anna/Katze.jpg");
    let mut start = at_the_words();
    let words = start.words().unwrap().clone();
    assert!(!start.take_file(photo));
    assert_eq!(start.step(), Step::Words);
    assert!(start.words() == Some(&words));

    let mut start = self::start();
    start.take_file(photo);
    assert_eq!(start.step(), Step::Open);
    let trouble = FileTrouble::NotKeePass("Katze.jpg".to_string());
    assert_eq!(start.file_trouble(), Some(&trouble));
    start.back();
    start.existing_file();
    assert_eq!(start.file_trouble(), None);
    // A folder has no ending, and neither has a file called ".kdbx".
    for other in ["/Users/anna/Ordner", "/Users/anna/.kdbx", "/"] {
        assert!(!start.take_file(Path::new(other)), "{other}");
    }
}

#[test]
fn a_file_that_does_not_come_out_of_icloud_can_be_chosen_again() {
    let in_icloud = start().folders().icloud_drive().join("Alt.kdbx");
    for (file, from_icloud) in [(in_icloud, true), ("/Volumes/STICK/Alt.kdbx".into(), false)] {
        let mut start = start();
        start.existing_file();
        start.take_file(&file);
        assert!(!start.not_fetched(), "this page says it itself");
        assert_eq!(start.step(), Step::Open);
        let trouble = FileTrouble::NotFetched { from_icloud };
        assert_eq!(start.file_trouble(), Some(&trouble));
        assert!(start.take_file(&file));
        assert_eq!(start.file_trouble(), None);
    }
    let mut start = with_a_link();
    assert!(start.not_fetched(), "the pages of the shared vault have to");
    assert_eq!((start.step(), start.file_trouble()), (Step::Join, None));
}

#[test]
fn back_from_a_shared_vault_is_where_somebody_came_from() {
    let mut start = start();
    start.join();
    start.back();
    assert_eq!(start.step(), Step::Welcome);
    start.existing_file();
    start.not_here();
    start.join();
    start.joined(Path::new("/a/shared.kdbx"));
    for step in [Step::Join, Step::Elsewhere, Step::Open, Step::Welcome] {
        assert!(start.back());
        assert_eq!(start.step(), step);
    }
}

/// Everything a window can ask for.
#[test]
fn a_shared_vault_goes_through_the_same_lock_screen() {
    let copy = Path::new("/Users/anna/FerrisPass/Team.kdbx");
    let mut start = start();
    start.joined(copy);
    assert_eq!(start.step(), Step::Welcome, "nobody asked for one");
    start.join();
    start.joined(copy);
    assert_eq!((start.step(), start.chosen()), (Step::Unlock, Some(copy)));
    assert!(start.is_joining());
    assert!(start.back());
    assert_eq!(start.step(), Step::Join, "not to the files on this Mac");
    start.joined(copy);
    start.unlocked(CONTENTS);
    assert!(matches!(
        start.vault(),
        Some(Vault::Existing { shared: true, .. })
    ));
    assert!(!start.is_joining());

    // A file from this Mac afterwards is no shared one.
    let mut start = with_a_link();
    assert!(start.take_file(Path::new("/a/b.kdbx")));
    assert!(!start.is_joining());
}

fn with_a_link() -> FirstStart {
    let mut start = start();
    start.join();
    start.joined(Path::new("/a/shared.kdbx"));
    start
}

#[derive(Clone, Debug)]
enum Do {
    NewVault,
    ExistingFile,
    Back,
    TypeName(&'static str),
    Choose(Place),
    PlaceDone { taken: bool },
    Roll,
    WordsBefore,
    WordsDone,
    MakeUpOwn,
    UseWords,
    TypeOwn(&'static str),
    OwnDone,
    Type(&'static str),
    TypeRight,
    Backspace,
    TypeOwnAgain(&'static str),
    Check,
    LookAgain,
    Made(Result<(), CreateError>),
    Show(bool),
    SheetIsOut,
    SheetDone,
    NotHere,
    TakeFile(&'static str),
    Fetches,
    NotFetched,
    Join,
    Joined,
    Unlocked,
    GoesOn,
    ReadyDone,
    Switch(bool),
    Finish,
    Lock,
}

fn anything() -> impl Strategy<Value = Do> {
    let going = prop_oneof![
        Just(Do::NewVault),
        Just(Do::ExistingFile),
        Just(Do::Back),
        Just(Do::WordsDone),
        Just(Do::OwnDone),
        Just(Do::MakeUpOwn),
        Just(Do::UseWords),
        Just(Do::LookAgain),
        Just(Do::NotHere),
        Just(Do::SheetIsOut),
        Just(Do::SheetDone),
        Just(Do::ReadyDone),
        Just(Do::Finish),
        Just(Do::Unlocked),
        Just(Do::GoesOn),
        Just(Do::Fetches),
        Just(Do::NotFetched),
        Just(Do::Join),
        Just(Do::Joined),
        Just(Do::Lock),
    ];
    let typing = prop_oneof![
        prop::sample::select(&["Zuhause", "", "a/b", "."][..]).prop_map(Do::TypeName),
        prop::sample::select(&[GOOD, "Sommer2026", ""][..]).prop_map(Do::TypeOwn),
        prop::sample::select(&["ofen ", " ", "x", "ofen kurve lachs fahne tal "][..])
            .prop_map(Do::Type),
        Just(Do::TypeRight),
        Just(Do::Backspace),
        prop::sample::select(&[GOOD, "nein", ""][..]).prop_map(Do::TypeOwnAgain),
        Just(Do::Roll),
        Just(Do::WordsBefore),
    ];
    let place = prop_oneof![
        Just(Do::Choose(Place::ThisMac)),
        Just(Do::Choose(Place::ICloudDrive)),
        Just(Do::Choose(Place::Folder("/Volumes/STICK".into()))),
    ];
    let failure = prop::sample::select(
        &[
            CreateError::NameTaken,
            CreateError::NotAllowed,
            CreateError::NoRoom,
            CreateError::FolderMissing,
            CreateError::NotReadable,
            CreateError::Other,
        ][..],
    );
    prop_oneof![
        4 => going,
        3 => typing,
        1 => place,
        3 => prop::bool::weighted(0.2).prop_map(|taken| Do::PlaceDone { taken }),
        3 => Just(Do::Check),
        2 => Just(Do::Made(Ok(()))),
        1 => failure.prop_map(|why| Do::Made(Err(why))),
        1 => any::<bool>().prop_map(Do::Show),
        1 => any::<bool>().prop_map(Do::Switch),
        1 => prop::sample::select(&["/a/b.kdbx", "/a/b.txt"][..]).prop_map(Do::TakeFile),
    ]
}

const PURPOSES: [Purpose; 4] = [
    Purpose::First,
    Purpose::Another(Way::New),
    Purpose::Another(Way::Join),
    Purpose::Another(Way::File),
];

/// The disk and the background, for a walk.
#[derive(Default)]
struct World {
    /// What was handed out to make a vault, until its answer is in.
    under_way: Option<Create>,
    /// The password was typed from memory for the file under way.
    vaults: usize,
}

const CONTENTS: Contents = Contents {
    entries: 3,
    folders: 1,
    sap_systems: 0,
    remote: 0,
    read_only: false,
};

fn act(start: &mut FirstStart, world: &mut World, action: Do) {
    let create = match action {
        Do::NewVault => return start.new_vault(),
        Do::ExistingFile => return start.existing_file(),
        Do::Back => {
            start.back();
            return;
        }
        Do::TypeName(name) => return start.type_name(name),
        Do::Choose(place) => return start.choose_place(place),
        Do::PlaceDone { taken } => start.place_done(|_| match taken {
            true => Err(CreateError::NameTaken),
            false => Ok(()),
        }),
        Do::Roll => return start.roll(),
        Do::WordsBefore => return start.words_before(),
        Do::WordsDone => return start.words_done(),
        Do::MakeUpOwn => return start.make_up_own(),
        Do::UseWords => return start.use_words(),
        Do::TypeOwn(text) => return start.type_own(text),
        Do::OwnDone => return start.own_done(),
        Do::Type(text) => match start.recall_mut().map(|recall| recall.type_text(text)) {
            Some(Typed::Check) => start.check(),
            _ => return,
        },
        Do::TypeRight => {
            let password = Zeroizing::new(start.password().to_owned());
            let own = start.takes_own();
            if let Some(recall) = start.recall_mut() {
                *recall = Recall::default();
                if own {
                    recall.type_own(&password);
                } else {
                    recall.type_text(&password);
                }
            }
            return;
        }
        Do::Backspace => {
            if let Some(recall) = start.recall_mut() {
                recall.backspace();
            }
            return;
        }
        Do::TypeOwnAgain(text) => {
            if let Some(recall) = start.recall_mut() {
                recall.type_own(text);
            }
            return;
        }
        Do::Check => start.check(),
        Do::LookAgain => return start.look_again(),
        Do::Made(answer) => {
            if let Some(create) = world.under_way.take() {
                world.vaults += usize::from(answer.is_ok());
                start.made(&create.path, answer);
            }
            return;
        }
        Do::Show(shows) => return start.show_secret(shows),
        Do::SheetIsOut => return start.sheet_is_out(),
        Do::SheetDone => return start.sheet_done(),
        Do::NotHere => return start.not_here(),
        Do::TakeFile(file) => {
            start.take_file(Path::new(file));
            return;
        }
        Do::Fetches => return start.fetches(Path::new("/a/cloud.kdbx")),
        Do::Unlocked => return start.unlocked(CONTENTS),
        Do::GoesOn => return start.goes_on_in_the_main_window(),
        Do::NotFetched => {
            start.not_fetched();
            return;
        }
        Do::Join => return start.join(),
        Do::Joined => return start.joined(Path::new("/a/shared.kdbx")),
        Do::ReadyDone => return start.ready_done(),
        Do::Switch(on) => return start.set_opens_at_login(on),
        Do::Finish => {
            start.finish();
            return;
        }
        Do::Lock => return start.lock(),
    };
    if let Some(create) = create {
        assert!(world.under_way.is_none(), "one vault at a time");
        assert_eq!(world.vaults, 0, "one vault and no second one");
        world.under_way = Some(create);
    }
}

/// The straight way on from every page.
fn on(step: Step, purpose: Purpose) -> Vec<Do> {
    match step {
        Step::Open if purpose.is_another() => vec![Do::Fetches],
        Step::Unlock if purpose == Purpose::Another(Way::File) => vec![Do::GoesOn],
        Step::Welcome => vec![Do::NewVault],
        Step::Place => vec![Do::TypeName("Zuhause"), Do::PlaceDone { taken: false }],
        Step::Words => vec![Do::WordsDone],
        Step::Own => vec![Do::TypeOwn(GOOD), Do::OwnDone],
        Step::Confirm => vec![Do::TypeRight, Do::Check],
        Step::Sheet => vec![Do::SheetDone],
        Step::Elsewhere | Step::Open => vec![Do::TakeFile("/a/b.kdbx")],
        Step::Join => vec![Do::Joined],
        Step::Unlock => vec![Do::Unlocked],
        Step::Ready => vec![Do::ReadyDone],
        Step::Reach | Step::Over => vec![Do::Finish],
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 400, ..ProptestConfig::default() })]

    #[test]
    fn any_way_through_keeps_the_rules(
        purpose in prop::sample::select(&PURPOSES[..]),
        walk in prop::collection::vec(anything(), 1..60),
    ) {
        let mut start = begin(purpose);
        let another = purpose.is_another();
        let mut world = World::default();
        for action in walk {
            let before = (start.step(), start.is_making());
            let answers = matches!(action, Do::Made(_));
            act(&mut start, &mut world, action);

            // Secrets are only where they are needed.
            let step = start.step();
            let needed = matches!(
                step,
                Step::Place | Step::Words | Step::Own | Step::Confirm | Step::Sheet
            );
            prop_assert!(needed || !start.holds_a_secret(), "{step:?}");
            prop_assert!(start.words().is_none() || step == Step::Words);
            prop_assert!(start.own().is_empty() || step == Step::Own);
            prop_assert!(start.secret_to_copy().is_none() || step == Step::Sheet);

            // The page stands still while the vault is made, and the two
            // agree about it.
            prop_assert_eq!(start.is_making(), world.under_way.is_some());
            if before.1 && !answers {
                prop_assert!(step == before.0 || another && step == Step::Over);
            }

            // One more vault has no welcome and no last two pages, and once it
            // is over nothing begins again. Only one that is a file has a page
            // for that.
            if another {
                let only_first = matches!(
                    step,
                    Step::Welcome | Step::Elsewhere | Step::Ready | Step::Reach
                );
                let is_a_file = purpose == Purpose::Another(Way::File);
                let of_a_file = matches!(step, Step::Open | Step::Unlock | Step::Over);
                prop_assert!(!only_first, "{step:?}");
                let fits = if is_a_file { of_a_file } else { step != Step::Open };
                prop_assert!(fits, "{step:?} for {purpose:?}");
                prop_assert!(before.0 != Step::Over || step == Step::Over);
                prop_assert!(!start.files_are_for_it());
                prop_assert_eq!(start.takes_a_file(), step != Step::Over);
            }

            // A sheet needs a vault, and the vault needs the confirm step.
            if matches!(step, Step::Sheet) {
                prop_assert_eq!(world.vaults, 1);
            }
            if world.vaults == 1 {
                let after = matches!(
                    step,
                    Step::Sheet | Step::Ready | Step::Reach | Step::Over
                );
                let is_new = matches!(start.vault(), Some(Vault::New { .. }));
                prop_assert!(after && (is_new || another && step == Step::Over));
            }
            if !another && matches!(step, Step::Ready | Step::Reach | Step::Over) {
                prop_assert!(start.vault().is_some());
            }
            if let Some(create) = &world.under_way {
                prop_assert!(create.password.split_whitespace().count() >= 4);
                prop_assert!(create.path.is_absolute());
            }
            prop_assert_eq!(start.chosen().is_some(), step == Step::Unlock);
            let shared = start.chosen() == Some(Path::new("/a/shared.kdbx"));
            prop_assert_eq!(start.is_joining(), step == Step::Join || shared);

            // Before there is a vault, back leads out of everything.
            if matches!(step, Step::Open | Step::Elsewhere | Step::Join | Step::Unlock) {
                let mut left = 0;
                let mut out = FirstStart {
                    step,
                    shared: start.shared,
                    joins_from_elsewhere: start.joins_from_elsewhere,
                    ..begin(purpose)
                };
                while out.back() {
                    left += 1;
                    prop_assert!(left <= 4);
                }
                let out_of_it = if another { Step::Over } else { Step::Welcome };
                prop_assert_eq!(out.step(), out_of_it);
            }
        }

        // There is a way on from wherever this ended.
        for _ in 0..12 {
            if start.is_making() {
                act(&mut start, &mut world, Do::Made(Ok(())));
                continue;
            }
            if start.step() == Step::Over {
                break;
            }
            for action in on(start.step(), purpose) {
                act(&mut start, &mut world, action);
            }
        }
        prop_assert_eq!(start.step(), Step::Over);
        prop_assert!(!start.holds_a_secret());
    }
}
