//! What the list of the earlier versions says, and what the page of one of
//! them offers.

use super::super::versions::{BringsBack, OneVersion, Shows, VersionList, WayBack};
use super::*;
use crate::custom_icon::tests::png;
use crate::keepass::append_version;
use crate::launch::sap::{KEY_CLIENT, KEY_HOST, KEY_SID};
use crate::ui::vm::question::QUESTION_RESTS;

/// The bookshop as a household has it for years: with a new password now and
/// then, and once with everything new.
fn shop() -> VaultDocument {
    let mut document = household();
    change_shop(&mut document, |mut entry| {
        entry.set_protected(fields::PASSWORD, "pw-first");
        entry.set_protected("PIN", "0815");
        entry.set_protected(fields::OTP, "JBSWY3DPEHPK3PXP");
        entry.times.last_modification = None;
        step(&mut entry, at(2, 9, 5), |entry| {
            entry.set_protected(fields::PASSWORD, "pw-second");
            entry.set_unprotected(fields::USERNAME, "nora");
            entry.set_unprotected(fields::NOTES, "Pick it up at the market.");
            entry.set_unprotected("Kundennummer", "4711");
            entry.tags = vec!["books".into()];
        });
        step(&mut entry, at(22, 23, 59), |entry| {
            entry.set_protected(fields::PASSWORD, "pw-third");
            entry.set_unprotected(fields::URL, "https://books.example");
        });
        step(&mut entry, at(23, 0, 1), |entry| {
            entry.set_unprotected("Kundennummer", "4712");
        });
    });
    document
}

type Entry<'a> = ::keepass::db::EntryMut<'a>;

fn step(entry: &mut Entry<'_>, at: DateTime<Local>, change: impl FnOnce(&mut Entry<'_>)) {
    append_version(entry);
    change(entry);
    entry.times.last_modification = Some(at.to_utc().naive_utc());
}

