//! No type of the model holds a password, a one-time code or the value of a
//! protected field somebody added.
//!
//! [`texts`] takes every type of the model apart, field by field and without
//! `..`. A new field does not compile here until somebody says whether it
//! holds text, and a text that is a secret fails the test below.

use std::rc::Rc;
use std::time::Instant;

use super::clock::{Reveal, Undo};
use super::index::{Folder, Index, Indexed};
use super::*;
use crate::app::read::KnownVault;

/// Every text the model holds, from the index to the page.
pub(super) fn texts(vm: &MainWindowVm) -> Vec<String> {
    let mut out = Texts::default();
    out.window(vm);
    out.0
}

#[derive(Default)]
struct Texts(Vec<String>);

impl Texts {
    fn say(&mut self, text: impl AsRef<str>) {
        self.0.push(text.as_ref().to_string());
    }

    fn may_say(&mut self, text: &Option<SharedString>) {
        if let Some(text) = text {
            self.say(text);
        }
    }

    fn key(&mut self, key: &EntryKey) {
        let EntryKey(id) = key;
        self.say(id);
    }

    fn window(&mut self, vm: &MainWindowVm) {
        let MainWindowVm {
            place,
            query,
            filter: _,
            choice,
            follow: _,
            before_search,
            vault,
            places,
            index,
            sidebar,
            list,
            page,
            builds: _,
            reveal,
            undo,
            question,
            confirmed,
            said_evening: _,
        } = vm;
        self.place(place);
        self.say(query);
        for choice in choice.iter().chain(before_search) {
            self.choice(choice);
        }
        for path in vault.iter().chain(places.keys()) {
            self.say(path.to_string_lossy());
        }
        places.values().for_each(|place| self.place(place));
        if let Some(index) = index {
            self.index(index);
        }
        if let Some((key, sidebar)) = sidebar {
            let SidebarKey {
                snapshot: _,
                language: _,
                place,
                vaults,
                sync: _,
            } = key;
            self.place(place);
            self.vaults(vaults);
            self.sidebar(sidebar);
        }
        if let Some((key, list)) = list {
            self.list_key(key);
            self.list(list);
        }
        if let Some((key, page)) = page {
            let PageKey {
                list,
                choice,
                sap_gui: _,
                typing: _,
                not_saved: _,
                question: _,
                latest_use: _,
                vaults,
                evening: _,
                says_evening: _,
            } = key;
            self.list_key(list);
            choice.iter().for_each(|choice| self.choice(choice));
            self.vaults(vaults);
            self.page(page);
        }
        if let Some(Reveal {
            key,
            field,
            until: _,
        }) = reveal
        {
            self.key(key);
            self.field_id(field);
        }
        if let Some(Undo { key, until: _ }) = undo {
            self.key(key);
        }
        if let Some(Question { key, asked_at: _ }) = question {
            self.key(key);
        }
        confirmed.iter().for_each(|key| self.key(key));
    }

    fn place(&mut self, place: &Place) {
        match place {
            Place::Group(text) | Place::Tag(text) => self.say(text),
            Place::AllItems
            | Place::Favorites
            | Place::RecentlyUsed
            | Place::Trash
            | Place::TotpEnabled => {}
        }
    }

    fn choice(&mut self, choice: &Choice) {
        let Choice {
            key,
            how: _,
            in_trash: _,
        } = choice;
        self.key(key);
    }

    fn vaults(&mut self, vaults: &[KnownVault]) {
        for KnownVault { path, standing: _ } in vaults {
            self.say(path.to_string_lossy());
        }
    }

