//! More than anybody has made by hand: the window shows the first of it and
//! says how much more there is.

use std::collections::HashSet;
use std::hash::{Hash, Hasher};

use super::detail::MOST_FIELDS;
use super::page::columns;
use super::*;
use crate::keepass::append_version;
use crate::launch::sap::{KEY_HOST, KEY_SID};
use crate::ui::shown::MOST_ROWS;

fn left_out(window: &Window) -> Vec<String> {
    facts_in_words(&window.entry().left_out)
}

fn facts_in_words(facts: &[Fact]) -> Vec<String> {
    let facts = facts.iter();
    facts
        .map(|fact| format!("{}: {}", fact.label, fact.value))
        .collect()
}

#[test]
fn a_page_shows_the_first_fields_and_says_that_there_are_more() {
    let with = |count: usize| {
        let mut entry = new("Router");
        for at in 0..count {
            entry = entry.field(&format!("Port {at:04}"), "belegt");
        }
        let mut window = open(vault(|root| {
            entry.add(root);
        }));
        window.pick("Router");
        (window.entry().fields.len(), left_out(&window))
    };
    assert_eq!(with(MOST_FIELDS), (MOST_FIELDS, vec![]));
    let more = vec!["More fields: 3 are not shown here".to_string()];
    assert_eq!(with(MOST_FIELDS + 3), (MOST_FIELDS, more));
}

/// A field that says what a system is counts wherever it stands. The page
/// shows it then, and does not count it as left out.
#[test]
fn a_system_is_one_behind_a_thousand_other_fields() {
    // Hidden by the window, so it has a line to show it with.
    let token = "https://b.example/start?token=geheim";
    let system = |others: usize| {
        let system = new("Finance").login("N.WEISS").field("SAP_SID", "NHP");
        let system = system.server("nhp.example").field("SAP_LANG", token);
        let others = (0..others).map(|at| format!("A{at:04}"));
        let entry = others.fold(system, |entry, name| entry.field(&name, "belegt"));
        let mut window = open(vault(|root| {
            entry.add(root);
        }));
        window.pick("Finance");
        window
    };
    let (small, large) = (system(0), system(MOST_FIELDS + 3));
    let (small, large_page) = (small.entry(), large.entry());
    assert!(small.production && large_page.production);
    assert!(small.facts == large_page.facts);
    assert!(small.fields.last() == large_page.fields.last());
    assert_eq!(large_page.fields.len(), small.fields.len() + MOST_FIELDS);
    assert_eq!(left_out(&large), ["More fields: 3 are not shown here"]);
}

/// Only the whole of a value says that it is no secret, and the whole of all
/// of them is too much to read.
#[test]
fn a_field_after_very_much_text_is_hidden() {
    let hidden = |before: usize| {
        let mut entry = new("Router");
        for at in 0..before {
            entry = entry.field(&format!("A{at}"), &"Raum 417 ".repeat(10_000));
        }
        let mut window = open(vault(|root| {
            entry.field("Z", "Raum 417").add(root);
        }));
        window.pick("Router");
        let last = window.entry().fields.last().expect("a field").clone();
        assert_eq!(last.label, "Z");
        matches!(last.value, FieldValue::Secret)
    };
    assert!(!hidden(3));
    assert!(hidden(12));
}

#[test]
fn a_line_shows_the_first_systems_and_the_one_on_the_page() {
    let mut window = open(vault(|root| {
        folder(root, "Nordhafen AG", |group| {
            new("NHQ 100").login("nora").add(group);
            for at in 0..503 {
                new(&format!("NHP 100 {at:03}")).login("nora").add(group);
            }
        });
    }));
    let mut shows = |title: &str| {
        window.pick(&format!("Nordhafen AG/{title}"));
        let line = window.entry().line.clone().expect("a line");
        let production = columns(&line).pop().expect("the production system");
        let systems: Vec<String> = production.split(", ").map(String::from).collect();
        let last = systems.last().expect("a system").clone();
        (systems.len(), last, left_out(&window))
    };
    let more = |count: usize| vec![format!("More systems: {count} are not shown here")];
    let first = (500, "NHP 100 499".to_string(), more(3));
    assert_eq!(shows("NHP 100 007"), first);
    let last = (501, "NHP 100 502*".to_string(), more(2));
    assert_eq!(shows("NHP 100 502"), last);
}