fn change_shop(document: &mut VaultDocument, change: impl FnOnce(Entry<'_>)) {
    document.synced_for_test(|database| {
        let shop = database.iter_all_entries();
        let mut shop = shop.filter(|entry| entry.get_title() == Some("Buchladen"));
        let id = shop.next().expect("the shop").id();
        drop(shop);
        change(database.entry_mut(id).expect("the shop"));
    });
}

impl Window {
    fn versions(&self) -> &VersionList {
        match &self.vm.versions().expect("the versions").shows {
            Shows::List(list) => list,
            Shows::One(_) => panic!("the list"),
        }
    }

    fn as_it_is(&self) -> String {
        let now = &self.versions().now;
        let time = now.time.as_deref().unwrap_or("-");
        format!("{} | {time} | {}", now.day, now.what)
    }

    fn version(&self) -> (&DetailVm, &OneVersion) {
        let page = self.vm.versions().expect("the versions");
        match &page.shows {
            Shows::One(one) => (&page.page, one),
            Shows::List(_) => panic!("one version"),
        }
    }

    fn open_versions(&mut self) {
        self.vm.open_versions();
        self.refresh();
    }

    fn open_version(&mut self, number: usize) {
        self.vm.open_version(number);
        self.refresh();
    }

    fn says(&self) -> Vec<String> {
        let rows = self.versions().rows.iter();
        rows.map(|row| {
            let time = row.time.as_deref().unwrap_or("-");
            format!("{} | {time} | {}", row.day, row.what)
        })
        .collect()
    }
}

fn open_shop() -> Window {
    let mut window = open(shop());
    window.pick("Buchladen");
    window
}

/// The time as the app writes it.
fn clock(at: DateTime<Local>) -> String {
    crate::i18n::fmt::time(&at)
}

#[test]
fn a_line_says_when_it_was_and_what_was_different_after_it() {
    let [late, morning] = [at(22, 23, 59), at(2, 9, 5)].map(clock);
    let mut window = open_shop();
    assert_eq!(
        window.entry().earlier_versions.as_deref(),
        Some("3 earlier versions")
    );
    window.open_versions();
    assert_eq!(
        window.says(),
        [
            format!("yesterday | {late} | Kundennummer"),
            format!("2026-12-02 | {morning} | Password and Website"),
            "no date | - | Password, User name, Notes and 2 more".into(),
        ]
    );
    assert_eq!(
        window.versions().rows[1].says,
        format!("As of 2026-12-02, {morning}, changed after that: Password and Website")
    );
    let german = in_german(|| {
        window.refresh();
        window.says()
    });
    assert_eq!(
        german,
        [
            format!("gestern | {late} | Kundennummer"),
            format!("2026-12-02 | {morning} | Passwort und Website"),
            "ohne Datum | - | Passwort, Benutzer, Notizen und 2 weitere".into(),
        ]
    );
}

/// The first line says since when the entry is as it is. It is no version, so
/// it has no number and is not counted. It stands under "Changed after that" and
/// says nothing else there, and to VoiceOver, which reads no head, what it is.
#[test]
fn the_entry_as_it_is_stands_over_its_versions() {
    let mut window = open_shop();
    window.open_versions();
    let late = clock(at(23, 0, 1));
    assert_eq!(
        window.as_it_is(),
        format!("today | {late} | Nothing, this is the entry now")
    );
    assert_eq!(
        window.versions().now.says,
        format!("Current version, today, {late}")
    );
    assert_eq!(window.versions().rows.len(), 3);
    window.change(|document| {
        change_shop(document, |mut entry| entry.times.last_modification = None);
    });
    let german = in_german(|| {
        window.refresh();
        (window.as_it_is(), window.versions().now.says.clone())
    });
    assert_eq!(
        german.0,
        "ohne Datum | - | Nichts, so ist der Eintrag jetzt"
    );
    assert_eq!(german.1, "Jetziger Stand, ohne Datum");
}

/// The head of a version is the version: what the entry was called then, and
/// its picture. The list is about the entry of today.
#[test]
fn the_head_shows_the_title_and_the_picture_of_then() {
    let mut window = open_shop();
    window.change(|document| {
        change_shop(document, |mut entry| {
            step(&mut entry, at(23, 9, 0), |entry| {
                entry.set_icon_custom_new(png(32, 32));
            });
            step(&mut entry, at(23, 10, 0), |entry| {
                entry.set_unprotected(fields::TITLE, "Lesestoff");
                entry.set_icon_none();
            });
        });
    });
    window.refresh();
    window.open_versions();
    assert_eq!(window.versions().rows[0].what, "Name and Icon");
    let head = |window: &Window| {
        let page = &window.vm.versions().expect("the versions").page;
        (page.title.to_string(), page.icon.is_some())
    };
    assert_eq!(head(&window), ("Lesestoff".into(), false));
    for (number, picture) in [(0, true), (1, false)] {
        window.open_version(number);
        assert_eq!(head(&window), ("Buchladen".into(), picture), "{number}");
        window.vm.leave_version();
        window.refresh();
    }
}

/// The day goes by the clock on the wall, and the words change at midnight.
#[test]
fn today_is_yesterday_after_midnight() {
    let mut window = open_shop();
    let entry = |mut entry: Entry<'_>| {
        step(&mut entry, at(23, 10, 0), |entry| {
            entry.set_protected("PIN", "0816");
        });
    };
    window.change(|document| change_shop(document, entry));
    window.refresh();
    window.open_versions();
    let early = clock(at(23, 0, 1));
    assert_eq!(window.says()[0], format!("today | {early} | PIN"));
    window.around.now = at(24, 0, 0);
    window.refresh();
    assert_eq!(window.says()[0], format!("yesterday | {early} | PIN"));
}

/// The page says what will change before anybody presses anything, and shows
/// the values of then.
#[test]
fn a_version_shows_what_it_holds_and_what_would_change() {
    let mut window = open_shop();
    window.open_versions();
    window.open_version(2);
    let (page, one) = window.version();
    let ids: Vec<_> = page.fields.iter().map(|field| field.id.clone()).collect();
    assert_eq!(
        ids,
        [
            FieldId::User,
            FieldId::Password,
            FieldId::Address,
            FieldId::Custom("PIN".into())
        ],
        "no line for a one-time code"
    );
    assert_eq!(page.what.as_deref(), Some("Earlier version, no date"));
    let facts: Vec<_> = page.facts.iter().map(|fact| fact.value.as_ref()).collect();
    assert_eq!(facts, ["set up"], "the code is named and not shown");
    let WayBack::Offered { label, says, asks } = &one.back else {
        panic!("it can come back");
    };
    assert!(!asks);
    assert_eq!(label, "Bring this version back");
    assert_eq!(
        says,
        "Changes: Password, User name, Website and 3 more. The entry as it is now becomes an earlier \
         version."
    );
}