    fn index(&mut self, index: &Rc<Index>) {
        let Index {
            id: _,
            vault,
            entries,
            live: _,
            folders,
            by_key,
            expiries: _,
        } = &**index;
        self.say(vault);
        by_key.keys().for_each(|key| self.key(key));
        for Folder {
            id,
            name,
            parent: _,
            depth: _,
            expanded: _,
            holds_customers: _,
            end: _,
            own: _,
            all: _,
        } in folders
        {
            self.say(id);
            self.say(name);
        }
        for entry in entries {
            let Indexed {
                key,
                folder: _,
                kind: _,
                own_title,
                user,
                address,
                sid,
                client,
                role: _,
                line,
                production: _,
                program,
                way_in: _,
                icon: _,
                starred: _,
                in_trash: _,
                has_password: _,
                has_code: _,
                times: _,
                in_lines: _,
            } = entry;
            self.key(key);
            for text in [own_title, user, address, client, line, program] {
                self.may_say(text);
            }
            self.sid(sid);
        }
    }

    fn sid(&mut self, sid: &Option<crate::app::kinds::Sid>) {
        if let Some(sid) = sid {
            self.say(sid.as_str());
        }
    }

    fn sidebar(&mut self, sidebar: &SidebarVm) {
        let SidebarVm {
            rows,
            sync: _,
            sync_text,
        } = sidebar;
        self.may_say(sync_text);
        for row in rows.iter() {
            let SidebarRow {
                zone: _,
                item,
                name,
                indent: _,
                count: _,
                current: _,
                end: _,
                takes_entries: _,
            } = row;
            match item {
                SidebarItem::Head => {}
                SidebarItem::Place(place) => self.place(place),
                SidebarItem::Vault { path, standing: _ } => self.say(path.to_string_lossy()),
            }
            self.say(name);
            self.say(row.accessible_name());
        }
    }

    fn list_key(&mut self, key: &ListKey) {
        let ListKey {
            snapshot: _,
            language: _,
            place,
            query,
            filter: _,
            used: _,
            day: _,
            expired: _,
        } = key;
        self.place(place);
        self.say(query);
    }

    fn list(&mut self, list: &ListVm) {
        let ListVm { head, items } = list;
        let ListHead {
            name,
            count: _,
            searching: _,
            scope,
            kinds,
        } = head;
        self.say(name);
        self.may_say(scope);
        for KindCount {
            kind: _,
            word,
            count: _,
            chosen: _,
        } in kinds
        {
            self.say(word);
        }
        for item in items.iter() {
            match item {
                ListItem::Head(name) => self.say(name),
                ListItem::Entry(row) => self.row(row),
            }
        }
    }

    fn row(&mut self, row: &EntryRow) {
        let EntryRow {
            key,
            kind: _,
            title,
            second_line,
            role: _,
            production: _,
            state: _,
            sid,
            icon: _,
            starred: _,
            folder,
            client,
            user,
        } = row;
        self.key(key);
        self.say(title);
        self.sid(sid);
        for text in [second_line, folder, client, user] {
            self.may_say(text);
        }
        self.may_say(&row.role_word());
        self.may_say(&row.state_word());
        self.say(row.accessible_name(&"Tresor".into()));
    }

    fn page(&mut self, page: &Page) {
        match page {
            Page::Entry(entry) => self.entry(entry),
            Page::NothingSelected(NothingSelected {
                days,
                holds: _,
                asleep: _,
                hint,
            }) => {
                self.say(hint);
                for RecentDay { word, rows } in days {
                    self.say(word);
                    rows.iter().for_each(|row| self.row(row));
                }
            }
            Page::NewVault | Page::NoFavorites => {}
            Page::EmptyPlace(sentence) => self.say(sentence),
            Page::NoMatch(NoMatch {
                query,
                searched,
                not_searched,
                locked,
                ferris: _,
                sentence,
            }) => {
                self.say(query);
                self.say(sentence);
                for NamedVault { path, name } in searched.iter().chain(not_searched).chain(locked) {
                    self.say(path.to_string_lossy());
                    self.say(name);
                }
            }
        }
    }