/// A version has no line of systems, so none is missing there.
#[test]
fn a_version_says_that_it_has_more_fields() {
    let mut document = vault(|root| {
        folder(root, "Nordhafen AG", |group| {
            new("NHQ 100").login("nora").add(group);
            for at in 0..503 {
                new(&format!("NHP 100 {at:03}")).login("nora").add(group);
            }
        });
    });
    document.synced_for_test(|database| {
        let mut entries = database.iter_all_entries();
        let system = entries.find(|entry| entry.get_title() == Some("NHP 100 007"));
        let id = system.expect("the system").id();
        drop(entries);
        let mut system = database.entry_mut(id).expect("the system");
        for at in 0..MOST_FIELDS + 3 {
            system.set_unprotected(format!("Port {at:04}"), "belegt");
        }
        append_version(&mut system);
        system.set_unprotected(fields::NOTES, "since today");
    });
    let mut window = open(document);
    window.pick("Nordhafen AG/NHP 100 007");
    let fields = "More fields: 3 are not shown here".to_string();
    let systems = "More systems: 3 are not shown here".to_string();
    assert_eq!(left_out(&window), [fields.clone(), systems]);
    window.vm.open_versions();
    window.refresh();
    window.vm.open_version(0);
    window.refresh();
    let page = &window.vm.versions().expect("a version").page;
    assert_eq!(facts_in_words(&page.left_out), [fields]);
}

/// The window looks up the lines of a page by their ids in every frame, and a
/// name in a file can have millions of letters.
#[test]
fn a_field_with_a_long_name_has_a_short_id() {
    struct Read(usize);
    impl Hasher for Read {
        fn write(&mut self, bytes: &[u8]) {
            self.0 += bytes.len();
        }
        fn finish(&self) -> u64 {
            0
        }
    }
    let long = "a".repeat(1_000_000);
    let names = [format!("{long}1"), format!("{long}2"), "Room".into()];
    let mut window = open(vault(|root| {
        let entry = new("Router").login("nora");
        let named = names
            .iter()
            .fold(entry, |entry, name| entry.field(name, "417"));
        named.add(root);
    }));
    window.pick("Router");
    let ids = window.entry().fields.iter().map(|field| field.id.clone());
    let ids: HashSet<FieldId> = ids.collect();
    assert_eq!(ids.len(), 2 + names.len(), "each has one of its own");
    for id in ids {
        let mut read = Read(0);
        id.hash(&mut read);
        assert!(read.0 < 100, "{} bytes for {id:?}", read.0);
    }
}

/// A chosen tag that is no choice any more could not be taken back.
#[test]
fn the_chosen_tag_is_among_the_choices() {
    let mut window = open(vault(|root| {
        for card in 0..=MOST_ROWS / 1_000 {
            let mut entry = new(&format!("Card {card}")).login("nora");
            for at in card * 1_000..((card + 1) * 1_000).min(MOST_ROWS + 3) {
                entry = entry.tagged(&format!("Tag {at:05}"));
            }
            entry.add(root);
        }
    }));
    let choices = |window: &Window| {
        let head = &window.list().head;
        let last = head.more.last().expect("a tag");
        (last.word.to_string(), last.chosen, head.more_left_out)
    };
    window.go_to(Place::AllItems);
    assert_eq!(choices(&window), ("#Tag 04999".to_string(), false, 3));
    window.vm.narrow(Some(Narrow::Tag("Tag 05001".into())));
    window.refresh();
    assert_eq!(window.titles(), ["Card 5"]);
    assert_eq!(choices(&window), ("#Tag 05001".to_string(), true, 2));
}

/// A search looks at the first of them. The menu has the others too, or says
/// how many it leaves out, and none is there in part.
#[test]
fn an_entry_with_many_tags_has_all_of_them() {
    let tags = |count: usize| {
        let window = open(vault(|root| {
            new("Card").login("nora").add(root);
            let entry = new("Router").login("nora");
            let tagged = (0..count).fold(entry, |entry, at| entry.tagged(&format!("Tag {at:05}")));
            tagged.add(root);
        }));
        let head = &window.list().head;
        let words = head.more.iter().map(|choice| choice.word.to_string());
        (words.collect::<Vec<_>>(), head.more_left_out)
    };
    let (words, left_out) = tags(3_000);
    assert_eq!((words.len(), left_out), (3_000, 0));
    assert!(words.iter().all(|word| word.len() == "#Tag 00000".len()));
    let (words, left_out) = tags(MOST_ROWS + 3);
    assert_eq!((words.len(), left_out), (MOST_ROWS, 3));
}