/// "Changes: Files" alone would not say which. Names only, and no more of
/// them than a line holds.
#[test]
fn a_version_names_its_tags_and_files() {
    let mut window = open_shop();
    window.change(|document| {
        change_shop(document, |mut entry| {
            entry.tags = vec!["books".into(), "favorite".into(), "winter".into()];
            for number in 1..=7 {
                let file = ::keepass::db::Value::protected(b"what is in it".to_vec());
                entry.add_attachment(format!("page {number}.pdf"), file);
            }
            step(&mut entry, at(23, 9, 0), |entry| {
                entry.tags.clear();
                for number in 1..=7 {
                    entry.remove_attachment_by_name(&format!("page {number}.pdf"));
                }
            });
        });
    });
    window.refresh();
    window.open_versions();
    window.open_version(0);
    let (page, _) = window.version();
    let facts: Vec<_> = page.facts.iter().collect();
    let facts = facts
        .iter()
        .map(|fact| format!("{}: {}", fact.label, fact.value));
    let facts: Vec<_> = facts.collect();
    assert_eq!(facts, ["One-time code: set up", "Tags: books and winter",]);
    let first = [
        "page 1.pdf",
        "page 2.pdf",
        "page 3.pdf",
        "page 4.pdf",
        "page 5.pdf",
    ];
    let files = |window: &Window| {
        let files = &window.version().0.files;
        let names = files.lines.iter().map(|line| line.name.to_string());
        (names.collect::<Vec<_>>(), files.more.clone())
    };
    assert_eq!(
        files(&window),
        (
            first.map(String::from).to_vec(),
            Some("2 more files".into())
        )
    );
    window.vm.more_files();
    window.refresh();
    let (names, more) = files(&window);
    assert_eq!((names.len(), more), (7, None));
    window.vm.leave_version();
    window.refresh();
    window.open_version(0);
    assert_eq!(files(&window).0.len(), 7, "the same version");
}

/// Nothing of the entry of today is on the page of a version.
#[test]
fn a_version_offers_nothing_but_its_values() {
    let mut window = open_shop();
    window.open_versions();
    for open in [None, Some(1)] {
        if let Some(number) = open {
            window.open_version(number);
        }
        let page = &window.vm.versions().expect("the versions").page;
        assert!(page.action.is_none() && page.second.is_none());
        assert!(page.notice.is_none() && page.first_step.is_none());
        assert!(page.question.is_none() && page.changed.is_none());
        assert!(page.earlier_versions.is_none(), "no way to the same list");
        assert!(window.page().entry().is_none(), "and no key finds an entry");
    }
}

#[test]
fn a_version_that_is_the_same_has_no_button() {
    let mut window = open_shop();
    window.change(|document| {
        change_shop(document, |mut entry| {
            append_version(&mut entry);
            entry.times.last_access = Some(at(23, 8, 0).to_utc().naive_utc());
        });
    });
    window.refresh();
    window.open_versions();
    assert_eq!(window.versions().rows[0].what, "nothing");
    window.open_version(0);
    let (_, one) = window.version();
    assert!(one.back == WayBack::None("This version is the same as the entry now.".into()));
    assert!(window.vm.press_bring_back(Instant::now()) == BringsBack::Nothing);
}