    fn entry(&mut self, entry: &DetailVm) {
        let DetailVm {
            key,
            kind: _,
            title,
            sid,
            icon: _,
            production: _,
            what,
            folder,
            vault,
            starred: _,
            in_trash: _,
            notice,
            first_step,
            question,
            action,
            second,
            fields,
            line,
            facts,
            notes,
            changed,
            earlier_versions,
        } = entry;
        self.key(key);
        self.sid(sid);
        for text in [title, vault] {
            self.say(text);
        }
        for text in [what, folder, question, notes, changed, earlier_versions] {
            self.may_say(text);
        }
        if let Some(notice) = notice {
            self.say(notice.text());
            self.may_say(&notice.verb());
        }
        if let Some(FirstStep { key, name }) = first_step {
            self.key(key);
            self.say(name);
        }
        if let Some(MainAction {
            does: _,
            label,
            lacks: _,
            hold: _,
            reason,
        }) = action
        {
            self.say(label);
            self.may_say(reason);
        }
        if let Some(SecondAction { does: _, label }) = second {
            self.say(label);
        }
        for field in fields {
            let FieldVm { id, label, value } = field;
            self.field_id(id);
            self.say(label);
            match value {
                FieldValue::Text(shown) | FieldValue::Address { shown, opens: _ } => {
                    self.say(shown);
                }
                FieldValue::Secret | FieldValue::Code => {}
            }
            self.say(field.accessible_name());
        }
        if let Some(LineVm { label, name, stops }) = line {
            self.say(label);
            self.may_say(name);
            for LineStop {
                role: _,
                word,
                systems,
            } in stops
            {
                self.say(word);
                for LineSystem {
                    key,
                    name,
                    shown: _,
                } in systems
                {
                    self.key(key);
                    self.say(name);
                }
            }
        }
        for Fact {
            label,
            value,
            identifier: _,
        } in facts
        {
            self.say(label);
            self.say(value);
        }
    }

    fn field_id(&mut self, field: &FieldId) {
        match field {
            FieldId::Custom(key) => self.say(key),
            FieldId::User | FieldId::Password | FieldId::Code | FieldId::Address => {}
        }
    }
}

/// A value nobody may find in the model. The number tells which one it was.
fn mark(number: usize) -> String {
    format!("geheim-{number}-geheim")
}