/// Nobody goes through a hundred million blanks to find that they are blank.
/// There is something in such a field, and the page hides it.
#[test]
fn a_field_that_is_too_long_to_look_at_is_not_called_empty() {
    let shown = |key: &str, blanks: usize| {
        let mut window = open(vault(|root| {
            let entry = new("NHQ 100").login("nora").field(KEY_SID, "NHQ");
            entry.field(key, &" ".repeat(blanks)).add(root);
        }));
        window.pick("NHQ 100");
        let id = FieldId::Custom(key.into());
        let mut fields = window.entry().fields.iter();
        fields
            .find(|field| field.id == id)
            .map(|field| matches!(field.value, FieldValue::Secret))
    };
    for key in [KEY_HOST, "Room"] {
        assert_eq!(shown(key, 90_000), None, "{key}");
        assert_eq!(shown(key, 110_000), Some(true), "{key}");
    }
}

/// The page says why there is nothing to open, and names no host.
#[test]
fn an_address_nobody_can_read_whole_does_not_open_and_the_page_says_why() {
    let long = format!("https://bank.example/{}", "a".repeat(10_000));
    let too_long = "Address: Too long to open";
    let broken = "Address: Does not open, because there is a space or an invisible character in it";
    let hidden = "Address: Hidden, because there may be a password in it";
    for (url, why) in [
        ("https://bank.example/x", None),
        ("https://bank.example/x\n", None),
        (long.as_str(), Some(too_long)),
        ("https://bank.example\t@evil.example/x", Some(broken)),
        ("https://bank.example\n.evil.example/x", Some(broken)),
        ("https://bank.example   @evil.example/x", Some(broken)),
        ("https://bank.example/\u{202e}x", Some(broken)),
        ("bank.example\u{3164}@evil.example/x", Some(broken)),
        ("https://bank.example/my file", None),
        ("https://bank.example/\u{2764}\u{fe0f}", None),
        ("bank.example/?user=CORP\\nora", None),
    ] {
        let mut window = open(vault(|root| {
            new("Bank").login("nora").url(url).add(root);
        }));
        window.pick("Bank");
        let says: Vec<String> = why.into_iter().map(String::from).collect();
        assert_eq!(left_out(&window), says);
        let page = window.entry();
        let address = page
            .fields
            .iter()
            .find(|field| field.id == FieldId::Address);
        let does = page.action.as_ref().map(|action| action.does);
        if why.is_some() {
            assert!(matches!(address.expect("a line").value, FieldValue::Secret));
            assert_eq!(does, Some(Does::CopyPassword));
        } else {
            assert_eq!(does, Some(Does::OpenWebsite));
        }
    }
    // Without the space no browser would open them either.
    for url in [
        "smb://CORP\\nora weiss@files.example",
        "mailto:Nora Weiss <nora@bank.example>",
        "Support: help@bank.example",
        "https://{bank}.example/\tx",
        "Contact nora@bank.example",
        "Office Berlin\nRoom 12",
        "Office Berlin",
        "bank.example\t@evil.example/x",
        "CORP\\nora",
    ] {
        let mut window = open(vault(|root| {
            new("Bank").login("nora").url(url).add(root);
        }));
        window.pick("Bank");
        assert_eq!(left_out(&window), [hidden], "{url}");
        let page = window.entry();
        let mut fields = page.fields.iter();
        let address = fields.find(|field| field.id == FieldId::Address);
        assert!(matches!(address.expect("a line").value, FieldValue::Secret));
    }
    // One that opens can be covered as well: "nora" or "nas.example" is its
    // host, and nobody but a browser is certain which.
    let mut window = open(vault(|root| {
        let url = "https://nora:12/geheim@nas.example";
        new("Bank").login("nora").url(url).add(root);
        new("Mail").login("nora").add(root);
    }));
    window.pick("Bank");
    assert_eq!(left_out(&window), [hidden]);
    window.pick("Mail");
    assert!(left_out(&window).is_empty(), "there is no address");
}

/// Each group of customers has a head and buttons of its own in the sidebar,
/// all of which are drawn.
#[test]
fn only_the_first_folders_of_that_name_hold_customers() {
    let window = open(vault(|root| {
        for at in 0..23 {
            folder(root, "Kunden", |customers| {
                folder(customers, &format!("Kunde {at:02}"), |group| {
                    new("NHP 100").login("nora").add(group);
                });
            });
        }
    }));
    let rows = &window.vm.sidebar().expect("a sidebar").rows;
    let called = |item: fn(&SidebarItem) -> bool| {
        let rows = rows.iter().filter(|row| item(&row.item));
        rows.filter(|row| row.name == "Kunden").count()
    };
    assert_eq!(called(|item| matches!(item, SidebarItem::Head(_))), 20);
    assert_eq!(called(|item| matches!(item, SidebarItem::Place(_))), 3);
}