/// The last change of the entry is on its way into the file, or did not get
/// there. The page says so in the place of the button, and has it again as soon
/// as the file has the change.
#[test]
fn nothing_comes_back_while_a_change_waits_for_the_file() {
    let mut window = open_shop();
    let shop = window.vm.selected().expect("the shop").clone();
    window.change(|document| {
        let mut editing = document.edit_entry(shop.as_str()).expect("the shop");
        let opened = editing.in_vault().expect("the shop");
        let (mut mine, folder) = (opened.fields().clone(), opened.group_id().to_string());
        mine.notes = "Closed on Mondays.".into();
        let saved = document.save_editing(&mut editing, &mine, &folder, None, false);
        saved.expect("it is in the open vault");
    });
    window.refresh();
    window.open_versions();
    window.open_version(1);
    let why = "Your last change to this entry is not saved yet. After that you can bring back \
               an earlier version.";
    assert!(window.version().1.back == WayBack::None(why.into()));
    assert!(window.vm.press_bring_back(Instant::now()) == BringsBack::Nothing);

    window.change(|document| document.note_in_file(document.generation()));
    assert!(window.refresh().page);
    assert_eq!(window.version().1.number, 1, "it stays open");
    assert!(matches!(window.version().1.back, WayBack::Offered { .. }));
}

/// A vault that keeps fewer versions, or none.
#[test]
fn what_a_vault_does_not_keep_is_said_first() {
    let changes = "Changes: Password, Website and Kundennummer.";
    let kept = "The entry as it is now becomes an earlier version.";
    let one_goes = "1 older version is deleted, because this vault does not keep that many.";
    for (cap, expected) in [
        (3, format!("{changes} {kept}")),
        (2, format!("{changes} {kept} {one_goes}")),
        (0, changes.to_string()),
    ] {
        let mut window = open_shop();
        window.change(|document| {
            document.synced_for_test(|database| {
                database.meta.history_max_items = Some(cap);
            });
        });
        window.refresh();
        window.open_versions();
        window.open_version(1);
        let (_, one) = window.version();
        let WayBack::Offered { label, says, asks } = &one.back else {
            panic!("it can come back");
        };
        assert_eq!(says, &expected, "{cap}");
        assert_eq!(*asks, cap == 0, "{cap}: only this one asks first");
        assert_eq!(label.ends_with('\u{2026}'), *asks, "{cap}");
    }
}

#[test]
fn the_question_names_what_is_lost() {
    let mut window = open_shop();
    window.change(|document| {
        document.synced_for_test(|database| database.meta.history_max_items = Some(0));
    });
    window.refresh();
    window.open_versions();
    window.open_version(1);
    let now = Instant::now();
    assert!(window.vm.press_bring_back(now) == BringsBack::Asked);
    window.refresh();
    let (_, one) = window.version();
    assert!(
        one.back
            == WayBack::Asks(
                "This vault keeps no earlier versions. The entry as it is now and 2 other \
                 versions will be lost."
                    .into()
            )
    );
    assert!(window.vm.asks());
    let german = in_german(|| {
        window.around.now = at(23, 12, 0);
        window.refresh();
        match &window.version().1.back {
            WayBack::Asks(says) => says.clone(),
            _ => panic!("it asks"),
        }
    });
    assert_eq!(
        german,
        "Dieser Tresor hebt keine früheren Versionen auf. Der jetzige Stand und 2 andere \
         Versionen gehen dabei verloren."
    );
    window.vm.answer_no();
    window.refresh();
    assert!(matches!(window.version().1.back, WayBack::Offered { .. }));
}

/// The limit of a vault can change while the entry stays as it is. What the
/// page says is another thing then, so a press counts only once that was read,
/// and a question that has no reason any more is gone: Escape answers nothing
/// nobody sees.
#[test]
fn what_a_version_costs_can_change_with_the_vault() {
    let keeps = |most: isize| {
        move |database: &mut ::keepass::Database| {
            database.meta.history_max_items = Some(most);
        }
    };
    for (case, asks, most) in [("fewer are kept", false, 2), ("they are again", true, 10)] {
        let mut window = open_shop();
        if asks {
            window.change(|document| document.synced_for_test(keeps(0)));
            window.refresh();
        }
        window.open_versions();
        window.open_version(1);
        if asks {
            assert!(window.vm.press_bring_back(Instant::now()) == BringsBack::Asked);
            window.refresh();
        }
        assert_eq!(window.vm.asks(), asks, "{case}");
        let (before, seen) = (window.vm.the_versions(), window.vm.shown_versions());
        window.change(|document| document.synced_for_test(keeps(most)));
        window.refresh();
        assert!(
            window.vm.shown_versions() == seen,
            "{case}: still that version"
        );
        assert!(window.vm.the_versions() != before, "{case}: something else");
        assert!(!window.vm.asks(), "{case}");
        let (_, one) = window.version();
        assert!(!matches!(one.back, WayBack::Asks(_)), "{case}");
        let builds = window.vm.builds().page;
        window.refresh();
        assert_eq!(window.vm.builds().page, builds, "{case}: built once");
    }
}