/// Every place of a vault a secret can be in, in entries of every kind.
fn full_of_secrets() -> VaultDocument {
    let mut document = vault(|root| {
        folder(root, "Werk", |werk| {
            new("NHP 100")
                .user("N.WEISS")
                .password(&mark(1))
                .secret("SAP_HOST", &mark(2))
                .secret("SAP_INSTANCE", &mark(3))
                .secret("SAP_USER", &mark(4))
                .secret("SAP_CLIENT", &mark(5))
                .secret("SAP_LINE", &mark(6))
                .secret("SAP_LANG", &mark(7))
                .secret("SAP_EXPERT", &mark(8))
                .secret("SAP_SID", &mark(9))
                .secret("Notfall", &mark(10))
                .notes("Offene Notiz")
                .add(werk);
            new("NHQ 100")
                .login("N.WEISS")
                .server("nhq.example")
                .add(werk);
            new("Werk VPN")
                .user("nora")
                .password(&mark(11))
                .secret("REMOTE_CLIENT", &mark(12))
                .url(&format!("https://nora:{}@vpn.example", mark(13)))
                .add(werk);
            new("Portal")
                .user("nora")
                .password(&mark(14))
                .url(&format!("https://{}@portal.example", mark(15)))
                .field("TimeOtp-Secret-Base32", &mark(16))
                .field("HmacOtp-Secret", &mark(17))
                .field(
                    "Einrichtung",
                    &format!("otpauth://totp/x?secret={}", mark(18)),
                )
                .field("Raum", "4.12")
                .add(werk);
            new("mw-db02")
                .password(&mark(19))
                .url(&format!("ssh://root:{}@mw-db02.example:22", mark(20)))
                .add(werk);
            let mut coded = new("Mit Code").user("nora").password(&mark(21));
            coded.otp = format!(
                "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&issuer={}",
                mark(22)
            );
            coded.add(werk);
            new("WLAN")
                .password(&mark(23))
                .expires(at(20, 8, 0))
                .add(werk);
            new("Notiz")
                .notes("Offene Notiz")
                .secret("PIN", &mark(24))
                .add(werk);
            new("Alt").user("nora").password(&mark(25)).add(werk);
            // Logins in addresses that no parser finds the end of, and one
            // in a field of its own.
            new("Kaputt")
                .url(&format!("https://nora:{}/x@host.example", mark(29)))
                .field(
                    "KP2A_URL_1",
                    &format!("https://nora:{}@b.example", mark(30)),
                )
                .field(
                    "KP2A_URL_2",
                    &format!("https://nora:{}/x@c.example", mark(31)),
                )
                .add(werk);
            new("Ziffern")
                .url(&format!("https://nora:12/{}@host.example", mark(32)))
                .add(werk);
            new("Shell")
                .url(&format!("ssh://root:{}#x@host.example", mark(33)))
                .add(werk);
        });
    });
    // A password of an earlier version, and an entry in the trash.
    let id = |document: &VaultDocument, title: &str| {
        document
            .snapshot()
            .live_entries()
            .into_iter()
            .find(|entry| entry.title == title)
            .map(|entry| entry.id.clone())
            .expect("the entry")
    };
    let note = id(&document, "WLAN");
    document
        .update_entry(
            &note,
            &crate::keepass::EntryDraft {
                title: "WLAN".into(),
                password: zeroize::Zeroizing::new(mark(26)),
                ..Default::default()
            },
        )
        .expect("changed");
    let old = id(&document, "Alt");
    document.delete_entry(&old).expect("deleted");
    document
}

const MARKS: std::ops::RangeInclusive<usize> = 1..=33;

/// Takes the window through everything it can show and gives each state to
/// `look`.
fn tour(mut look: impl FnMut(&MainWindowVm, &str)) {
    let mut window = open(full_of_secrets());
    window.state.set_status_for_test(
        SaveStatus::Failed(mark(27)),
        SyncStatus::Reconnect {
            detail: Some(mark(28)),
        },
    );
    window.around.typing = true;
    window.refresh();
    look(&window.vm, "opened");
    let entries = [
        "Werk/NHP 100",
        "Werk/NHQ 100",
        "Werk/Werk VPN",
        "Werk/Portal",
        "Werk/mw-db02",
        "Werk/Mit Code",
        "Werk/WLAN",
        "Werk/Notiz",
        "Werk/Kaputt",
        "Werk/Ziffern",
        "Werk/Shell",
        "trash/Alt",
    ];
    for path in entries {
        window.pick(path);
        look(&window.vm, path);
        let now = Instant::now();
        window.vm.reveal(FieldId::Password, RevealBy::Button, now);
        window.vm.press(PressedBy::Click, now);
        let key = window.key(path);
        window.state.use_entry_for_test(key.as_str(), super::now());
        window.vm.was_deleted(&key, now);
        window.refresh();
        look(&window.vm, &format!("{path}, shown and pressed"));
    }
    for place in [
        Place::Favorites,
        Place::RecentlyUsed,
        Place::TotpEnabled,
        Place::Trash,
        window.folder("Werk"),
    ] {
        window.go_to(place);
        look(&window.vm, "a place");
    }
    for query in ["werk", "nhp", "geheim"] {
        window.search(query);
        look(&window.vm, query);
    }
}

#[test]
fn no_text_of_the_model_is_a_secret() {
    for language in [Language::English, Language::German] {
        shown_in::with(language, || {
            let mut seen = 0;
            tour(|vm, state| {
                let texts = texts(vm);
                seen += texts.len();
                for number in MARKS {
                    let mark = mark(number);
                    let leak = texts.iter().find(|text| text.contains(&mark));
                    assert_eq!(leak, None, "secret {number} in \"{state}\"");
                }
            });
            assert!(seen > 2_000, "the tour has something to look through");
        });
    }
}

