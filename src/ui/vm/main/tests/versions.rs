//! What the list of the earlier versions says, and what the page of one of
//! them offers.

use super::super::versions::{BringsBack, OneVersion, Shows, VersionList, WayBack};
use super::*;
use crate::keepass::append_version;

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
            "no date | - | Password, User, Notes and 2 more".into(),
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
        "Changes: Password, User, Website and 3 more. The entry as it is now becomes an earlier \
         version."
    );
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
    assert!(one.back == WayBack::None("The entry is like this now as well.".into()));
    assert!(window.vm.press_bring_back(Instant::now()) == BringsBack::Nothing);
}

/// A vault that keeps fewer versions, or none.
#[test]
fn what_a_vault_does_not_keep_is_said_first() {
    let changes = "Changes: Password, Website and Kundennummer.";
    let kept = "The entry as it is now becomes an earlier version.";
    let one_goes = "1 older one goes, because this vault does not keep that many.";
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
                "Bringing it back loses the entry as it is now, because this vault keeps no \
                 earlier versions. 2 other versions are lost too."
                    .into()
            )
    );
    assert!(window.vm.asks());
    window.vm.answer_no();
    window.refresh();
    assert!(matches!(window.version().1.back, WayBack::Offered { .. }));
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
}