/// A folder goes to the trash, and nothing about the entry in it is new. The
/// page of the version goes, and its question with it.
#[test]
fn no_question_about_a_version_stays_for_an_entry_in_the_trash() {
    let mut window = open_shop();
    window.change(|document| {
        document.synced_for_test(|database| database.meta.history_max_items = Some(0));
    });
    window.refresh();
    window.open_versions();
    window.open_version(1);
    assert!(window.vm.press_bring_back(Instant::now()) == BringsBack::Asked);
    window.refresh();
    assert!(window.vm.asks());
    window.change(|document| {
        document.synced_for_test(|database| {
            database.meta.recyclebin_enabled = Some(true);
            database.meta.recyclebin_uuid = Some(database.root().id().uuid());
        });
    });
    window.refresh();
    assert!(!window.vm.asks() && window.vm.shown_versions().is_none());
    assert!(window.vm.press_bring_back(Instant::now()) == BringsBack::Nothing);
}

/// A yes counts once the question was there to be read.
#[test]
fn a_question_takes_no_answer_before_it_was_read() {
    let mut window = open_shop();
    window.change(|document| {
        document.synced_for_test(|database| database.meta.history_max_items = Some(0));
    });
    window.refresh();
    window.open_versions();
    window.open_version(1);
    let now = Instant::now();
    assert!(window.vm.press_bring_back(now) == BringsBack::Asked);
    window.refresh();
    let read = now + QUESTION_RESTS;
    assert!(
        window.vm.press_bring_back(read) == BringsBack::Nothing,
        "it was not on the screen"
    );
    let question = window.vm.version_question().expect("a question");
    question.question_drawn(now);
    assert!(window.vm.press_bring_back(now) == BringsBack::Nothing);
    let answer = window.vm.press_bring_back(read);
    assert!(matches!(
        answer,
        BringsBack::Run {
            number: 1,
            lose_now: true,
            ..
        }
    ));
}

/// Whatever takes the page of a version away covers what it showed.
#[test]
fn a_secret_of_a_version_goes_with_its_page() {
    type Way = fn(&mut Window);
    let ways = [
        ("to the list", (|window| window.vm.leave_version()) as Way),
        ("to the entry", |window| window.vm.close_versions()),
        ("to another version", |window| window.vm.open_version(0)),
        ("what is read anew", |window| {
            window.vm.read_versions_again();
        }),
        ("a sync", |window| {
            window.change(|document| {
                change_shop(document, |mut entry| {
                    step(&mut entry, at(23, 9, 0), |entry| {
                        entry.set_protected("Password", "from another Mac");
                    });
                });
            });
            window.refresh();
        }),
        ("a click on the row of the entry", |window| {
            window.pick("Buchladen");
            assert!(window.vm.versions().is_none(), "it leads to the entry");
        }),
    ];
    for (case, goes) in ways {
        let mut window = open_shop();
        window.open_versions();
        window.open_version(1);
        let now = Instant::now();
        window.vm.reveal_in_version(FieldId::Password, now);
        assert!(window.vm.revealed(now).is_some(), "{case}");
        goes(&mut window);
        assert!(window.vm.revealed(now).is_none(), "{case}");
    }
}

#[test]
fn with_one_version_only_the_entry_as_it_is_would_be_lost() {
    let mut document = household();
    change_shop(&mut document, |mut entry| {
        step(&mut entry, at(22, 9, 0), |entry| {
            entry.set_protected(fields::PASSWORD, "pw-second");
        });
    });
    document.synced_for_test(|database| database.meta.history_max_items = Some(0));
    let mut window = open(document);
    window.pick("Buchladen");
    window.open_versions();
    window.open_version(0);
    window.vm.press_bring_back(Instant::now());
    window.refresh();
    assert!(
        window.version().1.back
            == WayBack::Asks(
                "This vault keeps no earlier versions. The entry as it is now will be lost.".into()
            )
    );
}