/// `Debug` ends up in logs, so it says less than the window: no secret, and
/// no title, user, address or note either.
#[test]
fn debug_names_no_secret_and_nobodys_data() {
    tour(|vm, state| {
        for printed in [format!("{vm:?}"), format!("{vm:#?}")] {
            for number in MARKS {
                assert!(
                    !printed.contains(&mark(number)),
                    "secret {number} in \"{state}\": {printed}"
                );
            }
            for name in [
                "Werk",
                "WLAN",
                "Portal",
                "N.WEISS",
                "nora",
                "example",
                "Offene",
                "4.12",
                "Beratung",
                "nonexistent",
            ] {
                assert!(!printed.contains(name), "{name} in \"{state}\": {printed}");
            }
        }
    });
}

/// The search above would find a secret if there were one: it finds what
/// the window may show.
#[test]
fn the_walk_over_the_texts_reaches_what_is_shown() {
    let mut window = open(full_of_secrets());
    let mut all = Vec::new();
    for path in ["Werk/NHP 100", "Werk/Portal", "Werk/Werk VPN", "Werk/WLAN"] {
        window.pick(path);
        all.extend(texts(&window.vm));
    }
    for shown in [
        "N.WEISS",
        "nora",
        "portal.example",
        "vpn.example",
        "Offene Notiz",
        "Password, hidden",
        "Notfall, hidden",
        "4.12",
        "1 earlier version",
        "Password expired 3 days ago",
        "Beratung",
        "Werk",
    ] {
        assert!(all.iter().any(|text| text.contains(shown)), "{shown}");
    }
}

/// A vault can store titles, users, addresses and notes as protected, which
/// is about the memory of the program that has it open. The window is there
/// to show them, as the old window and quick access do. Password and
/// protected extra fields stay hidden in such a vault too.
#[test]
fn title_user_address_and_notes_are_shown_also_when_the_vault_protects_them() {
    let mut window = open(vault(|root| {
        let mut entry = root.add_entry();
        entry.set_protected(fields::TITLE, "Depot");
        entry.set_protected(fields::USERNAME, "4711");
        entry.set_protected(fields::URL, "https://depot.example");
        entry.set_protected(fields::NOTES, "Am Schalter fragen");
        entry.set_protected(fields::PASSWORD, mark(1));
        entry.set_protected("PIN", mark(2));
    }));
    window.pick("Depot");
    let page = window.entry();
    assert_eq!(page.notes.as_deref(), Some("Am Schalter fragen"));
    let names: Vec<String> = page
        .fields
        .iter()
        .map(|field| field.accessible_name().to_string())
        .collect();
    assert_eq!(
        names,
        [
            "User, 4711",
            "Password, hidden",
            "Website, depot.example",
            "PIN, hidden",
        ]
    );
    let texts = texts(&window.vm);
    assert!(!texts.iter().any(|text| text.contains("geheim-")));
}

/// The page of an entry says of each secret that it is there, by its name.
#[test]
fn a_protected_field_and_a_seed_say_only_that_they_are_there() {
    let mut window = open(full_of_secrets());
    window.pick("Werk/Portal");
    let secrets = |window: &Window| -> Vec<String> {
        window
            .entry()
            .fields
            .iter()
            .filter(|field| field.is_secret())
            .map(|field| field.accessible_name().to_string())
            .collect()
    };
    assert_eq!(
        secrets(&window),
        [
            "Password, hidden",
            "Einrichtung, hidden",
            "HmacOtp-Secret, hidden",
            "TimeOtp-Secret-Base32, hidden",
        ]
    );
    window.pick("Werk/Notiz");
    assert_eq!(secrets(&window), ["PIN, hidden"]);
}