/// The star says where the entry is found. It is a line in the list, and
/// nothing that comes back.
#[test]
fn the_star_is_named_in_the_list_only() {
    let mut window = open_shop();
    window.change(|document| {
        change_shop(document, |mut entry| {
            step(&mut entry, at(23, 9, 0), |entry| {
                entry.tags.push("favorite".into());
            });
        });
    });
    window.refresh();
    window.open_versions();
    assert_eq!(window.versions().rows[0].what, "Favorite");
    window.open_version(0);
    let same = "This version is the same as the entry now.";
    assert!(window.version().1.back == WayBack::None(same.into()));
    window.vm.leave_version();
    window.refresh();
    window.open_version(1);
    let WayBack::Offered { says, .. } = &window.version().1.back else {
        panic!("it can come back");
    };
    assert!(says.starts_with("Changes: Kundennummer. "));
}

#[test]
fn a_list_that_is_open_is_built_once() {
    let mut window = open_shop();
    window.open_versions();
    assert!(!window.refresh().page, "nothing has changed");
    window.open_version(0);
    assert!(!window.refresh().page);
    window.change(|document| document.synced_for_test(|_| {}));
    window.refresh();
    let (_, one) = window.version();
    assert_eq!(one.number, 0, "the entry is the same");
}

/// A name that goes on after a long gap is not called by its start alone.
#[test]
fn a_name_with_something_after_a_gap_says_so() {
    let mut window = open_shop();
    let gap = |name: &str| format!("{name}{}.exe", "\u{200b}".repeat(20_000));
    window.change(|document| {
        change_shop(document, |mut entry| {
            entry.add_attachment(gap("Rechnung"), ::keepass::db::Value::protected(vec![1]));
            step(&mut entry, at(23, 9, 0), |entry| {
                entry.set_unprotected(gap("Raum"), "417");
            });
        });
    });
    window.refresh();
    window.open_versions();
    assert_eq!(window.versions().rows[0].what, "Raum\u{2026}");
    window.open_version(0);
    let (page, _) = window.version();
    assert_eq!(page.files.lines[0].name, "Rechnung\u{2026}");
}

/// Texts of any length, and characters nobody sees.
#[test]
fn a_long_name_of_a_field_is_cut_like_everywhere() {
    let mut window = open_shop();
    let long = "x".repeat(50_000);
    window.change(|document| {
        change_shop(document, |mut entry| {
            step(&mut entry, at(23, 9, 0), |entry| {
                entry.set_unprotected(long.clone(), "1");
            });
        });
    });
    window.refresh();
    window.open_versions();
    assert!(window.versions().rows[0].what.chars().count() < 250);
    // The names of files and tags as well, however long they are.
    window.change(|document| {
        change_shop(document, |mut entry| {
            entry.tags = vec![long.clone()];
            entry.add_attachment(long.clone(), ::keepass::db::Value::protected(vec![1]));
            step(&mut entry, at(23, 9, 30), |entry| entry.tags.clear());
        });
    });
    window.refresh();
    window.open_version(0);
    let (page, _) = window.version();
    let longest = page.facts.iter().map(|fact| fact.value.chars().count());
    assert!(longest.max().is_some_and(|longest| longest < 250));
}

/// Without a time of the last change there is still a line that leads to the
/// versions.
#[test]
fn an_entry_without_a_time_leads_to_its_versions() {
    let mut window = open_shop();
    window.change(|document| {
        change_shop(document, |mut entry| entry.times.last_modification = None);
    });
    window.refresh();
    let page = window.entry();
    assert_eq!(page.changed.as_deref(), Some("no date"));
    assert_eq!(page.earlier_versions.as_deref(), Some("3 earlier versions"));
    window.open_versions();
    assert_eq!(window.versions().rows.len(), 3);

    window.vm.close_versions();
    window.change(|document| change_shop(document, |mut entry| entry.history = None));
    window.refresh();
    assert_eq!(window.entry().changed, None, "nothing to say");
}

/// Two fields can read the same on the page. Both count.
#[test]
fn a_word_that_stands_for_two_fields_counts_twice() {
    let mut window = open_shop();
    window.change(|document| {
        change_shop(document, |mut entry| {
            step(&mut entry, at(23, 9, 0), |entry| {
                entry.set_unprotected(fields::USERNAME, "other");
                entry.set_unprotected(fields::NOTES, "other");
                entry.set_unprotected("User name", "other");
                entry.tags = vec!["other".into()];
            });
        });
    });
    window.refresh();
    window.open_versions();
    assert_eq!(
        window.versions().rows[0].what,
        "User name, Notes and 2 more"
    );
}

/// What a page leaves out goes by what the entry was at that time.
#[test]
fn a_version_counts_what_it_leaves_out_by_its_own_kind() {
    const SAP: [(&str, &str); 3] = [
        (KEY_SID, "NHP"),
        (KEY_CLIENT, "100"),
        (KEY_HOST, "nhp.example"),
    ];
    let mut window = open_shop();
    window.change(|document| {
        change_shop(document, |mut entry| {
            for (key, value) in SAP {
                entry.set_unprotected(key, value);
            }
            for at in 0..1_100 {
                entry.set_unprotected(format!("A {at:04}"), "1");
            }
        });
    });
    window.refresh();
    let then = window.entry();
    let (kind, left_out) = (then.kind, then.left_out.clone());
    assert!(kind == ListKind::Sap && !left_out.is_empty());
    window.change(|document| {
        change_shop(document, |mut entry| {
            step(&mut entry, at(23, 9, 0), |entry| {
                entry
                    .fields
                    .retain(|key, _| !SAP.iter().any(|sap| sap.0 == key));
            });
        });
    });
    window.refresh();
    assert!(window.entry().kind != ListKind::Sap);
    window.open_versions();
    window.open_version(0);
    assert!(window.version().0.left_out == left_out);
}

/// A card has lines of its own. A version calls them what the page does and
/// shows no more of them, whatever the file says about them.
#[test]
fn a_version_of_a_card_has_its_words_and_its_dots() {
    let mut window = open(vault(|root| {
        new("Buchladen")
            .field("Number", "0000111122223333")
            .field("CVV", "123")
            .field("PIN", "0815")
            .field("Holder", "Nele Weiss")
            .add(root);
    }));
    window.pick("Buchladen");
    window.change(|document| {
        change_shop(document, |mut entry| {
            step(&mut entry, at(22, 9, 0), |entry| {
                entry.set_unprotected("Number", "0000111122224444");
                entry.set_unprotected("CVV", "456");
            });
        });
    });
    window.refresh();
    assert!(window.entry().kind == ListKind::Card);
    window.open_versions();
    let what = window.versions().rows[0].what.to_string();
    assert_eq!(what, "Card number and Security code");
    window.open_version(0);
    let fields = &window.version().0.fields;
    let is_hidden = fields.iter().map(FieldVm::is_secret);
    assert_eq!(is_hidden.collect::<Vec<_>>(), [true, true, true, false]);
}

/// The list grows in the state of the vault it was opened in. A change that
/// comes with it is said like any other.
#[test]
fn a_longer_list_says_that_the_entry_has_changed() {
    let mut window = open_shop();
    window.open_versions();
    window.vm.more_versions();
    window.refresh();
    assert!(!window.versions().changed, "only longer");
    window.vm.more_versions();
    window.change(|document| {
        change_shop(document, |mut entry| {
            step(&mut entry, at(23, 9, 0), |entry| {
                entry.set_protected(fields::PASSWORD, "from another Mac");
            });
        });
    });
    window.refresh();
    assert!(window.versions().changed);
}

/// Between a new selection and the next frame the page is still that of the
/// entry before. It opens nothing, and versions of one entry never stand on
/// the page of another.
#[test]
fn versions_are_those_of_the_selected_entry() {
    let mut window = open_shop();
    let other = window.key("Mail");
    window.vm.pick(&other);
    window.vm.open_versions();
    assert!(!window.vm.is_among_versions());
    window.refresh();
    assert!(window.entry().key == other);

    let mut window = open_shop();
    window.open_versions();
    window.vm.versions.as_mut().expect("the versions").key = other.clone();
    window.around.now = at(23, 23, 0);
    window.vm.open_version(0);
    window.refresh();
    assert!(window.vm.versions().is_none());
}
